//! Who may ask, and how requests come in.

use std::{convert::Infallible, sync::Arc, time::Duration};

use http_body_util::{BodyExt as _, Full, Limited};
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode,
    body::{Bytes, Incoming},
    header::{ALLOW, AUTHORIZATION, CONTENT_TYPE, HOST, HeaderName, ORIGIN, WWW_AUTHENTICATE},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use ring::digest::{SHA256, digest};
use tokio::{net::TcpListener, task::JoinSet, time};

use crate::{Host, protocol::Reply, readers::Readers};

pub(crate) const PATH: &str = "/mcp";
const MOST_BYTES: usize = 1 << 20;
const MOST_CONNECTIONS: usize = 64;
/// How long a client may take to send a request, and how long a connection may stay unused.
const PATIENCE: Duration = Duration::from_secs(60);

pub(crate) struct Service<H> {
    pub readers: Readers<H>,
    /// Comparing the digests of two keys takes as long for a good guess as for a bad one.
    key: Vec<u8>,
}

/// The connections end with this future, and with each of them what it waits for.
pub(crate) async fn serve<H: Host>(listener: TcpListener, service: Arc<Service<H>>) {
    let mut connections = JoinSet::new();
    let mut tidy = time::interval(Duration::from_secs(60));
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) if connections.len() < MOST_CONNECTIONS => {
                    let service = service.clone();
                    connections.spawn(async move {
                        let answer = service_fn(async |request| Ok::<_, Infallible>(service.answer(request).await));
                        let mut http = http1::Builder::new();
                        http.timer(TokioTimer::new()).header_read_timeout(PATIENCE).max_buf_size(64 << 10);
                        // When the client goes away, this ends, and with it the query that the client waits for.
                        let _ = http.serve_connection(TokioIo::new(stream), answer).await;
                    });
                }
                Ok(_) => {}
                // Such as too many open files. It passes, but not at once.
                Err(_) => time::sleep(Duration::from_millis(100)).await,
            },
            Some(_) = connections.join_next() => {}
            _ = tidy.tick() => service.readers.close_unused(),
        }
    }
}

impl<H: Host> Service<H> {
    pub fn new(readers: Readers<H>, key: &str) -> Self {
        Self { readers, key: digest(&SHA256, key.as_bytes()).as_ref().to_vec() }
    }

    async fn answer(&self, request: Request<Incoming>) -> Response<Full<Bytes>> {
        if request.uri().path() != PATH {
            return empty(StatusCode::NOT_FOUND);
        }
        if let Err(response) = self.check(request.headers()) {
            return response;
        }
        // The other methods are for servers that have something to say by themselves.
        if request.method() != Method::POST {
            return with_header(empty(StatusCode::METHOD_NOT_ALLOWED), ALLOW, "POST");
        }
        if !text(request.headers(), CONTENT_TYPE).starts_with("application/json") {
            return empty(StatusCode::UNSUPPORTED_MEDIA_TYPE);
        }
        let (parts, body) = request.into_parts();
        let body = match time::timeout(PATIENCE, Limited::new(body, MOST_BYTES).collect()).await {
            Ok(Ok(body)) => body.to_bytes(),
            Ok(Err(_)) => return empty(StatusCode::PAYLOAD_TOO_LARGE),
            Err(_) => return empty(StatusCode::REQUEST_TIMEOUT),
        };
        let Reply { status, body } = self.reply(&parts.headers, &body).await;
        let mut response = Response::new(Full::from(body.map(|body| body.to_string()).unwrap_or_default()));
        *response.status_mut() = status;
        with_header(response, CONTENT_TYPE, "application/json")
    }

    fn check(&self, headers: &HeaderMap) -> Result<(), Response<Full<Bytes>>> {
        // A web page can give its own name the address of this computer. Its requests still have that name in
        // here. An AI tool is no page, so it has no reason to send an origin.
        let host = text(headers, HOST);
        let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
        if !matches!(name, "127.0.0.1" | "localhost") || headers.contains_key(ORIGIN) {
            return Err(empty(StatusCode::FORBIDDEN));
        }
        let key = text(headers, AUTHORIZATION).split_once(' ').filter(|(kind, _)| kind.eq_ignore_ascii_case("bearer"));
        match key.is_some_and(|(_, key)| digest(&SHA256, key.trim().as_bytes()).as_ref() == self.key) {
            true => Ok(()),
            false => Err(with_header(empty(StatusCode::UNAUTHORIZED), WWW_AUTHENTICATE, "Bearer")),
        }
    }
}

/// Empty if there is no such header.
pub(crate) fn text(headers: &HeaderMap, name: impl hyper::header::AsHeaderName) -> &str {
    headers.get(name).and_then(|value| value.to_str().ok()).unwrap_or_default()
}

fn empty(status: StatusCode) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::default());
    *response.status_mut() = status;
    response
}

fn with_header(mut response: Response<Full<Bytes>>, name: HeaderName, value: &'static str) -> Response<Full<Bytes>> {
    response.headers_mut().insert(name, hyper::header::HeaderValue::from_static(value));
    response
}
