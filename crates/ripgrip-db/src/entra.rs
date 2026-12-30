//! Tokens of Microsoft Entra ID, which SQL Server takes in place of a user and a password.
//!
//! Whoever has a token can use it until it ends. So they only stay in memory, no message has one in it, and they only
//! go to a server whose certificate was checked.

use std::{
    collections::HashMap,
    path::PathBuf,
    process::Stdio,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, SystemTime},
};

use serde::Deserialize;
use tokio::time::timeout;

use crate::{DataSource, MssqlLogin, Result, client_tools, session::connection_error};

/// What only lasts this long is not used any more, as the clock of the server can be ahead.
const MARGIN: Duration = Duration::from_secs(120);
/// How long a token of `az` lasts at least. Old versions do not say when it ends.
const SHORTEST: Duration = Duration::from_secs(300);
/// `az` is slow, above all when it runs for the first time.
const TIME_FOR_AZ: Duration = Duration::from_secs(60);

/// Those of all data sources, as each session has to show one.
pub(crate) static TOKENS: LazyLock<Tokens> = LazyLock::new(Tokens::default);

/// Asks for new tokens from now on. Somebody else can be logged in to the Azure CLI meanwhile.
pub fn forget_tokens() {
    TOKENS.slots.lock().unwrap().clear();
}

/// Who gets a token.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum Account {
    AzureCli,
}

impl Account {
    /// `None` if the data source has another kind of login.
    pub fn of(source: &DataSource) -> Option<Self> {
        match source.mssql.login {
            MssqlLogin::Password => None,
            MssqlLogin::AzureCli => Some(Self::AzureCli),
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

/// A server can name any address. It must not get a token for something else than a database.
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

struct Token {
    text: String,
    /// By the clock on the wall, as the other one stands still while a laptop sleeps.
    ends: SystemTime,
}

/// Is locked while somebody asks for the token, so that all others wait for the same one.
type Slot = tokio::sync::Mutex<Option<Token>>;

#[derive(Default)]
pub(crate) struct Tokens {
    slots: Mutex<HashMap<(Account, Authority), Arc<Slot>>>,
    /// Stands in for the Azure CLI in tests.
    pub az: Option<PathBuf>,
}

impl Tokens {
    pub async fn get(&self, account: &Account, authority: &Authority) -> Result<String> {
        let slot = self.slots.lock().unwrap().entry((account.clone(), authority.clone())).or_default().clone();
        let mut known = slot.lock().await;
        if let Some(token) = known.as_ref()
            && token.ends > SystemTime::now() + MARGIN
        {
            return Ok(token.text.clone());
        }
        let token = match account {
            Account::AzureCli => self.ask_azure_cli(authority).await?,
        };
        Ok(known.insert(token).text.clone())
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
        Ok(Token { text: answer.token, ends })
    }
}
