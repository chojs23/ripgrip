//! Finds databases in the AWS account that `compose.yaml` plays.
//!
//! Needs `docker compose up -d --wait` and runs with `cargo test -p ripgrip-db -- --include-ignored`.

use aws_config::{BehaviorVersion, Region};
use aws_credential_types::Credentials;
use ripgrip_db::{
    DataSource, Engine,
    cloud::{CloudDatabase, find},
};

const URL: &str = "http://127.0.0.1:55000";

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn finds_the_databases_of_an_account() {
    let settings = |region: &'static str| async move {
        let http = aws_smithy_http_client::Builder::new().build_http();
        let settings = aws_config::defaults(BehaviorVersion::latest()).http_client(http).endpoint_url(URL);
        let key = Credentials::new("test", "test", None, None, "test");
        settings.region(Region::new(region)).credentials_provider(key).load().await
    };
    // They are still there if the test ran before.
    let (london, paris) = (settings("eu-west-2").await, settings("eu-west-3").await);
    let rds = aws_sdk_rds::Client::new(&london);
    let cluster = rds.create_db_cluster().db_cluster_identifier("shop").engine("aurora-mysql").database_name("shop");
    let _ = cluster.master_username("admin").master_user_password("secret-1234").send().await;
    for (name, engine) in [("crm", "postgres"), ("ledger", "oracle-ee")] {
        let server = rds.create_db_instance().db_instance_identifier(name).engine(engine).allocated_storage(20);
        let server = server.db_instance_class("db.t3.micro").master_username("owner");
        let _ = server.master_user_password("secret-1234").send().await;
    }
    let member = rds.create_db_instance().db_instance_identifier("shop-1").db_cluster_identifier("shop");
    let _ = member.engine("aurora-mysql").db_instance_class("db.t3.medium").send().await;
    let cache = aws_sdk_elasticache::Client::new(&paris).create_replication_group().replication_group_id("sessions");
    let cache = cache.replication_group_description("-").engine("redis").cache_node_type("cache.t3.micro");
    let _ = cache.num_node_groups(1).transit_encryption_enabled(true).send().await;

    let account = DataSource { host: URL.into(), ..DataSource::new(Engine::DynamoDb) };
    let found = find(&account, &["eu-west-2".into(), "eu-west-3".into()], None, None).await.unwrap();
    let shown = |found: &CloudDatabase| {
        let source = &found.source;
        // The server makes up the rest of the names and some versions.
        let host = source.host.split('.').next().unwrap_or_default();
        let place = format!("{}@{host}:{}/{}", source.user, source.port, source.database);
        let rights = if source.read_only { "read-only" } else { "writable" };
        let about = found.about.rsplit_once(' ').map_or(found.about.as_str(), |(name, _)| name);
        format!("{} {}: {about}, {place}, {:?}, {rights}", found.region, source.name, source.tls)
    };
    let all: Vec<_> = found.databases.iter().map(shown).collect();
    let expected = [
        "eu-west-2 crm: PostgreSQL, owner@crm:5432/postgres, Prefer, writable",
        "eu-west-2 shop: Aurora MySQL, admin@shop:3306/shop, Prefer, writable",
        "eu-west-2 shop reader: Aurora MySQL, admin@shop:3306/shop, Prefer, read-only",
        "eu-west-3 sessions: Redis, @master:6379/, Require, writable",
    ];
    assert_eq!(all, expected);
    // This server does not know serverless caches. That does not hide the others.
    assert!(found.problems.iter().all(|problem| problem.services == "ElastiCache"), "{:?}", found.problems);
}
