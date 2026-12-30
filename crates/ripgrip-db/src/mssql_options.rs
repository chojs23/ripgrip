//! What only matters for the way to SQL Server: who logs in how.

use serde::{Deserialize, Serialize};

use crate::mongo_options::is_default;

/// The settings of a data source for SQL Server that most people never need.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MssqlOptions {
    #[serde(skip_serializing_if = "is_default")]
    pub login: MssqlLogin,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MssqlLogin {
    #[default]
    Password,
    /// Whoever is logged in to `az` on this computer, with Microsoft Entra ID.
    AzureCli,
}

impl MssqlLogin {
    pub const ALL: [MssqlLogin; 2] = [MssqlLogin::Password, MssqlLogin::AzureCli];

    pub fn label(self) -> &'static str {
        match self {
            MssqlLogin::Password => "Password",
            MssqlLogin::AzureCli => "Azure CLI",
        }
    }

    /// Whether the data source says who logs in. Otherwise this computer knows it.
    pub fn has_user(self) -> bool {
        self == MssqlLogin::Password
    }

    /// Whether the server gets a token of Microsoft Entra ID. Whoever reads one on the way can use it.
    pub fn has_token(self) -> bool {
        self == MssqlLogin::AzureCli
    }

    /// The option for it in a URL of JDBC.
    pub(crate) fn url_option(self) -> Option<(&'static str, &'static str)> {
        match self {
            MssqlLogin::Password => None,
            // There, this is the first login of several places, and `az` is one of them.
            MssqlLogin::AzureCli => Some(("authentication", "ActiveDirectoryDefault")),
        }
    }
}
