//! Requests over HTTPS, for the few servers that are no databases.

use std::time::Duration;

use aws_smithy_http_client::{
    Connector,
    tls::{Provider, rustls_provider::CryptoMode},
};
use aws_smithy_runtime_api::client::{http::HttpConnector as _, orchestrator::HttpRequest};
use aws_smithy_types::{body::SdkBody, byte_stream::ByteStream};
use tokio::time::timeout;

use crate::{DbError, ProxyLogin, Result, aws::reason, session::connection_error};

const TIME_FOR_ANSWER: Duration = Duration::from_secs(20);

pub(crate) struct Response {
    host: String,
    pub status: u16,
    /// Where to look instead.
    pub location: Option<String>,
    body: ByteStream,
}

/// Whether nobody on the way can read or change what is sent.
pub(crate) fn is_safe(address: &str) -> bool {
    let is_url = address.chars().all(|c| c.is_ascii_graphic() && !"\"'<>\\^`{|}".contains(c));
    // The servers of the tests have no certificate.
    let is_test = cfg!(debug_assertions) && address.starts_with("http://127.0.0.1:");
    is_url && (address.starts_with("https://") || is_test)
}

pub(crate) fn request(method: &str, address: &str, body: SdkBody) -> Result<HttpRequest> {
    let mut request = HttpRequest::new(body);
    request.set_method(method).map_err(connection_error)?;
    request.set_uri(address.to_owned()).map_err(connection_error)?;
    Ok(request)
}

/// The address has to be [safe](is_safe).
pub(crate) async fn send(address: &str, request: HttpRequest, proxy: Option<&ProxyLogin>) -> Result<Response> {
    let host = address.split("://").last().and_then(|rest| rest.split(['/', ':']).next()).unwrap_or_default();
    let proxy = proxy.filter(|login| !login.proxy.excepts(host));
    let proxy = proxy.map(|proxy| proxy.for_http(host)).transpose()?;
    let mut connector = Connector::builder().tls_provider(Provider::Rustls(CryptoMode::Ring));
    connector.set_proxy_config(proxy);
    let answer = in_time(host, connector.build().call(request)).await?;
    let response = answer.map_err(|error| cannot_reach(host, &reason(&error)))?;
    Ok(Response {
        host: host.to_owned(),
        status: response.status().as_u16(),
        location: response.headers().get("location").map(str::to_owned),
        body: ByteStream::new(response.into_body()),
    })
}

impl Response {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The next part of it, until there is no more.
    pub async fn part(&mut self) -> Result<Option<impl AsRef<[u8]> + use<>>> {
        let part = in_time(&self.host, self.body.next()).await?;
        part.transpose().map_err(|error| cannot_reach(&self.host, &reason(&error)))
    }

    /// All of it. One that is longer than `most` is no answer to what was asked.
    pub async fn whole(mut self, most: usize) -> Result<Vec<u8>> {
        let mut whole = Vec::new();
        while let Some(part) = self.part().await? {
            whole.extend_from_slice(part.as_ref());
            if whole.len() > most {
                return Err(cannot_reach(&self.host, "the answer is too long"));
            }
        }
        Ok(whole)
    }
}

async fn in_time<T>(host: &str, asking: impl Future<Output = T>) -> Result<T> {
    let late = |_| cannot_reach(host, &format!("no answer after {} s", TIME_FOR_ANSWER.as_secs()));
    timeout(TIME_FOR_ANSWER, asking).await.map_err(late)
}

fn cannot_reach(host: &str, reason: &str) -> DbError {
    connection_error(format!("Cannot reach {host}: {reason}"))
}
