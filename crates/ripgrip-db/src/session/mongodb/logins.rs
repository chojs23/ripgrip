//! The logins where somebody else than the server knows who the user is.

use std::time::SystemTime;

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
    session::{connection_error, kerberos::Kerberos},
};

/// Knows all users that the server has no password of.
const EXTERNAL: &str = "$external";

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
