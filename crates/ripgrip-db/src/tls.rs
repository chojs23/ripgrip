//! Sets up encrypted connections, for all database drivers in the same way.

use std::sync::Arc;

use mysql_async::{ClientIdentity, SslOpts};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme, SupportedProtocolVersion,
    client::{
        WebPkiServerVerifier,
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    },
    crypto::{CryptoProvider, ring},
    pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime, pem, pem::PemObject},
};

use crate::{DataSource, DbError, ErrorKind, Result, TlsMode, source::expand};

/// What the settings of a data source say about encryption, with its files read.
pub struct Tls {
    mode: TlsMode,
    /// Whom to trust. Empty if the mode does not check that.
    roots: Vec<CertificateDer<'static>>,
    /// The PEM text of the user's certificate and its key.
    identity: Option<(Vec<u8>, Vec<u8>)>,
}

impl Tls {
    pub async fn load(source: &DataSource) -> Result<Self> {
        let source = source.clone();
        // Asking the system for its certificates can take a moment.
        tokio::task::spawn_blocking(move || Self::read(&source))
            .await
            .map_err(|error| DbError::new(ErrorKind::Io, error.to_string()))?
    }

    fn read(source: &DataSource) -> Result<Self> {
        let (mode, files) = (source.tls, &source.tls_files);
        let roots = match (mode.verifies(), files.ca.trim()) {
            (false, _) => Vec::new(),
            (true, "") => rustls_native_certs::load_native_certs().certs,
            (true, path) => certificates(&read(path)?).ok_or_else(|| problem(path, "holds no certificate"))?,
        };
        // Old certificates that `rustls` cannot use must not get in the way of the others.
        let is_usable = |root: &CertificateDer<'static>| RootCertStore::empty().add(root.clone()).is_ok();
        let roots: Vec<_> = roots.into_iter().filter(is_usable).collect();
        if mode.verifies() && roots.is_empty() {
            return Err(DbError::new(ErrorKind::Io, "TLS: there is no certificate to check the server with"));
        }

        let identity = match (files.certificate.trim(), files.key.trim()) {
            _ if !mode.insists() => None,
            ("", "") => None,
            ("", _) | (_, "") => {
                let message = "TLS: the client certificate and the client key only work together";
                return Err(DbError::new(ErrorKind::Io, message));
            }
            (certificate, key) => {
                let identity = (read(certificate)?, read(key)?);
                certificates(&identity.0).ok_or_else(|| problem(certificate, "holds no certificate"))?;
                private_key(&identity.1, key)?;
                Some(identity)
            }
        };
        Ok(Self { mode, roots, identity })
    }

    pub fn config(&self) -> Result<ClientConfig> {
        self.config_with(rustls::DEFAULT_VERSIONS)
    }

    /// For SQL Server. Its messages wrap the first ones of TLS, which is only defined up to this
    /// version.
    pub fn config_of_1_2(&self) -> Result<ClientConfig> {
        self.config_with(&[&rustls::version::TLS12])
    }

    fn config_with(&self, versions: &[&'static SupportedProtocolVersion]) -> Result<ClientConfig> {
        let failed = |error: rustls::Error| DbError::new(ErrorKind::Io, format!("TLS: {error}"));
        let provider = Arc::new(provider());
        let config = ClientConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(versions)
            .map_err(failed)?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Verifier::new(self, provider)?));
        match &self.identity {
            None => Ok(config.with_no_client_auth()),
            Some((certificate, key)) => {
                let chain = certificates(certificate).unwrap_or_default();
                config.with_client_auth_cert(chain, private_key(key, "the client key")?).map_err(failed)
            }
        }
    }

    /// `host` is the server, also if a tunnel leads to it.
    pub fn for_mysql(&self, host: &str) -> SslOpts {
        // The driver takes the default, and there is none if nobody chooses between two. An error means that somebody
        // already has.
        let _ = provider().install_default();
        // `mysql_async` 0.37.1 cannot skip the name on its own: it searches for this word in the
        // error of `rustls`, which now says it in other words. But the error still quotes the
        // name. The next version works without this (its issue #404).
        let name = if self.mode == TlsMode::VerifyCa { "NotValidForName" } else { host };
        let identity = self.identity.clone().map(|(chain, key)| ClientIdentity::new(chain.into(), key.into()));
        SslOpts::default()
            .with_client_identity(identity)
            .with_root_certs(self.roots.iter().map(|root| root.to_vec().into()).collect())
            // The driver has a list of its own, which misses the certificates of a company.
            .with_disable_built_in_roots(self.mode.verifies())
            .with_danger_accept_invalid_certs(!self.mode.verifies())
            .with_danger_skip_domain_validation(self.mode != TlsMode::VerifyFull)
            .with_danger_tls_hostname_override(Some(name.to_owned()))
    }
}

/// The driver for Oracle brings another one. That one starts with a message that is too long for some old servers.
#[expect(deprecated, reason = "it only lacks post-quantum algorithms")]
fn provider() -> CryptoProvider {
    ring::default_provider()
}

/// Puts the most common problem into words that say what to do.
pub fn explain(error: DbError, source: &DataSource) -> DbError {
    if !error.message.contains("invalid peer certificate: UnknownIssuer") {
        return error;
    }
    let message = match source.tls_files.ca.trim() {
        "" => "TLS: this system does not trust the certificate of the server. Choose the CA certificate of the server.",
        _ => "TLS: the certificate of the server does not belong to the chosen CA certificate.",
    };
    DbError { message: message.into(), ..error }
}

fn read(path: &str) -> Result<Vec<u8>> {
    std::fs::read(expand(path)).map_err(|error| problem(path, &format!("cannot be read: {error}")))
}

fn problem(path: &str, what: &str) -> DbError {
    DbError::new(ErrorKind::Io, format!("TLS: {path} {what}"))
}

/// Returns `None` if the text has none.
fn certificates(pem: &[u8]) -> Option<Vec<CertificateDer<'static>>> {
    let found: Vec<_> = CertificateDer::pem_slice_iter(pem).filter_map(|certificate| certificate.ok()).collect();
    (!found.is_empty()).then_some(found)
}

fn private_key(pem: &[u8], path: &str) -> Result<PrivateKeyDer<'static>> {
    PrivateKeyDer::from_pem_slice(pem).map_err(|error| match error {
        _ if String::from_utf8_lossy(pem).contains("ENCRYPTED") => problem(
            path,
            "is locked with a password, which is not supported. This writes a key without one: \
             openssl pkey -in <file> -out <new file>",
        ),
        pem::Error::NoItemsFound => problem(path, "holds no private key"),
        error => problem(path, &error.to_string()),
    })
}

/// Checks the certificate of the server as far as the mode asks for it.
#[derive(Debug)]
struct Verifier {
    /// `None` accepts everything.
    inner: Option<Arc<WebPkiServerVerifier>>,
    checks_name: bool,
    provider: Arc<CryptoProvider>,
}

impl Verifier {
    fn new(tls: &Tls, provider: Arc<CryptoProvider>) -> Result<Self> {
        let inner = tls.mode.verifies().then(|| {
            let mut roots = RootCertStore::empty();
            roots.add_parsable_certificates(tls.roots.iter().cloned());
            WebPkiServerVerifier::builder_with_provider(roots.into(), provider.clone()).build()
        });
        let inner = inner.transpose().map_err(|error| DbError::new(ErrorKind::Io, format!("TLS: {error}")))?;
        Ok(Self { inner, checks_name: tls.mode == TlsMode::VerifyFull, provider })
    }
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let Some(inner) = &self.inner else { return Ok(ServerCertVerified::assertion()) };
        match inner.verify_server_cert(certificate, intermediates, name, ocsp_response, now) {
            // The name is only looked at after the rest was fine.
            Err(rustls::Error::InvalidCertificate(
                CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
            )) if !self.checks_name => Ok(ServerCertVerified::assertion()),
            result => result,
        }
    }

    // A signature proves that the server owns its certificate. That is worth nothing if the
    // certificate can be anything, and checking it would refuse very old certificates.
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        match &self.inner {
            Some(inner) => inner.verify_tls12_signature(message, certificate, signature),
            None => Ok(HandshakeSignatureValid::assertion()),
        }
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        match &self.inner {
            Some(inner) => inner.verify_tls13_signature(message, certificate, signature),
            None => Ok(HandshakeSignatureValid::assertion()),
        }
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}
