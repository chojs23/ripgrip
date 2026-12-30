//! The login in the browser of the user, with OAuth 2.0 and OpenID Connect.
//!
//! The browser goes to the page of whoever knows the user, and comes back to a port that only this computer can reach.
//! What it brings is a code, which is only good together with a secret that never leaves this app (PKCE, RFC 7636).
//! Tokens stay in memory, and no message has one in it.

use std::{
    io,
    net::{Ipv4Addr, Ipv6Addr},
    time::{Duration, Instant, SystemTime},
};

use aws_smithy_http_client::{
    Connector,
    tls::{Provider, rustls_provider::CryptoMode},
};
use aws_smithy_runtime_api::client::{http::HttpConnector as _, orchestrator::HttpRequest};
use aws_smithy_types::{body::SdkBody, byte_stream::ByteStream};
use base64::prelude::{BASE64_URL_SAFE_NO_PAD, Engine as _};
use ring::{
    digest,
    rand::{SecureRandom as _, SystemRandom},
};
use serde::Deserialize;
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::{TcpListener, TcpStream},
    time::timeout,
};

use crate::{
    DbError, ProxyLogin, Result,
    aws::reason,
    entra,
    session::{connection_error, mongodb},
};

const TIME_FOR_ANSWER: Duration = Duration::from_secs(20);
/// Somebody may have to look for their phone.
const TIME_FOR_USER: Duration = Duration::from_secs(300);
/// What only lasts this long is not used any more, as the clock of the server can be ahead.
const MARGIN: Duration = Duration::from_secs(120);
/// If nobody says when a token ends.
const SHORTEST: Duration = Duration::from_secs(300);
const LONGEST_REQUEST: usize = 64 << 10;

/// Asks for new tokens from now on. Somebody else can be logged in meanwhile.
pub fn forget_tokens() {
    entra::TOKENS.forget_all();
    mongodb::forget_tokens();
}

pub(crate) struct Token {
    pub text: String,
    /// By the clock on the wall, as the other one stands still while a laptop sleeps.
    pub ends: SystemTime,
    /// Gets the next one without the user.
    pub refresh: Option<String>,
}

impl Token {
    /// Reads the answer of whoever gives out tokens. No refusal in it means that it is from somebody else.
    pub fn read((is_success, body): (bool, Vec<u8>)) -> std::result::Result<Self, Option<Refusal>> {
        #[derive(Deserialize)]
        struct Answer {
            access_token: String,
            expires_in: Option<u64>,
            refresh_token: Option<String>,
        }
        match serde_json::from_slice(&body) {
            Ok(Answer { access_token, expires_in, refresh_token }) if is_success => Ok(Self {
                text: access_token,
                ends: SystemTime::now() + expires_in.map_or(SHORTEST, Duration::from_secs),
                refresh: refresh_token,
            }),
            _ => Err(serde_json::from_slice(&body).ok()),
        }
    }
}

/// The token of somebody. It is locked while one session asks for it, so that all others wait for the same one.
pub(crate) type Slot = tokio::sync::Mutex<Kept>;

#[derive(Default)]
pub(crate) struct Kept {
    token: Option<Token>,
    failure: Option<(Instant, DbError)>,
}

impl Kept {
    /// What there is for a session that has been waiting since `asked`. Several of them start at once, and one page in
    /// the browser is enough for all.
    pub fn known(&self, asked: Instant) -> Option<Result<String>> {
        let good = self.token.as_ref().filter(|token| token.ends > SystemTime::now() + MARGIN);
        let failure = self.failure.as_ref().filter(|(failed, _)| *failed > asked);
        good.map(|token| Ok(token.text.clone())).or_else(|| failure.map(|(_, error)| Err(error.clone())))
    }

    pub fn refresh(&self) -> Option<&str> {
        self.token.as_ref()?.refresh.as_deref()
    }

    pub fn keep(&mut self, token: Result<Token>) -> Result<String> {
        match token {
            Ok(token) => Ok(self.token.insert(token).text.clone()),
            Err(error) => {
                self.failure = Some((Instant::now(), error.clone()));
                Err(error)
            }
        }
    }

    /// The server does not take it any more. The next one can still come without the user.
    pub fn expire(&mut self) {
        if let Some(token) = &mut self.token {
            token.ends = SystemTime::UNIX_EPOCH;
        }
    }
}

/// Where the browser starts and where the tokens are.
#[derive(Deserialize)]
pub(crate) struct Issuer {
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    #[serde(default)]
    scopes_supported: Vec<String>,
}

impl Issuer {
    pub fn new(authorization_endpoint: String, token_endpoint: String) -> Self {
        Self { authorization_endpoint, token_endpoint, scopes_supported: Vec::new() }
    }

    pub fn knows_scope(&self, scope: &str) -> bool {
        self.scopes_supported.iter().any(|known| known == scope)
    }

    /// Asks an address of OpenID Connect, such as `https://login.example.com`, for its places.
    pub async fn at(address: &str, proxy: Option<&ProxyLogin>) -> Result<Self> {
        let place = format!("{}/.well-known/openid-configuration", address.trim_end_matches('/'));
        let (is_success, body) = ask(address, HttpRequest::get(place).map_err(connection_error)?, proxy).await?;
        let issuer = serde_json::from_slice::<Self>(&body).ok().filter(|_| is_success);
        let issuer = issuer.ok_or_else(|| connection_error(format!("{address} does not know OpenID Connect")))?;
        for place in [&issuer.authorization_endpoint, &issuer.token_endpoint] {
            check(place)?;
        }
        Ok(issuer)
    }
}

/// The codes and tokens on the way are as good as a password. A server names the address, and it goes to the system to
/// open it, so it must not be anything else than that.
fn check(address: &str) -> Result<()> {
    let is_url = address.chars().all(|c| c.is_ascii_graphic() && !"\"'<>\\^`{|}".contains(c));
    let is_safe = address.starts_with("https://") || cfg!(test) && address.starts_with("http://127.0.0.1:");
    match is_url && is_safe {
        true => Ok(()),
        false => Err(connection_error(format!("The login is at an address that is not safe: {address}"))),
    }
}

/// The app that the user logs in to.
pub(crate) struct Client<'a> {
    pub id: &'a str,
    pub scopes: &'a str,
    /// Who it probably is, so that the page can fill it in.
    pub user: &'a str,
    /// Where the browser comes back to. Some only accept one address, and others any port.
    pub port: Option<u16>,
    pub path: &'a str,
    /// Asks which account it is, even if the browser already knows one.
    pub can_choose: bool,
}

pub(crate) const TOKEN_NEEDS_TLS: &str = "This login needs TLS that verifies the certificate and the host. Anybody who \
                                          reads the token on the way could use it.";

/// Opens a page. Tests are their own browser.
pub(crate) type Browser = fn(&str) -> io::Result<()>;

pub(crate) fn browser(address: &str) -> io::Result<()> {
    open::that_detached(address)
}

impl Client<'_> {
    async fn log_in(&self, issuer: &Issuer, browser: Browser, proxy: Option<&ProxyLogin>) -> Result<Token> {
        let port = self.port.unwrap_or_default();
        let busy = |error| connection_error(format!("The port {port} for the way back from the browser: {error}"));
        let here = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await.map_err(busy)?;
        let port = here.local_addr().map_err(connection_error)?.port();
        // Some browsers try this address of `localhost` first, and another program could be there.
        let here_too = TcpListener::bind((Ipv6Addr::LOCALHOST, port)).await.ok();
        let (state, secret) = (random()?, random()?);
        let challenge = BASE64_URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, secret.as_bytes()));
        let back = format!("http://localhost:{port}{}", self.path.trim_end_matches('/'));
        let mut fields = vec![
            ("response_type", "code"),
            ("client_id", self.id),
            ("redirect_uri", &back),
            ("scope", self.scopes),
            ("state", &state),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ];
        if !self.user.is_empty() {
            fields.push(("login_hint", self.user));
        }
        if self.can_choose {
            fields.push(("prompt", "select_account"));
        }
        let page = &issuer.authorization_endpoint;
        let start = if page.contains('?') { '&' } else { '?' };
        browser(&format!("{page}{start}{}", form(&fields)))
            .map_err(|error| connection_error(format!("The browser does not open: {error}")))?;

        let coming_back = async {
            loop {
                let stream = match &here_too {
                    Some(here_too) => tokio::select! { one = here.accept() => one, other = here_too.accept() => other },
                    None => here.accept().await,
                };
                // Others can come here too, such as the browser for an icon of the page.
                if let Ok((stream, _)) = stream
                    && let Ok(Some(answer)) = timeout(TIME_FOR_ANSWER, visit(stream, self.path, &state)).await
                {
                    return answer;
                }
            }
        };
        let late =
            |_| connection_error(format!("Nobody has logged in in the browser for {} s", TIME_FOR_USER.as_secs()));
        let code = timeout(TIME_FOR_USER, coming_back).await.map_err(late)??;
        let fields = [
            ("grant_type", "authorization_code"),
            ("client_id", self.id),
            ("code", &code),
            ("redirect_uri", &back),
            ("code_verifier", &secret),
        ];
        fetch(&issuer.token_endpoint, &fields, proxy).await
    }

    /// Gets a token without the user if there is a way, and otherwise with them.
    pub async fn token(
        &self,
        issuer: &Issuer,
        refresh: Option<&str>,
        browser: Browser,
        proxy: Option<&ProxyLogin>,
    ) -> Result<Token> {
        if let Some(refresh) = refresh
            && let Ok(token) = self.renew(issuer, refresh, proxy).await
        {
            return Ok(token);
        }
        self.log_in(issuer, browser, proxy).await
    }

    async fn renew(&self, issuer: &Issuer, refresh: &str, proxy: Option<&ProxyLogin>) -> Result<Token> {
        let fields = [
            ("grant_type", "refresh_token"),
            ("client_id", self.id),
            ("refresh_token", refresh),
            ("scope", self.scopes),
        ];
        let token = fetch(&issuer.token_endpoint, &fields, proxy).await?;
        // The old one stays good if there is no other.
        Ok(Token { refresh: token.refresh.or_else(|| Some(refresh.to_owned())), ..token })
    }
}

/// Reads what the browser brings. `None` if it is not from the page that was opened.
async fn visit(mut stream: TcpStream, path: &str, state: &str) -> Option<Result<String>> {
    let mut request = Vec::new();
    while !request.windows(4).any(|end| end == b"\r\n\r\n") {
        if request.len() > LONGEST_REQUEST || stream.read_buf(&mut request).await.ok()? == 0 {
            return None;
        }
    }
    let request = String::from_utf8_lossy(&request);
    let target = request.strip_prefix("GET ")?.split(' ').next()?;
    let (place, query) = target.split_once('?').unwrap_or((target, ""));
    let field = |name: &str| {
        let fields = query.split('&').filter_map(|field| field.split_once('='));
        fields.filter(|(other, _)| *other == name).map(|(_, value)| decode(value)).next()
    };
    let is_ours = place == path && field("state").as_deref() == Some(state);
    let answer = is_ours.then(|| match field("code") {
        Some(code) => Ok(code),
        None => {
            let reason = field("error_description").or_else(|| field("error")).unwrap_or_default();
            Err(connection_error(format!("The login in the browser has failed: {reason}")))
        }
    });
    let (status, sign) = match &answer {
        Some(Ok(_)) => ("200 OK", "&#10003;"),
        Some(Err(_)) => ("200 OK", "&#10007;"),
        None => ("404 Not Found", ""),
    };
    let page = format!(
        "<!doctype html><meta charset=utf-8><title>ripgrip</title><style>body{{font:32px system-ui;display:grid;\
         place-content:center;height:90vh;color-scheme:light dark}}</style><p>ripgrip {sign}"
    );
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\
         \r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
        page.len()
    );
    let _ = stream.write_all((head + &page).as_bytes()).await;
    let _ = stream.shutdown().await;
    answer
}

async fn fetch(address: &str, fields: &[(&str, &str)], proxy: Option<&ProxyLogin>) -> Result<Token> {
    Token::read(send_form(address, fields, proxy).await?).map_err(|refusal| {
        let problem = "The login in the browser gives no token";
        connection_error(refusal.map_or(problem.into(), |refusal| format!("{problem}: {}", refusal.reason())))
    })
}

/// Why there is no token, as RFC 6749 has it.
#[derive(Deserialize)]
pub(crate) struct Refusal {
    pub error: String,
    #[serde(rename = "error_description", default)]
    reason: String,
}

impl Refusal {
    /// Without the numbers for the support that Microsoft puts behind the reason.
    pub fn reason(&self) -> &str {
        let reason = self.reason.split("Trace ID:").next().map(str::trim);
        reason.filter(|text| !text.is_empty()).unwrap_or(&self.error)
    }
}

pub(crate) async fn send_form(
    address: &str,
    fields: &[(&str, &str)],
    proxy: Option<&ProxyLogin>,
) -> Result<(bool, Vec<u8>)> {
    let mut request = HttpRequest::new(SdkBody::from(form(fields)));
    request.set_method("POST").map_err(connection_error)?;
    request.set_uri(address.to_owned()).map_err(connection_error)?;
    request.headers_mut().insert("content-type", "application/x-www-form-urlencoded");
    ask(address, request, proxy).await
}

/// Returns whether it was a success, and the answer.
async fn ask(address: &str, request: HttpRequest, proxy: Option<&ProxyLogin>) -> Result<(bool, Vec<u8>)> {
    check(address)?;
    let host = address.split("://").last().and_then(|rest| rest.split(['/', ':']).next()).unwrap_or_default();
    let proxy = proxy.filter(|login| !login.proxy.excepts(host));
    let proxy = proxy.map(|proxy| proxy.for_http(host)).transpose()?;
    let mut connector = Connector::builder().tls_provider(Provider::Rustls(CryptoMode::Ring));
    connector.set_proxy_config(proxy);
    let connector = connector.build();
    let cannot = |reason: String| connection_error(format!("Cannot reach {host}: {reason}"));
    let asking = async {
        let response = connector.call(request).await.map_err(|error| cannot(reason(&error)))?;
        let is_success = response.status().is_success();
        let body = ByteStream::new(response.into_body()).collect().await;
        Ok::<_, DbError>((is_success, body.map_err(|error| cannot(reason(&error)))?.to_vec()))
    };
    let late = |_| cannot(format!("no answer after {} s", TIME_FOR_ANSWER.as_secs()));
    timeout(TIME_FOR_ANSWER, asking).await.map_err(late)?
}

fn random() -> Result<String> {
    let mut bytes = [0; 32];
    SystemRandom::new().fill(&mut bytes).map_err(|_| connection_error("There are no random numbers"))?;
    Ok(BASE64_URL_SAFE_NO_PAD.encode(bytes))
}

fn form(fields: &[(&str, &str)]) -> String {
    fields.iter().map(|(name, value)| format!("{name}={}", encode(value))).collect::<Vec<_>>().join("&")
}

/// For a form and a URL. The one for the URLs of data sources leaves letters such as `é` as they are.
pub(crate) fn encode(text: &str) -> String {
    text.bytes().fold(String::new(), |encoded, byte| match byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
        true => encoded + &char::from(byte).to_string(),
        false => encoded + &format!("%{byte:02X}"),
    })
}

fn decode(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((first, others)) = rest.split_first() {
        let hex = others.get(..2).and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        (rest, _) = match (first, hex) {
            (b'%', Some(byte)) => (&others[2..], bytes.push(byte)),
            (b'+', _) => (others, bytes.push(b' ')),
            _ => (others, bytes.push(*first)),
        };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io;

    use base64::prelude::{BASE64_URL_SAFE_NO_PAD, Engine as _};
    use ring::digest;
    use tokio::{
        io::{AsyncReadExt as _, AsyncWriteExt as _},
        net::{TcpListener, TcpStream},
    };

    use super::decode;

    /// Stands in for whoever knows the user. It returns what the browser and the app have asked for.
    pub async fn issuer() -> (String, tokio::task::JoinHandle<(String, String)>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let own = address.clone();
        let asked = tokio::spawn(async move {
            let mut page = String::new();
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = String::new();
                while !request.contains("\r\n\r\n")
                    || request.starts_with("POST") && !request.contains("code_verifier=")
                {
                    let mut part = [0; 4096];
                    let count = stream.read(&mut part).await.unwrap();
                    request.push_str(std::str::from_utf8(&part[..count]).unwrap());
                }
                let answer = if request.contains("openid-configuration") {
                    format!(
                        r#"{{"authorization_endpoint": "{own}/authorize", "token_endpoint": "{own}/token",
                             "scopes_supported": ["openid", "offline_access"]}}"#
                    )
                } else if request.starts_with("GET") {
                    page = request.split(' ').nth(1).unwrap().to_owned();
                    String::new()
                } else {
                    // Only who has started the login knows the secret behind the challenge.
                    let secret = digest::digest(&digest::SHA256, field(&request, "code_verifier").as_bytes());
                    assert_eq!(BASE64_URL_SAFE_NO_PAD.encode(secret), field(&page, "code_challenge"));
                    r#"{"access_token": "g.h.i", "expires_in": 3600, "refresh_token": "next"}"#.into()
                };
                let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", answer.len());
                stream.write_all(format!("{head}{answer}").as_bytes()).await.unwrap();
                if request.starts_with("POST") {
                    return (page, request);
                }
            }
        });
        (address, asked)
    }

    pub fn field(request: &str, name: &str) -> String {
        let fields = request.split(['?', '&', '\n']).filter_map(|field| field.split_once('='));
        decode(fields.filter(|(other, _)| *other == name).map(|(_, value)| value).next().unwrap())
    }

    /// Opens the page, logs in at once, and goes back to where the page has to lead.
    pub fn browser(address: &str) -> io::Result<()> {
        let address = address.to_owned();
        tokio::spawn(async move {
            let host = address.strip_prefix("http://").unwrap().split('/').next().unwrap().to_owned();
            visit(&host, &address).await;
            let back = field(&address, "redirect_uri");
            let host =
                back.strip_prefix("http://").unwrap().split('/').next().unwrap().replace("localhost", "127.0.0.1");
            visit(
                &host,
                &format!("{back}/?code=one&state={}", field(&address, "state")).replace("redirect/", "redirect"),
            )
            .await;
        });
        Ok(())
    }

    async fn visit(host: &str, address: &str) {
        let place = address.strip_prefix("http://").unwrap().split_once('/').unwrap().1;
        let mut stream = TcpStream::connect(host).await.unwrap();
        stream.write_all(format!("GET /{place} HTTP/1.1\r\nHost: {host}\r\n\r\n").as_bytes()).await.unwrap();
        stream.read_to_end(&mut Vec::new()).await.unwrap();
    }
}
