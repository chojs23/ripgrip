//! Logins with Microsoft Entra ID, against stand-ins for Azure, for its login address and for `az`. What the server
//! gets is compared with the documentation of the protocol (MS-TDS), as nothing here can say whether it is right.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use ring::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair as _},
};
use rustls::{
    ServerConfig,
    pki_types::{CertificateDer, PrivatePkcs8KeyDer},
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::TcpListener,
    sync::mpsc::{UnboundedReceiver, unbounded_channel},
};
use tokio_rustls::TlsAcceptor;

use super::{
    Connection,
    wire::{Duplex, Wrapped, utf16},
};
use crate::{DataSource, Engine, MssqlLogin, MssqlOptions, TlsFiles, TlsMode, entra::Tokens, oauth};

/// What a client says to the server after the encryption has begun.
struct Said {
    login: Vec<u8>,
    token: Vec<u8>,
}

/// A certificate for `localhost` that has signed itself.
fn certificate() -> (CertificateDer<'static>, PrivatePkcs8KeyDer<'static>) {
    fn der(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
        let content = parts.concat();
        let length = match content.len() {
            short @ 0..0x80 => vec![short as u8],
            middle @ 0x80..0x100 => vec![0x81, middle as u8],
            long => [&[0x82][..], &(long as u16).to_be_bytes()].concat(),
        };
        [&[tag][..], &length, &content].concat()
    }
    const SEQUENCE: u8 = 0x30;
    const OBJECT: u8 = 0x06;

    let random = SystemRandom::new();
    let key = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &random).unwrap();
    let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, key.as_ref(), &random).unwrap();
    let ecdsa_with_sha256 = der(SEQUENCE, &[&der(OBJECT, &[&[0x2A, 0x86, 0x48, 0xCE, 0x3D, 4, 3, 2]])]);
    let common_name = der(SEQUENCE, &[&der(OBJECT, &[&[0x55, 4, 3]]), &der(0x0C, &[b"localhost"])]);
    let name = der(SEQUENCE, &[&der(0x31, &[&common_name])]);
    let valid = der(SEQUENCE, &[&der(0x17, &[b"250101000000Z"]), &der(0x17, &[b"491231235959Z"])]);
    let p256 = [
        der(OBJECT, &[&[0x2A, 0x86, 0x48, 0xCE, 0x3D, 2, 1]]),
        der(OBJECT, &[&[0x2A, 0x86, 0x48, 0xCE, 0x3D, 3, 1, 7]]),
    ];
    let public = der(SEQUENCE, &[&der(SEQUENCE, &[&p256.concat()]), &der(3, &[&[0], pair.public_key().as_ref()])]);
    let hosts = der(SEQUENCE, &[&der(0x82, &[b"localhost"])]);
    let hosts = der(SEQUENCE, &[&der(OBJECT, &[&[0x55, 0x1D, 0x11]]), &der(4, &[&hosts])]);
    let content = der(
        SEQUENCE,
        &[
            &der(0xA0, &[&[2, 1, 2]]),
            &[2, 1, 1],
            &ecdsa_with_sha256,
            &name,
            &valid,
            &name,
            &public,
            &der(0xA3, &[&der(SEQUENCE, &[&hosts])]),
        ],
    );
    let signature = pair.sign(&random, &content).unwrap();
    let whole = der(SEQUENCE, &[&content, &ecdsa_with_sha256, &der(3, &[&[0], signature.as_ref()])]);
    (whole.into(), key.as_ref().to_vec().into())
}

fn units(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

async fn message(stream: &mut impl Duplex) -> (u8, Vec<u8>) {
    let mut whole = Vec::new();
    loop {
        let mut header = [0; 8];
        stream.read_exact(&mut header).await.unwrap();
        let mut content = vec![0; usize::from(u16::from_be_bytes([header[2], header[3]])) - 8];
        stream.read_exact(&mut content).await.unwrap();
        whole.extend(content);
        if header[1] & 1 != 0 {
            return (header[0], whole);
        }
    }
}

async fn answer(stream: &mut impl Duplex, content: &[u8]) {
    let length = (content.len() as u16 + 8).to_be_bytes();
    stream.write_all(&[&[4, 1, length[0], length[1], 0, 0, 1, 0], content].concat()).await.unwrap();
    stream.flush().await.unwrap();
}

/// Asks each client for a token, and lets it in with any. Returns the data source for it.
async fn azure(folder: &Path) -> (DataSource, UnboundedReceiver<Said>) {
    let (certificate, key) = certificate();
    let ca = folder.join("ca.pem");
    let text = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &certificate);
    std::fs::write(&ca, format!("-----BEGIN CERTIFICATE-----\n{text}\n-----END CERTIFICATE-----\n")).unwrap();
    #[expect(deprecated, reason = "the client has the same one")]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap();
    let config = config.with_no_client_auth().with_single_cert(vec![certificate], key.into()).unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(config));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (heard, said) = unbounded_channel();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            // The version, encryption, and that tokens are the only way in.
            let options = [&[0, 0, 16, 0, 6][..], &[1, 0, 22, 0, 1], &[6, 0, 23, 0, 1, 0xFF]].concat();
            let (kind, wishes) = message(&mut stream).await;
            assert_eq!(kind, 0x12);
            assert!(wishes.as_chunks::<5>().0.iter().any(|option| option[0] == 6), "FEDAUTHREQUIRED is missing");
            answer(&mut stream, &[&options[..], &[16, 0, 0, 0, 0, 0], &[1], &[1]].concat()).await;
            let mut stream = acceptor.accept(Wrapped::new(stream)).await.unwrap();
            stream.get_mut().0.wraps = false;

            let (kind, login) = message(&mut stream).await;
            assert_eq!(kind, 0x10);
            let [address, resource] =
                ["https://login.microsoftonline.com/example.com", "https://database.windows.net/"].map(units);
            let places = [22, 22 + address.len() as u32];
            let entry = |id: u8, text: &[u8], place: u32| {
                [&[id][..], &(text.len() as u32).to_le_bytes(), &place.to_le_bytes()].concat()
            };
            let entries = [entry(1, &address, places[0]), entry(2, &resource, places[1])].concat();
            let info = [&2_u32.to_le_bytes()[..], &entries, &address, &resource].concat();
            answer(&mut stream, &[&[0xEE][..], &(info.len() as u32).to_le_bytes(), &info].concat()).await;

            let (kind, token) = message(&mut stream).await;
            assert_eq!(kind, 0x08);
            let database = units("shop");
            let database = [&[1, 4][..], &database, &[0]].concat();
            let changed = [&[0xE3][..], &(database.len() as u16).to_le_bytes(), &database].concat();
            answer(&mut stream, &[&changed[..], &[0xFD], &[0; 12]].concat()).await;
            heard.send(Said { login, token }).ok();
        }
    });
    let source = DataSource {
        host: "localhost".into(),
        port,
        tls: TlsMode::VerifyFull,
        tls_files: TlsFiles { ca: ca.to_string_lossy().into_owned(), ..TlsFiles::default() },
        ..DataSource::new(Engine::SqlServer)
    };
    (source, said)
}

impl Said {
    /// What the login says about tokens, from the place where the documentation has it.
    fn features(&self) -> &[u8] {
        let login = &self.login;
        let number = |at: usize| usize::from(u16::from_le_bytes([login[at], login[at + 1]]));
        assert_eq!(u32::from_le_bytes(*login.first_chunk().unwrap()) as usize, login.len());
        assert_eq!((login[25] & 0x80, login[27] & 0x10), (0, 0x10), "fIntSecurity and fExtension");
        assert_eq!((number(42), number(46)), (0, 0), "the user and the password");
        assert_eq!(number(58), 4, "cbExtension");
        let place = u32::from_le_bytes(*login[number(56)..].first_chunk().unwrap());
        &login[place as usize..]
    }

    fn token(&self) -> String {
        let (lengths, text) = self.token.split_at(8);
        let length = text.len() as u32;
        assert_eq!(lengths, [(length + 4).to_le_bytes(), length.to_le_bytes()].concat());
        utf16(text)
    }
}

/// A program that writes down how it was called.
fn azure_cli(folder: &Path, answer: &str, problem: &str, code: u8) -> PathBuf {
    std::fs::write(folder.join("answer"), answer).unwrap();
    std::fs::write(folder.join("problem"), problem).unwrap();
    let path = folder.join(if cfg!(windows) { "az.cmd" } else { "az" });
    let script = if cfg!(windows) {
        format!(
            "@echo %*>>\"%~dp0calls\"\r\n@type \"%~dp0answer\"\r\n@type \"%~dp0problem\" 1>&2\r\n@exit /b {code}\r\n"
        )
    } else {
        format!("#!/bin/sh\ncd \"$(dirname \"$0\")\"\necho \"$@\" >> calls\ncat answer\ncat problem >&2\nexit {code}\n")
    };
    std::fs::write(&path, script).unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    path
}

#[tokio::test]
async fn logs_in_with_the_token_of_the_azure_cli() {
    let folder = tempfile::tempdir().unwrap();
    let (mut source, mut said) = azure(folder.path()).await;
    source.mssql.login = MssqlLogin::AzureCli;
    let mut tokens = Tokens::default();
    // It lasts until the year 2100.
    let answer = r#"{"accessToken": "a.b.c", "expiresOn": "2100-01-01 09:00:00.000000", "expires_on": 4102444800}"#;
    tokens.az = Some(azure_cli(folder.path(), answer, "", 0));

    // The second session has the same token.
    for _ in 0..2 {
        let mut connection = Connection::open_with(&tokens, &source, None, None, None).await.unwrap();
        assert_eq!(connection.make_home(), "shop");
        let said = said.recv().await.unwrap();
        // The feature, its length, the library with the answer to FEDAUTHREQUIRED, the workflow, and the end.
        assert_eq!(said.features(), [2, 2, 0, 0, 0, 2 << 1 | 1, 3, 0xFF]);
        assert_eq!(said.token(), "a.b.c");
    }
    let calls = std::fs::read_to_string(folder.path().join("calls")).unwrap().replace('"', "");
    assert_eq!(
        calls.trim_end(),
        "account get-access-token --output json --only-show-errors --resource https://database.windows.net/ \
         --tenant example.com"
    );
}

#[tokio::test]
async fn says_how_to_log_in_to_the_azure_cli() {
    let folder = tempfile::tempdir().unwrap();
    let (mut source, _said) = azure(folder.path()).await;
    source.mssql.login = MssqlLogin::AzureCli;
    let mut tokens = Tokens::default();
    let problem = "ERROR: Please run 'az login' to setup account.\n";
    tokens.az = Some(azure_cli(folder.path(), "", problem, 1));

    let error = Connection::open_with(&tokens, &source, None, None, None).await.err().unwrap();
    assert_eq!(
        error.message,
        "The Azure CLI gives no token: Please run 'az login' to setup account.\n\
         Log in with: az login --tenant example.com"
    );
}

/// Gives out one token, and returns what it was asked.
async fn login_address(answer: &'static str) -> (String, tokio::task::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let asked = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = String::new();
        while !request.contains("grant_type=client_credentials") {
            let mut part = [0; 4096];
            let count = stream.read(&mut part).await.unwrap();
            request.push_str(std::str::from_utf8(&part[..count]).unwrap());
        }
        let length = answer.len();
        let head = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {length}\r\n\r\n");
        stream.write_all(format!("{head}{answer}").as_bytes()).await.unwrap();
        request
    });
    (address, asked)
}

#[tokio::test]
async fn logs_in_as_a_service_principal() {
    let folder = tempfile::tempdir().unwrap();
    let (mut source, mut said) = azure(folder.path()).await;
    source.user = "11111111-2222-3333-4444-555555555555".into();
    source.mssql = MssqlOptions { login: MssqlLogin::ServicePrincipal, tenant: "other.example.com".into() };
    let answer = r#"{"token_type": "Bearer", "expires_in": 3599, "ext_expires_in": 3599, "access_token": "d.e.f"}"#;
    let (address, asked) = login_address(answer).await;
    let mut tokens = Tokens::default();
    tokens.login_address = Some(address);

    Connection::open_with(&tokens, &source, Some("s&cret~+"), None, None).await.unwrap();
    let said = said.recv().await.unwrap();
    assert_eq!(said.features(), [2, 2, 0, 0, 0, 2 << 1 | 1, 1, 0xFF]);
    assert_eq!(said.token(), "d.e.f");
    let asked = asked.await.unwrap();
    assert!(asked.starts_with("POST /other.example.com/oauth2/v2.0/token HTTP/1.1\r\n"), "{asked}");
    let form = "client_id=11111111-2222-3333-4444-555555555555&\
                scope=https%3A%2F%2Fdatabase.windows.net%2F.default&\
                client_secret=s%26cret~%2B&grant_type=client_credentials";
    assert!(asked.contains("\r\ncontent-type: application/x-www-form-urlencoded\r\n"), "{asked}");
    assert!(asked.ends_with(&format!("\r\n\r\n{form}")), "{asked}");
}

#[tokio::test]
async fn logs_in_in_the_browser() {
    let folder = tempfile::tempdir().unwrap();
    let (mut source, mut said) = azure(folder.path()).await;
    source.user = "11111111-2222-3333-4444-555555555555".into();
    source.mssql.login = MssqlLogin::Browser;
    let (address, asked) = oauth::tests::issuer().await;
    let mut tokens = Tokens::default();
    tokens.login_address = Some(address);
    tokens.browser = Some(oauth::tests::browser);

    // The second session does not need the browser.
    for _ in 0..2 {
        Connection::open_with(&tokens, &source, None, None, None).await.unwrap();
        let said = said.recv().await.unwrap();
        assert_eq!(said.features(), [2, 2, 0, 0, 0, 2 << 1 | 1, 3, 0xFF]);
        assert_eq!(said.token(), "g.h.i");
    }
    let (page, _) = asked.await.unwrap();
    assert!(page.starts_with("/example.com/oauth2/v2.0/authorize?response_type=code&"), "{page}");
    assert_eq!(oauth::tests::field(&page, "client_id"), source.user);
    assert_eq!(oauth::tests::field(&page, "scope"), "https://database.windows.net/.default offline_access");
}
