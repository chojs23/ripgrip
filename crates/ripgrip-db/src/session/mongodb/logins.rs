//! The logins where somebody else than the server knows who the user is.

use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
    time::{Instant, SystemTime},
};

use aws_credential_types::provider::ProvideCredentials as _;
use aws_sigv4::{
    http_request::{SignableBody, SignableRequest, SigningSettings, sign},
    sign::v4::SigningParams,
};
use base64::prelude::{BASE64_STANDARD, Engine as _};
use bson::{Bson, Document, doc, spec::BinarySubtype};
use ring::rand::{SecureRandom as _, SystemRandom};

use super::server::{Server, Stream, accepted};
use crate::{
    DbError, ErrorKind, Result, aws,
    oauth::{Client, Issuer, Slot, TOKEN_NEEDS_TLS, Token},
    proxy::is_this_computer,
    session::{connection_error, kerberos::Kerberos},
    ways::Place,
};

/// Knows all users that the server has no password of.
const EXTERNAL: &str = "$external";

/// Who has logged in in the browser, and for which servers. A token goes nowhere else.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Visitor {
    servers: Vec<Place>,
    user: String,
    /// The address of whoever knows the user, and what this app is called there. The server names both.
    issuer: String,
    client: String,
}

static TOKENS: LazyLock<Mutex<HashMap<Visitor, Arc<Slot>>>> = LazyLock::new(Mutex::default);

pub fn forget_tokens() {
    TOKENS.lock().unwrap().clear();
}

/// A login that takes several messages.
struct Talk<'a> {
    stream: &'a mut Stream,
    id: Bson,
    is_done: bool,
}

impl<'a> Talk<'a> {
    /// Returns what the server says to the first message as well.
    async fn start(stream: &'a mut Stream, mechanism: &str, message: Vec<u8>) -> Result<(Self, Vec<u8>)> {
        let mut talk = Self { stream, id: Bson::Null, is_done: false };
        let start = doc! { "saslStart": 1, "mechanism": mechanism, "payload": binary(message), "$db": EXTERNAL };
        let answer = talk.exchange(&start).await?;
        Ok((talk, answer))
    }

    async fn say(&mut self, message: Vec<u8>) -> Result<Vec<u8>> {
        let id = self.id.clone();
        let next = doc! { "saslContinue": 1, "conversationId": id, "payload": binary(message), "$db": EXTERNAL };
        self.exchange(&next).await
    }

    async fn exchange(&mut self, command: &Document) -> Result<Vec<u8>> {
        let reply = accepted(self.stream.exchange(command).await?)?;
        self.id = reply.get("conversationId").cloned().unwrap_or(Bson::Int32(1));
        self.is_done = reply.get_bool("done").unwrap_or_default();
        Ok(reply.get_binary_generic("payload").cloned().unwrap_or_default())
    }
}

fn binary(bytes: Vec<u8>) -> bson::Binary {
    bson::Binary { subtype: BinarySubtype::Generic, bytes }
}

impl Server {
    pub(super) async fn show_ticket(&self, stream: &mut Stream) -> Result<()> {
        if self.user.is_empty() {
            return Err(connection_error(
                "The login with Kerberos needs the user of the ticket, as in ada@EXAMPLE.COM",
            ));
        }
        let (mut login, first) = Kerberos::start(format!("mongodb/{}", stream.place.0)).await?;
        let (mut talk, mut answer) = Talk::start(stream, "GSSAPI", first).await.map_err(|error| {
            unknown_user(error, "The server has no user for this Kerberos ticket, or does not trust it")
        })?;
        while !talk.is_done {
            let next = if login.is_done() {
                login.decline_protection(&answer, &self.user)?
            } else {
                let (going_on, next) = login.answer(answer).await?;
                login = going_on;
                next.unwrap_or_default()
            };
            answer = talk.say(next).await.map_err(|error| {
                unknown_user(error, "The server has no user for this Kerberos ticket, or does not trust it")
            })?;
        }
        Ok(())
    }

    /// Signs a question to AWS, "Who am I?", which the server then asks there. The secret key stays here.
    pub(super) async fn sign_for_aws(&self, stream: &mut Stream) -> Result<()> {
        const BODY: &str = "Action=GetCallerIdentity&Version=2011-06-15";
        const NO_CHANNEL_BINDING: i32 = b'n' as i32;

        let provider = self.aws.as_ref().ok_or_else(|| connection_error("There are no AWS credentials"))?;
        let credentials = provider.provide_credentials().await;
        let credentials = credentials.map_err(|error| aws::no_credentials(&error, &self.aws_profile))?;
        let mut own = [0; 32];
        SystemRandom::new().fill(&mut own).map_err(|_| connection_error("There are no random numbers"))?;
        let first = doc! { "r": binary(own.to_vec()), "p": NO_CHANNEL_BINDING }.to_vec().map_err(connection_error)?;
        let (mut talk, answer) = Talk::start(stream, "MONGODB-AWS", first).await?;
        let answer = Document::from_reader(&answer[..]).map_err(connection_error)?;
        let (nonce, host) = match (answer.get_binary_generic("s"), answer.get_str("h")) {
            (Ok(nonce), Ok(host)) if nonce.len() == 64 && nonce.starts_with(&own) && is_host(host) => (nonce, host),
            _ => return Err(connection_error("The server does not know the login with AWS")),
        };

        let (length, nonce) = (BODY.len().to_string(), BASE64_STANDARD.encode(nonce));
        let headers = [
            ("content-length", length.as_str()),
            ("content-type", "application/x-www-form-urlencoded"),
            ("host", host),
            ("x-mongodb-gs2-cb-flag", "n"),
            ("x-mongodb-server-nonce", &nonce),
        ];
        let token = credentials.session_token().map(ToOwned::to_owned);
        let identity = credentials.into();
        let settings = SigningParams::builder().identity(&identity).region(region_of(host)).name("sts");
        let settings = settings.time(SystemTime::now()).settings(SigningSettings::default()).build();
        let settings = settings.map_err(connection_error)?.into();
        let body = SignableBody::Bytes(BODY.as_bytes());
        let request = SignableRequest::new("POST", format!("https://{host}/"), headers.into_iter(), body);
        let (signed, _) = sign(request.map_err(connection_error)?, &settings).map_err(connection_error)?.into_parts();
        let (signed, _) = signed.into_parts();
        let header = |name: &str| signed.iter().find(|header| header.name() == name).map(|header| header.value());
        let mut last = doc! { "a": header("authorization"), "d": header("x-amz-date") };
        if let Some(token) = token {
            last.insert("t", token);
        }
        let last = last.to_vec().map_err(connection_error)?;
        let done = talk.say(last).await;
        done.map(|_| ()).map_err(|error| unknown_user(error, "The server has no user for this AWS account"))
    }
    /// The server says who knows the user, and wants a token from there.
    pub(super) async fn show_token(&self, stream: &mut Stream) -> Result<()> {
        if !self.is_verified && !is_this_computer(&stream.place.0) {
            return Err(connection_error(TOKEN_NEEDS_TLS));
        }
        let first = if self.user.is_empty() {
            doc! {}
        } else {
            doc! { "n": &self.user }
        };
        let first = first.to_vec().map_err(connection_error)?;
        loop {
            let (mut talk, answer) = self.in_time(Talk::start(stream, "MONGODB-OIDC", first.clone())).await?;
            let answer = Document::from_reader(&answer[..]).map_err(connection_error)?;
            let (Ok(issuer), Ok(client)) = (answer.get_str("issuer"), answer.get_str("clientId")) else {
                return Err(connection_error("The server does not know a login in the browser for this user"));
            };
            let visitor = Visitor {
                servers: self.seeds.clone(),
                user: self.user.clone(),
                issuer: issuer.to_owned(),
                client: client.to_owned(),
            };
            let slot = TOKENS.lock().unwrap().entry(visitor.clone()).or_default().clone();
            let asked = Instant::now();
            let mut kept = slot.lock().await;
            let known = kept.known(asked).transpose()?;
            let is_known = known.is_some();
            let token = match known {
                Some(token) => token,
                None => {
                    let scopes = answer.get_array("requestScopes").map(Vec::as_slice).unwrap_or_default();
                    let token = self.ask_in_browser(&visitor, scopes, kept.refresh()).await;
                    kept.keep(token)?
                }
            };
            let last = doc! { "jwt": token }.to_vec().map_err(connection_error)?;
            match self.in_time(talk.say(last)).await {
                Err(error) if error.kind == ErrorKind::Auth && is_known => kept.expire(),
                Err(error) => {
                    // Somebody else may log in the next time.
                    TOKENS.lock().unwrap().remove(&visitor);
                    return Err(unknown_user(error, "The server has no user for this account"));
                }
                Ok(_) => return Ok(()),
            }
        }
    }

    async fn ask_in_browser(&self, visitor: &Visitor, own: &[Bson], refresh: Option<&str>) -> Result<Token> {
        /// Apps are registered with this address for MongoDB.
        const WAY_BACK: (u16, &str) = (27097, "/redirect");

        let issuer = Issuer::at(&visitor.issuer, self.proxy.as_ref()).await?;
        let mut scopes = vec!["openid"];
        // It is for the next token, which then comes without the user.
        scopes.extend(["offline_access"].into_iter().filter(|scope| issuer.knows_scope(scope)));
        let own = own.iter().filter_map(Bson::as_str).filter(|scope| !scope.is_empty());
        scopes.extend(own.filter(|scope| !["openid", "offline_access"].contains(scope)));
        let client = Client {
            id: &visitor.client,
            scopes: &scopes.join(" "),
            user: &self.user,
            port: Some(WAY_BACK.0),
            path: WAY_BACK.1,
            can_choose: false,
        };
        client.token(&issuer, refresh, self.browser, self.proxy.as_ref()).await
    }
}

/// The server has said that the login has ended. The next one gets another token.
pub(super) async fn expire_token(server: &Server) {
    let own = |visitor: &Visitor| visitor.servers == server.seeds && visitor.user == server.user;
    let slots = |tokens: &HashMap<Visitor, Arc<Slot>>| {
        tokens.iter().filter(|(visitor, _)| own(visitor)).map(|(_, slot)| slot.clone()).collect::<Vec<_>>()
    };
    let slots = slots(&TOKENS.lock().unwrap());
    for slot in slots {
        slot.lock().await.expire();
    }
}

/// What the server names, so that nobody gets a signature for something else.
fn is_host(host: &str) -> bool {
    host.len() <= 255 && host.split('.').all(|part| !part.is_empty() && !part.contains(['/', ':', '@', ' ']))
}

/// `sts.eu-west-1.amazonaws.com` says it. The oldest address has none.
fn region_of(host: &str) -> &str {
    match host.split('.').nth(1) {
        Some(region) if host != "sts.amazonaws.com" => region,
        _ => "us-east-1",
    }
}

/// Another password would not help.
pub(super) fn unknown_user(error: DbError, problem: &str) -> DbError {
    match error.kind {
        ErrorKind::Auth => connection_error(format!("{problem}\n{}", error.message)),
        _ => error,
    }
}

#[cfg(test)]
mod tests {
    use bson::{Bson, Document, doc};
    use tokio::{
        io::{AsyncReadExt as _, AsyncWriteExt as _},
        net::TcpListener,
    };

    use super::{
        super::server::{Need, Server},
        binary,
    };
    use crate::{Credentials, DataSource, Engine, MongoLogin, TlsMode, Tunnels, oauth, ways::Ways};

    /// Stands in for a server that wants a token from `issuer`, and returns the one that it gets.
    async fn server(issuer: String) -> (u16, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let token = tokio::spawn(async move {
            let (mut client, _) = listener.accept().await.unwrap();
            loop {
                let mut header = [0; 21];
                client.read_exact(&mut header).await.unwrap();
                let mut command = vec![0; u32::from_le_bytes(*header.first_chunk().unwrap()) as usize - 21];
                client.read_exact(&mut command).await.unwrap();
                let command = Document::from_reader(&command[..]).unwrap();
                let payload = command.get_binary_generic("payload").ok();
                let payload = payload.map(|payload| Document::from_reader(&payload[..]).unwrap());
                let token = payload.as_ref().and_then(|payload| payload.get_str("jwt").ok()).map(ToOwned::to_owned);
                let scopes = ["shop".to_owned()];
                let info = doc! { "issuer": &issuer, "clientId": "ripgrip", "requestScopes": &scopes[..] };
                let reply = match (payload, &token) {
                    (None, _) => doc! { "ok": 1, "isWritablePrimary": true },
                    (_, None) => doc! { "ok": 1, "conversationId": 1, "payload": binary(info.to_vec().unwrap()) },
                    _ => doc! { "ok": 1, "conversationId": 1, "done": true, "payload": Bson::Null },
                };
                let reply = reply.to_vec().unwrap();
                header[..4].copy_from_slice(&(21 + reply.len() as u32).to_le_bytes());
                client.write_all(&[&header[..], &reply].concat()).await.unwrap();
                if let Some(token) = token {
                    return token;
                }
            }
        });
        (port, token)
    }

    #[tokio::test]
    async fn logs_in_in_the_browser() {
        let (address, asked) = oauth::tests::issuer().await;
        let (port, token) = server(address).await;
        let mut source = DataSource::new(Engine::MongoDb);
        (source.host, source.port, source.tls, source.user) =
            ("127.0.0.1".into(), port, TlsMode::Disable, "ada@example.com".into());
        source.mongo.login = MongoLogin::Oidc;
        let ways = Ways::new(&source, &Credentials::default(), None, &Tunnels::default());
        let mut server = Server::new(&source, None, ways, None).await.unwrap();
        server.browser = oauth::tests::browser;

        server.connect(Need::Reads).await.unwrap();
        assert_eq!(token.await.unwrap(), "g.h.i");
        let (page, _) = asked.await.unwrap();
        let field = |name| oauth::tests::field(&page, name);
        assert_eq!(
            [field("client_id"), field("redirect_uri"), field("login_hint")],
            ["ripgrip", "http://localhost:27097/redirect", "ada@example.com"]
        );
        assert_eq!(field("scope"), "openid offline_access shop");
    }
}
