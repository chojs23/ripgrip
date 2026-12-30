//! What only matters for the way to SQL Server: who logs in how.

use serde::{Deserialize, Serialize};

use crate::mongo_options::is_default;

/// The settings of a data source for SQL Server that most people never need.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MssqlOptions {
    #[serde(skip_serializing_if = "is_default")]
    pub login: MssqlLogin,
    /// The directory of Microsoft Entra ID that an app belongs to. Empty for the one that the server
    /// names.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub tenant: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MssqlLogin {
    #[default]
    Password,
    /// Whoever is logged in to `az` on this computer, with Microsoft Entra ID.
    AzureCli,
    /// An app of Microsoft Entra ID. Its ID is the user, and its secret the password.
    ServicePrincipal,
    /// Whoever logs in to Microsoft Entra ID in the browser. The user is the ID of the app that asks for it.
    Browser,
    /// Whoever uses this computer: with the account of Windows, and elsewhere with a ticket of Kerberos.
    Windows,
}

impl MssqlLogin {
    pub const ALL: [MssqlLogin; 5] = [
        MssqlLogin::Password,
        MssqlLogin::AzureCli,
        MssqlLogin::Browser,
        MssqlLogin::ServicePrincipal,
        MssqlLogin::Windows,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MssqlLogin::Password => "Password",
            MssqlLogin::AzureCli => "Azure CLI",
            MssqlLogin::ServicePrincipal => "Service principal",
            MssqlLogin::Browser => "Browser (Entra ID)",
            MssqlLogin::Windows if cfg!(windows) => "Windows account",
            MssqlLogin::Windows => "Kerberos",
        }
    }

    /// Whether the data source says who logs in. Otherwise this computer knows it.
    pub fn has_user(self) -> bool {
        matches!(self, MssqlLogin::Password | MssqlLogin::ServicePrincipal | MssqlLogin::Browser)
    }

    pub fn has_password(self) -> bool {
        matches!(self, MssqlLogin::Password | MssqlLogin::ServicePrincipal)
    }

    /// Whether an app of Microsoft Entra ID asks for the token.
    pub fn has_app(self) -> bool {
        matches!(self, MssqlLogin::ServicePrincipal | MssqlLogin::Browser)
    }

    /// Whether the server gets a token of Microsoft Entra ID. Whoever reads one on the way can use it.
    pub fn has_token(self) -> bool {
        matches!(self, MssqlLogin::AzureCli | MssqlLogin::ServicePrincipal | MssqlLogin::Browser)
    }

    /// The option for it in a URL of JDBC.
    pub(crate) fn url_option(self) -> Option<(&'static str, &'static str)> {
        match self {
            MssqlLogin::Password => None,
            // There, this is the first login of several places, and `az` is one of them.
            MssqlLogin::AzureCli => Some(("authentication", "ActiveDirectoryDefault")),
            MssqlLogin::ServicePrincipal => Some(("authentication", "ActiveDirectoryServicePrincipal")),
            MssqlLogin::Browser => Some(("authentication", "ActiveDirectoryInteractive")),
            MssqlLogin::Windows => Some(("integratedSecurity", "true")),
        }
    }
}
