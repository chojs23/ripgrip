//! The servers of a cluster, which only has a name, as in `mongodb+srv://cluster0.abcde.mongodb.net`.
//!
//! Such a name has no address. A name server has a list with the servers behind it, and that list changes
//! when the cluster does. There can be options next to it, which this does not read: where the users are and
//! which servers belong together also comes out after connecting.

use hickory_resolver::{Resolver, TokioResolver, proto::rr::RData};

use crate::{DbError, ErrorKind, Result, session::connection_error};

pub(crate) async fn servers(cluster: &str) -> Result<Vec<(String, u16)>> {
    let resolver = Resolver::builder_tokio().and_then(|builder| builder.build()).map_err(connection_error)?;
    listed(&resolver, cluster).await
}

async fn listed(resolver: &TokioResolver, cluster: &str) -> Result<Vec<(String, u16)>> {
    let cluster = cluster.trim().trim_end_matches('.').to_ascii_lowercase();
    let refused = |message: String| DbError::new(ErrorKind::Connection, message);
    // With the dot at the end, nobody looks for the name below the domain of this computer.
    let found = resolver.srv_lookup(format!("_mongodb._tcp.{cluster}.")).await.map_err(|error| {
        match error.is_no_records_found() {
            true => refused(format!("There is no cluster with the name {cluster}")),
            false => connection_error(error),
        }
    })?;
    let servers = found.answers().iter().filter_map(|record| match &record.data {
        RData::SRV(server) => Some((server.target.to_ascii().trim_end_matches('.').to_ascii_lowercase(), server.port)),
        _ => None,
    });
    let servers: Vec<_> = servers.collect();
    // Whoever changes the answer of the name server could lead the user to a server of their own.
    let domain = cluster.split_once('.').map(|(_, domain)| domain).filter(|domain| domain.contains('.'));
    let end = format!(".{}", domain.unwrap_or(&cluster));
    match servers.iter().find(|(server, _)| !server.ends_with(&end)) {
        Some((server, _)) => Err(refused(format!("{server} does not belong to the cluster {cluster}"))),
        None => Ok(servers),
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use hickory_resolver::{
        config::{ConnectionConfig, NameServerConfig, ResolverConfig},
        net::runtime::TokioRuntimeProvider,
        proto::{
            op::Message,
            rr::{Name, Record, rdata::SRV},
        },
    };
    use tokio::net::UdpSocket;

    use super::*;

    /// Answers every question with these servers.
    async fn name_server(servers: &'static [(&str, u16)]) -> TokioResolver {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let mut connection = ConnectionConfig::udp();
        connection.port = socket.local_addr().unwrap().port();
        tokio::spawn(async move {
            let mut question = [0; 512];
            loop {
                let (length, from) = socket.recv_from(&mut question).await.unwrap();
                let asked = Message::from_vec(&question[..length]).unwrap();
                let mut answer = Message::response(asked.metadata.id, asked.metadata.op_code);
                let query = asked.queries[0].clone();
                for (server, port) in servers {
                    let server = SRV::new(0, 0, *port, Name::from_ascii(server).unwrap());
                    answer.add_answer(Record::from_rdata(query.name().clone(), 60, RData::SRV(server)));
                }
                answer.add_query(query);
                socket.send_to(&answer.to_vec().unwrap(), from).await.unwrap();
            }
        });
        let server = NameServerConfig::new(Ipv4Addr::LOCALHOST.into(), true, vec![connection]);
        let config = ResolverConfig::from_parts(None, Vec::new(), vec![server]);
        Resolver::builder_with_config(config, TokioRuntimeProvider::default()).build().unwrap()
    }

    #[tokio::test]
    async fn the_name_of_a_cluster_leads_to_its_servers() {
        let resolver = name_server(&[("a.abc.example.net.", 27017), ("b.abc.example.net.", 27018)]).await;
        let servers = listed(&resolver, "Shop.abc.example.net").await.unwrap();
        assert_eq!(servers, [("a.abc.example.net".into(), 27017), ("b.abc.example.net".into(), 27018)]);
    }
}
