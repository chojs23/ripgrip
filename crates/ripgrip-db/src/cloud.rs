//! Finds the databases of an AWS account, so that nobody has to copy long host names.
//!
//! This only reads lists. Passwords are not in them, and the databases are often in a network
//! that only an SSH server leads into, which AWS does not know either.

use std::time::Duration;

use aws_config::{Region, SdkConfig, timeout::TimeoutConfig};
use aws_sdk_elasticache::types::{CacheCluster, Endpoint, ReplicationGroup, ServerlessCache};
use aws_sdk_rds::types::{DbCluster, DbInstance};
use aws_types::os_shim_internal::{Env, Fs};
use futures_util::future::join_all;

use crate::{DataSource, Engine, ProxyLogin, Result, TlsMode, aws};

/// For one page of a list. By itself, the library waits forever for an answer.
const PATIENCE: Duration = Duration::from_secs(20);
/// Every PostgreSQL server of AWS has it.
const POSTGRES_DATABASE: &str = "postgres";

#[derive(Debug, Clone, PartialEq)]
pub struct CloudDatabase {
    /// Has all that AWS knows of it.
    pub source: DataSource,
    pub region: String,
    /// Such as `Aurora MySQL 8.0.39`.
    pub about: String,
}

#[derive(Debug, Default, PartialEq)]
pub struct Found {
    pub databases: Vec<CloudDatabase>,
    /// Many people may only see some of the services.
    pub problems: Vec<Problem>,
}

/// Why nothing is known about some services of a region.
#[derive(Debug, PartialEq)]
pub struct Problem {
    /// Such as `RDS, ElastiCache`.
    pub services: String,
    pub region: String,
    pub message: String,
}

impl Found {
    fn add(&mut self, region: &str, service: &str, answer: Result<Vec<CloudDatabase>>) {
        let message = match answer {
            Ok(databases) => return self.databases.extend(databases),
            Err(error) => error.message,
        };
        // An expired login is the same problem for all of them.
        match self.problems.iter_mut().find(|problem| problem.message == message) {
            Some(problem) if problem.services.ends_with(service) => {}
            Some(problem) => problem.services = format!("{}, {service}", problem.services),
            None => self.problems.push(Problem { services: service.into(), region: region.into(), message }),
        }
    }
}

/// The profiles that the tools of AWS know on this computer.
pub async fn profiles() -> Vec<String> {
    let known = aws_config::profile::load(&Fs::real(), &Env::real(), &Default::default(), None).await;
    let mut names: Vec<String> = known.iter().flat_map(|known| known.profiles()).map(str::to_owned).collect();
    names.sort();
    names
}

/// Looks in the account of a data source for DynamoDB.
///
/// Without any region, that of the data source counts. `secret` is that of its access key.
pub async fn find(
    account: &DataSource,
    regions: &[String],
    secret: Option<&str>,
    proxy: Option<&ProxyLogin>,
) -> Result<Found> {
    let mut account = account.clone();
    if let Some(region) = regions.first() {
        account.database.clone_from(region);
    }
    let settings = aws::log_in(&account, secret, proxy).await?;
    let own = settings.region().map(ToString::to_string);
    let regions = if regions.is_empty() { own.as_slice() } else { regions };
    let mut found = Found::default();
    for part in join_all(regions.iter().map(|region| find_in(&account, region, &settings))).await {
        found.databases.extend(part.databases);
        found.problems.extend(part.problems);
    }
    found.databases.sort_by(|a, b| (&a.region, &a.source.name).cmp(&(&b.region, &b.source.name)));
    Ok(found)
}

async fn find_in(account: &DataSource, region: &str, settings: &SdkConfig) -> Found {
    let times = settings.timeout_config().map_or_else(TimeoutConfig::builder, TimeoutConfig::to_builder);
    let times = times.operation_timeout(PATIENCE).build();
    let settings = settings.to_builder().region(Region::new(region.to_owned())).timeout_config(times).build();
    let (rds, cache) = (aws_sdk_rds::Client::new(&settings), aws_sdk_elasticache::Client::new(&settings));
    let dynamo = aws_sdk_dynamodb::Client::new(&settings);

    // Each service answers in pages.
    let (clusters, instances, groups, caches, serverless, tables) = tokio::join!(
        rds.describe_db_clusters().into_paginator().items().send().collect::<Result<Vec<_>, _>>(),
        rds.describe_db_instances().into_paginator().items().send().collect::<Result<Vec<_>, _>>(),
        cache.describe_replication_groups().into_paginator().items().send().collect::<Result<Vec<_>, _>>(),
        cache
            .describe_cache_clusters()
            .show_cache_node_info(true)
            .show_cache_clusters_not_in_replication_groups(true)
            .into_paginator()
            .items()
            .send()
            .collect::<Result<Vec<_>, _>>(),
        cache.describe_serverless_caches().into_paginator().items().send().collect::<Result<Vec<_>, _>>(),
        dynamo.list_tables().limit(1).send(),
    );

    const RDS: &str = "RDS";
    const CACHE: &str = "ElastiCache";
    let mut found = Found::default();
    let all = |databases: Vec<Vec<CloudDatabase>>| databases.into_iter().flatten().collect();
    let clusters = clusters.map(|clusters| all(clusters.iter().map(|it| cluster(it, region)).collect()));
    found.add(region, RDS, clusters.map_err(|error| aws::refused(RDS, &error)));
    let instances = instances.map(|instances| instances.iter().filter_map(|it| instance(it, region)).collect());
    found.add(region, RDS, instances.map_err(|error| aws::refused(RDS, &error)));
    let groups = groups.map(|groups| all(groups.iter().map(|it| replication_group(it, region)).collect()));
    found.add(region, CACHE, groups.map_err(|error| aws::refused(CACHE, &error)));
    let caches = caches.map(|caches| caches.iter().filter_map(|it| single_cache(it, region)).collect());
    found.add(region, CACHE, caches.map_err(|error| aws::refused(CACHE, &error)));
    let serverless = serverless.map(|caches| caches.iter().filter_map(|it| serverless_cache(it, region)).collect());
    found.add(region, CACHE, serverless.map_err(|error| aws::refused(CACHE, &error)));

    let tables = tables.map(|tables| {
        // With an access key, the data source would need its secret again.
        let is_new = !tables.table_names().is_empty() && account.user.is_empty();
        is_new.then(|| CloudDatabase {
            source: DataSource {
                name: format!("dynamodb {region}"),
                host: account.host.clone(),
                aws_profile: account.aws_profile.clone(),
                database: region.to_owned(),
                ..DataSource::new(Engine::DynamoDb)
            },
            region: region.to_owned(),
            about: "DynamoDB".into(),
        })
    });
    let tables = tables.map(|tables| tables.into_iter().collect());
    found.add(region, "DynamoDB", tables.map_err(|error| aws::refused("DynamoDB", &error)));
    found
}

/// The engine that speaks this language here, and its name for people. RDS also has Oracle and
/// others, which this app cannot open.
fn engine(name: &str) -> Option<(Engine, &'static str)> {
    Some(match name {
        "postgres" => (Engine::Postgres, "PostgreSQL"),
        "aurora-postgresql" => (Engine::Postgres, "Aurora PostgreSQL"),
        "mysql" => (Engine::Mysql, "MySQL"),
        "mariadb" => (Engine::Mysql, "MariaDB"),
        "aurora" | "aurora-mysql" => (Engine::Mysql, "Aurora MySQL"),
        "sqlserver-ee" | "sqlserver-se" | "sqlserver-ex" | "sqlserver-web" => (Engine::SqlServer, "SQL Server"),
        "redis" => (Engine::Redis, "Redis"),
        "valkey" => (Engine::Redis, "Valkey"),
        _ => return None,
    })
}

fn about(engine: &str, version: Option<&str>) -> String {
    // Such as `8.0.mysql_aurora.3.05.2`, where the first part is what matters.
    let version = version.map(|version| version.split(".mysql_aurora").next().unwrap_or(version));
    version.map_or_else(|| engine.to_owned(), |version| format!("{engine} {version}"))
}

fn server(name: &str, engine: Engine, host: &str, port: Option<i32>) -> DataSource {
    let port = port.and_then(|port| port.try_into().ok()).unwrap_or(engine.default_port());
    DataSource { name: name.to_owned(), host: host.to_owned(), port, ..DataSource::new(engine) }
}

/// Of several servers, where one takes the changes and the others follow it.
fn cluster(cluster: &DbCluster, region: &str) -> Vec<CloudDatabase> {
    let found = cluster.engine().and_then(engine).zip(cluster.db_cluster_identifier());
    let Some(((engine, label), name)) = found else { return Vec::new() };
    let about = about(label, cluster.engine_version());
    let reader = format!("{name} reader");
    let ends = [(name, cluster.endpoint(), false), (reader.as_str(), cluster.reader_endpoint(), true)];
    let ends = ends.into_iter().filter_map(|(name, host, read_only)| {
        let source = DataSource {
            user: cluster.master_username().unwrap_or_default().to_owned(),
            database: database(engine, cluster.database_name()),
            read_only,
            ..server(name, engine, host?, cluster.port())
        };
        Some(CloudDatabase { source, region: region.to_owned(), about: about.clone() })
    });
    ends.collect()
}

fn instance(instance: &DbInstance, region: &str) -> Option<CloudDatabase> {
    // The cluster has better addresses, which stay when another server takes over.
    if instance.db_cluster_identifier().is_some() {
        return None;
    }
    let (engine, label) = engine(instance.engine()?)?;
    let end = instance.endpoint()?;
    let source = DataSource {
        user: instance.master_username().unwrap_or_default().to_owned(),
        database: database(engine, instance.db_name()),
        ..server(instance.db_instance_identifier()?, engine, end.address()?, end.port())
    };
    Some(CloudDatabase { source, region: region.to_owned(), about: about(label, instance.engine_version()) })
}

fn database(engine: Engine, name: Option<&str>) -> String {
    let default = if engine == Engine::Postgres { POSTGRES_DATABASE } else { "" };
    name.filter(|name| !name.is_empty()).unwrap_or(default).to_owned()
}

fn cache(name: &str, engine: Engine, end: &Endpoint, is_encrypted: bool) -> Option<DataSource> {
    // Without it, the server would close the connection and say nothing.
    let tls = if is_encrypted { TlsMode::Require } else { engine.default_tls() };
    Some(DataSource { tls, ..server(name, engine, end.address()?, end.port()) })
}

fn replication_group(group: &ReplicationGroup, region: &str) -> Vec<CloudDatabase> {
    let (engine, label) = group.engine().and_then(engine).unwrap_or((Engine::Redis, "Redis"));
    let Some(name) = group.replication_group_id() else { return Vec::new() };
    let is_encrypted = group.transit_encryption_enabled() == Some(true);
    let reader = format!("{name} reader");
    // The keys of a cluster are spread over several groups of servers, with one address for all.
    let ends = match (group.configuration_endpoint(), group.node_groups()) {
        (Some(end), _) => vec![(name, end, false)],
        (None, [servers, ..]) => {
            let first = servers.primary_endpoint().map(|end| (name, end, false));
            let others = servers.reader_endpoint().map(|end| (reader.as_str(), end, true));
            first.into_iter().chain(others).collect()
        }
        (None, []) => Vec::new(),
    };
    let ends = ends.into_iter().filter_map(|(name, end, read_only)| {
        let source = DataSource { read_only, ..cache(name, engine, end, is_encrypted)? };
        Some(CloudDatabase { source, region: region.to_owned(), about: label.to_owned() })
    });
    ends.collect()
}

fn single_cache(found: &CacheCluster, region: &str) -> Option<CloudDatabase> {
    let (engine, label) = engine(found.engine()?)?;
    let end = found.cache_nodes().first()?.endpoint()?;
    let is_encrypted = found.transit_encryption_enabled() == Some(true);
    let source = cache(found.cache_cluster_id()?, engine, end, is_encrypted)?;
    Some(CloudDatabase { source, region: region.to_owned(), about: about(label, found.engine_version()) })
}

fn serverless_cache(found: &ServerlessCache, region: &str) -> Option<CloudDatabase> {
    let (engine, label) = engine(found.engine()?)?;
    let source = cache(found.serverless_cache_name()?, engine, found.endpoint()?, true)?;
    let about = about(label, found.major_engine_version()) + " Serverless";
    Some(CloudDatabase { source, region: region.to_owned(), about })
}

#[cfg(test)]
mod tests {
    use aws_sdk_elasticache::types::CacheNode;

    use super::*;

    /// The server for the other tests does not know the addresses of these.
    #[test]
    fn caches_without_copies_are_found() {
        let end = |host: &str| Endpoint::builder().address(host).port(6380).build();
        let node = CacheNode::builder().endpoint(end("cache.example")).build();
        let single = CacheCluster::builder().cache_cluster_id("cache").engine("valkey").engine_version("8.0");
        let single = single_cache(&single.cache_nodes(node).build(), "eu-west-1").unwrap();
        assert_eq!((single.source.host.as_str(), single.source.port), ("cache.example", 6380));
        assert_eq!((single.about.as_str(), single.source.tls), ("Valkey 8.0", TlsMode::Disable));

        let serverless = ServerlessCache::builder().serverless_cache_name("tiny").engine("redis");
        let serverless = serverless.major_engine_version("7").endpoint(end("tiny.example")).build();
        let serverless = serverless_cache(&serverless, "eu-west-1").unwrap();
        assert_eq!((serverless.about.as_str(), serverless.source.tls), ("Redis 7 Serverless", TlsMode::Require));

        let memcached = CacheCluster::builder().cache_cluster_id("old").engine("memcached").build();
        assert_eq!(single_cache(&memcached, "eu-west-1"), None);
    }
}
