//! Logs in to AWS: for DynamoDB, and to find the databases of an account.

use std::{error::Error, time::Duration};

use aws_config::{
    BehaviorVersion, Region, SdkConfig,
    meta::region::ProvideRegion as _,
    profile::{ProfileFileCredentialsProvider, ProfileFileRegionProvider},
    provider_config::ProviderConfig,
    timeout::TimeoutConfig,
};
use aws_credential_types::{
    Credentials,
    provider::{ProvideCredentials as _, SharedCredentialsProvider, error::CredentialsError},
};
use aws_sdk_dynamodb::error::{ProvideErrorMetadata, SdkError};
use aws_smithy_http_client::{
    Connector,
    tls::{Provider, rustls_provider::CryptoMode},
};

use crate::{DataSource, DbError, ErrorKind, ProxyLogin, Result, session::connection_error};

/// Makes the settings for the clients of all services, which have credentials and a region.
///
/// The data source is one for DynamoDB. `secret` is the secret access key, if it has the id of
/// one.
pub(crate) async fn log_in(source: &DataSource, secret: Option<&str>, proxy: Option<&ProxyLogin>) -> Result<SdkConfig> {
    let settings = settings(source, secret, proxy).await?;
    if let Some(provider) = settings.credentials_provider() {
        provider.provide_credentials().await.map_err(|error| no_credentials(&error, &source.aws_profile))?;
    }
    match settings.region() {
        Some(_) => Ok(settings),
        None => Err(connection_error("There is no region, neither here nor in the AWS profile")),
    }
}

async fn settings(source: &DataSource, secret: Option<&str>, proxy: Option<&ProxyLogin>) -> Result<SdkConfig> {
    let proxy = proxy.map(|proxy| proxy.for_http("AWS")).transpose()?;
    let http = aws_smithy_http_client::Builder::new().build_with_connector_fn(move |settings, components| {
        let mut connector = Connector::builder().tls_provider(Provider::Rustls(CryptoMode::Ring));
        connector.set_connector_settings(settings.cloned());
        connector.set_sleep_impl(components.and_then(|components| components.sleep_impl()));
        connector.set_proxy_config(proxy.clone());
        connector.build()
    });
    let mut settings = aws_config::defaults(BehaviorVersion::latest()).http_client(http.clone());
    if let Some(seconds) = source.times.connect {
        let time = Duration::from_secs(seconds.into());
        settings = settings.timeout_config(TimeoutConfig::builder().connect_timeout(time).build());
    }
    let mut region = Some(source.database.clone()).filter(|name| !name.is_empty()).map(Region::new);
    if !source.host.is_empty() {
        settings = settings.endpoint_url(&source.host);
    }
    if !source.user.is_empty() {
        let Some(secret) = secret.filter(|secret| !secret.is_empty()) else {
            return Err(DbError::new(ErrorKind::Auth, "The access key needs its secret"));
        };
        settings = settings.credentials_provider(Credentials::new(&source.user, secret, None, None, "ripgrip"));
    } else if !source.aws_profile.is_empty() {
        // The library prefers the keys and the region in the environment to those of a
        // profile, which could open another account than the one that was chosen.
        let profile = &source.aws_profile;
        if region.is_none() {
            region = ProfileFileRegionProvider::builder().profile_name(profile).build().region().await;
        }
        let config = ProviderConfig::without_region().with_http_client(http).with_region(region.clone());
        let provider = ProfileFileCredentialsProvider::builder().profile_name(profile).configure(&config).build();
        settings = settings.profile_name(profile).credentials_provider(provider);
    } else if !source.host.is_empty() {
        // DynamoDB on this computer takes any key, but it has to have one.
        settings = settings.credentials_provider(Credentials::new("local", "local", None, None, "ripgrip"));
    }
    if let Some(region) = region {
        settings = settings.region(region);
    }
    Ok(settings.load().await)
}

/// Who somebody is in AWS, for a server elsewhere.
pub(crate) async fn credentials(
    source: &DataSource,
    secret: Option<&str>,
    proxy: Option<&ProxyLogin>,
) -> Result<Option<SharedCredentialsProvider>> {
    // These are about the other server.
    let account = DataSource { host: String::new(), database: String::new(), ..source.clone() };
    Ok(settings(&account, secret, proxy).await?.credentials_provider())
}

/// Why the service did not do it.
pub(crate) fn refused<E: ProvideErrorMetadata + Error + 'static, R: std::fmt::Debug + 'static>(
    service: &str,
    error: &SdkError<E, R>,
) -> DbError {
    let Some(answer) = error.as_service_error() else {
        return connection_error(format!("Cannot reach {service}: {}", reason(error)));
    };
    let message = answer.message().unwrap_or_default();
    match answer.code() {
        // The others say what the message says too.
        Some("ValidationException") | None if !message.is_empty() => DbError::query(message),
        Some(code) => DbError::query(format!("{}: {message}", code.trim_end_matches("Exception"))),
        None => DbError::query(reason(error)),
    }
}

/// The same while logging in, where the key can be the problem.
pub(crate) fn failed<E: ProvideErrorMetadata + Error + 'static, R: std::fmt::Debug + 'static>(
    service: &str,
    error: &SdkError<E, R>,
    source: &DataSource,
) -> DbError {
    let code = error.as_service_error().and_then(|error| error.code()).unwrap_or_default().to_owned();
    let is_key = ["UnrecognizedClient", "InvalidSignature", "IncompleteSignature", "ExpiredToken"];
    let error = refused(service, error);
    if !is_key.iter().any(|start| code.starts_with(start)) {
        return error;
    }
    // A new secret only helps if it is one of ours.
    let kind = if source.user.is_empty() { ErrorKind::Connection } else { ErrorKind::Auth };
    DbError { kind, ..error }
}

/// Why there are no credentials to log in with.
pub(crate) fn no_credentials(error: &CredentialsError, profile: &str) -> DbError {
    let profile = Some(profile).filter(|name| !name.is_empty());
    if profile.is_none() && matches!(error, CredentialsError::CredentialsNotLoaded(_)) {
        return connection_error("This computer has no AWS credentials. Choose a profile, or give an access key");
    }
    let reason = reason(error);
    let hint = if reason.to_ascii_lowercase().contains("sso") {
        format!("\nLog in with: aws sso login --profile {}", profile.unwrap_or("default"))
    } else {
        String::new()
    };
    connection_error(format!("The AWS profile gives no credentials: {reason}{hint}"))
}

/// What everything else follows from. The outer errors only say that something failed.
pub(crate) fn reason(mut error: &dyn Error) -> String {
    while let Some(source) = error.source() {
        error = source;
    }
    error.to_string()
}
