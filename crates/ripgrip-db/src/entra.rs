//! Tokens of Microsoft Entra ID, which SQL Server takes in place of a user and a password.
//!
//! Whoever has a token can use it until it ends. So they only stay in memory, no message has one in it, and they only
//! go to a server whose certificate was checked.

use std::{
    collections::HashMap,
    path::PathBuf,
    process::Stdio,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant, SystemTime},
};

use serde::Deserialize;
use tokio::time::timeout;

use crate::{
    DataSource, DbError, ErrorKind, MssqlLogin, ProxyLogin, Result, client_tools,
    oauth::{self, Browser, Client, Issuer, Slot, Token, encode},
    session::connection_error,
};

/// How long a token of `az` lasts at least. Old versions do not say when it ends.
const SHORTEST: Duration = Duration::from_secs(300);
/// `az` is slow, above all when it runs for the first time.
const TIME_FOR_AZ: Duration = Duration::from_secs(60);

/// Those of all data sources, as each session has to show one.
pub(crate) static TOKENS: LazyLock<Tokens> = LazyLock::new(Tokens::default);

/// Who gets a token.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum Account {
    AzureCli,
    ServicePrincipal {
        tenant: String,
        id: String,
        secret: String,
    },
    /// Whoever logs in in the browser. Microsoft wants to know the app that asks.
    Browser {
        tenant: String,
        id: String,
    },
}

impl Account {
    /// `None` if the data source has another kind of login.
    pub fn of(source: &DataSource, password: Option<&str>) -> Result<Option<Self>> {
        let options = &source.mssql;
        match options.login {
            MssqlLogin::Password | MssqlLogin::Windows => Ok(None),
            MssqlLogin::AzureCli => Ok(Some(Self::AzureCli)),
            MssqlLogin::Browser if source.user.is_empty() => {
                Err(connection_error("The login in the browser needs the client ID of an app in Microsoft Entra"))
            }
            MssqlLogin::Browser => Ok(Some(Self::Browser { tenant: options.tenant.clone(), id: source.user.clone() })),
            MssqlLogin::ServicePrincipal if source.user.is_empty() => {
                Err(connection_error("The service principal needs its client ID"))
            }
            MssqlLogin::ServicePrincipal => match password.filter(|secret| !secret.is_empty()) {
                Some(secret) => Ok(Some(Self::ServicePrincipal {
                    tenant: options.tenant.clone(),
                    id: source.user.clone(),
                    secret: secret.to_owned(),
                })),
                None => Err(DbError::new(ErrorKind::Auth, "The service principal needs its client secret")),
            },
        }
    }
}

/// One of the clouds of Microsoft, which know nothing of each other.
#[derive(PartialEq, Eq, Hash)]
struct Cloud {
    /// Where to log in. The first one is the name of today.
    hosts: &'static [&'static str],
    /// All SQL databases there.
    resource: &'static str,
}

/// A server can name any address. The secret of a service principal must not go to one that is not on this list, and a
/// token for something else than a database not to the server.
static CLOUDS: [Cloud; 3] = [
    Cloud {
        hosts: &["login.microsoftonline.com", "login.windows.net", "login.microsoft.com", "sts.windows.net"],
        resource: "https://database.windows.net",
    },
    Cloud {
        hosts: &["login.microsoftonline.us", "login.usgovcloudapi.net"],
        resource: "https://database.usgovcloudapi.net",
    },
    Cloud {
        hosts: &["login.partner.microsoftonline.cn", "login.chinacloudapi.cn"],
        resource: "https://database.chinacloudapi.cn",
    },
];

/// Who gives out the tokens for a server.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Authority {
    cloud: &'static Cloud,
    /// The directory that the server belongs to: its ID, or a name such as `example.com`.
    tenant: String,
}

impl Authority {
    /// Reads what a server says, such as `https://login.microsoftonline.com/example.com/oauth2/authorize`.
    pub fn at(address: &str) -> Result<Self> {
        let read = || {
            let mut parts = address.strip_prefix("https://")?.split('/');
            let host = parts.next()?;
            let cloud = CLOUDS.iter().find(|cloud| cloud.hosts.iter().any(|name| host.eq_ignore_ascii_case(name)))?;
            // It becomes a part of a command and of a URL.
            let is_name = |name: &&str| {
                name.starts_with(|c: char| c.is_ascii_alphanumeric())
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || "-.".contains(c))
            };
            Some(Self { cloud, tenant: parts.next().filter(is_name)?.to_owned() })
        };
        read().ok_or_else(|| {
            connection_error(format!(
                "The server wants a login at an address that does not belong to Microsoft: {address}"
            ))
        })
    }

    /// Some services do not say whose they are.
    fn own_tenant(&self) -> Option<&str> {
        Some(self.tenant.as_str()).filter(|tenant| !["common", "organizations"].contains(tenant))
    }
}

#[derive(Default)]
pub(crate) struct Tokens {
    slots: Mutex<HashMap<(Account, Authority), Arc<Slot>>>,
    /// Stands in for the address of Microsoft in tests.
    pub login_address: Option<String>,
    /// The same for the Azure CLI.
    pub az: Option<PathBuf>,
    /// And for the browser.
    pub browser: Option<Browser>,
}

impl Tokens {
    pub fn forget_all(&self) {
        self.slots.lock().unwrap().clear();
    }

    pub async fn get(&self, account: &Account, authority: &Authority, proxy: Option<&ProxyLogin>) -> Result<String> {
        let slot = self.slots.lock().unwrap().entry((account.clone(), authority.clone())).or_default().clone();
        let asked = Instant::now();
        let mut kept = slot.lock().await;
        if let Some(known) = kept.known(asked) {
            return known;
        }
        let tenant = |own: &String| if own.is_empty() { authority.tenant.clone() } else { own.clone() };
        let token = match account {
            Account::AzureCli => self.ask_azure_cli(authority).await,
            Account::ServicePrincipal { tenant: own, id, secret } => {
                self.ask_microsoft(authority.cloud, &tenant(own), id, secret, proxy).await
            }
            Account::Browser { tenant: own, id } => {
                self.ask_in_browser(authority.cloud, &tenant(own), id, kept.refresh(), proxy).await
            }
        };
        kept.keep(token)
    }

    /// The server has refused it.
    pub fn forget(&self, account: &Account, authority: &Authority) {
        self.slots.lock().unwrap().remove(&(account.clone(), authority.clone()));
    }

    async fn ask_azure_cli(&self, authority: &Authority) -> Result<Token> {
        #[derive(Deserialize)]
        struct Answer {
            #[serde(rename = "accessToken")]
            token: String,
            #[serde(rename = "expires_on")]
            ends: Option<u64>,
        }

        // It is a script on Windows.
        let name = if cfg!(windows) { "az.cmd" } else { "az" };
        let Some(program) = self.az.clone().or_else(|| client_tools::program(name)) else {
            return Err(connection_error("The Azure CLI (az) is not installed on this computer"));
        };
        let mut command = client_tools::command(&program);
        command.args(["account", "get-access-token", "--output", "json", "--only-show-errors"]);
        command.args(["--resource", &format!("{}/", authority.cloud.resource)]);
        let tenant = authority.own_tenant().map(|tenant| format!(" --tenant {tenant}")).unwrap_or_default();
        command.args(tenant.split_whitespace());
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let output = timeout(TIME_FOR_AZ, command.output()).await;
        let output = output
            .map_err(|_| connection_error(format!("The Azure CLI has not answered for {} s", TIME_FOR_AZ.as_secs())))?
            .map_err(|error| connection_error(format!("{} did not start: {error}", program.display())))?;
        if !output.status.success() {
            let said = String::from_utf8_lossy(&output.stderr);
            let reason = said.split_whitespace().collect::<Vec<_>>().join(" ");
            let reason = reason.trim_start_matches("ERROR: ");
            let hint = if reason.contains("az login") || reason.contains("AADSTS") {
                format!("\nLog in with: az login{tenant}")
            } else {
                String::new()
            };
            return Err(connection_error(format!("The Azure CLI gives no token: {reason}{hint}")));
        }
        let answer: Answer = serde_json::from_slice(&output.stdout)
            .map_err(|_| connection_error("The answer of the Azure CLI has no token in it"))?;
        let ends = match answer.ends {
            Some(ends) => SystemTime::UNIX_EPOCH + Duration::from_secs(ends),
            None => SystemTime::now() + SHORTEST,
        };
        Ok(Token { text: answer.token, ends, refresh: None })
    }

    fn login_address(&self, cloud: &Cloud, tenant: &str) -> String {
        let address = self.login_address.clone().unwrap_or_else(|| format!("https://{}", cloud.hosts[0]));
        format!("{address}/{}/oauth2/v2.0", encode(tenant))
    }

    /// The flow of OAuth for programs without a user, "client credentials".
    async fn ask_microsoft(
        &self,
        cloud: &Cloud,
        tenant: &str,
        id: &str,
        secret: &str,
        proxy: Option<&ProxyLogin>,
    ) -> Result<Token> {
        let scope = format!("{}/.default", cloud.resource);
        let fields =
            [("client_id", id), ("scope", &scope), ("client_secret", secret), ("grant_type", "client_credentials")];
        let answer = oauth::send_form(&format!("{}/token", self.login_address(cloud, tenant)), &fields, proxy).await?;
        Token::read(answer).map_err(|refusal| {
            let Some(refusal) = refusal else {
                return connection_error("Cannot reach Microsoft Entra ID: the answer is not from there");
            };
            // Another secret does not help against anything else.
            let kind = if refusal.error == "invalid_client" { ErrorKind::Auth } else { ErrorKind::Connection };
            DbError::new(kind, format!("Microsoft Entra ID refuses the service principal: {}", refusal.reason()))
        })
    }

    async fn ask_in_browser(
        &self,
        cloud: &Cloud,
        tenant: &str,
        id: &str,
        refresh: Option<&str>,
        proxy: Option<&ProxyLogin>,
    ) -> Result<Token> {
        let address = self.login_address(cloud, tenant);
        let issuer = Issuer::new(format!("{address}/authorize"), format!("{address}/token"));
        let scopes = format!("{}/.default offline_access", cloud.resource);
        // Microsoft takes any port for an app that is registered with `http://localhost`.
        let client = Client { id, scopes: &scopes, user: "", port: None, path: "/", can_choose: true };
        client.token(&issuer, refresh, self.browser.unwrap_or(oauth::browser), proxy).await
    }
}
