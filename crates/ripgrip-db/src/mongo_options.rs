//! What only matters for the way to MongoDB: who logs in how, and which of several servers is asked.

use serde::{Deserialize, Serialize};

/// The settings of a data source for MongoDB that most people never need.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MongoOptions {
    #[serde(skip_serializing_if = "is_default")]
    pub login: MongoLogin,
    /// The database that knows the user. Empty to look in `admin` first, and then in the one of the data source.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub login_database: String,
    /// The name that the servers have to belong to. Empty for any.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub replica_set: String,
    #[serde(skip_serializing_if = "is_default")]
    pub reads_from: ReadsFrom,
    /// Stays with the server of the data source, whatever that says about others.
    #[serde(skip_serializing_if = "is_default")]
    pub is_direct: bool,
}

pub(crate) fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MongoLogin {
    #[default]
    Password,
    /// The client certificate of the encryption says who it is.
    X509,
    /// Another server checks the password, so this one has to see it.
    Ldap,
    /// A ticket of Kerberos says who it is.
    Kerberos,
    /// AWS says who it is, for the owner of an access key or a profile there.
    Aws,
    /// Whoever logs in in the browser, where the server says, with OpenID Connect.
    Oidc,
}

impl MongoLogin {
    pub const ALL: [MongoLogin; 6] = [
        MongoLogin::Password,
        MongoLogin::X509,
        MongoLogin::Ldap,
        MongoLogin::Kerberos,
        MongoLogin::Aws,
        MongoLogin::Oidc,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MongoLogin::Password => "Password",
            MongoLogin::X509 => "Client certificate",
            MongoLogin::Ldap => "LDAP",
            MongoLogin::Kerberos => "Kerberos",
            MongoLogin::Aws => "AWS IAM",
            MongoLogin::Oidc => "Browser (OIDC)",
        }
    }

    /// Its name in the protocol and in URLs. With a password, both sides find the best way by themselves.
    pub(crate) fn mechanism(self) -> Option<&'static str> {
        match self {
            MongoLogin::Password => None,
            MongoLogin::X509 => Some("MONGODB-X509"),
            MongoLogin::Ldap => Some("PLAIN"),
            MongoLogin::Kerberos => Some("GSSAPI"),
            MongoLogin::Aws => Some("MONGODB-AWS"),
            MongoLogin::Oidc => Some("MONGODB-OIDC"),
        }
    }

    /// Whether the login needs encryption, or tells a secret to everybody without it.
    pub fn wants_tls(self) -> bool {
        matches!(self, MongoLogin::X509 | MongoLogin::Ldap | MongoLogin::Oidc)
    }

    /// Whether the data source has a password for it.
    pub fn has_password(self) -> bool {
        matches!(self, MongoLogin::Password | MongoLogin::Ldap | MongoLogin::Aws)
    }

    /// Whether the user can belong to a database.
    pub fn has_database(self) -> bool {
        matches!(self, MongoLogin::Password | MongoLogin::Ldap)
    }
}

/// Which servers of a replica set answer what only reads. Changes always go to the primary.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReadsFrom {
    Primary,
    #[default]
    PrimaryPreferred,
    Secondary,
    SecondaryPreferred,
    Nearest,
}

impl ReadsFrom {
    pub const ALL: [ReadsFrom; 5] = [
        ReadsFrom::PrimaryPreferred,
        ReadsFrom::Primary,
        ReadsFrom::SecondaryPreferred,
        ReadsFrom::Secondary,
        ReadsFrom::Nearest,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ReadsFrom::Primary => "Only the primary",
            ReadsFrom::PrimaryPreferred => "The primary, if it is there",
            ReadsFrom::Secondary => "Only a secondary",
            ReadsFrom::SecondaryPreferred => "A secondary, if one is there",
            ReadsFrom::Nearest => "The first that answers",
        }
    }

    /// Its name in the protocol and in URLs.
    pub(crate) fn mode(self) -> &'static str {
        match self {
            ReadsFrom::Primary => "primary",
            ReadsFrom::PrimaryPreferred => "primaryPreferred",
            ReadsFrom::Secondary => "secondary",
            ReadsFrom::SecondaryPreferred => "secondaryPreferred",
            ReadsFrom::Nearest => "nearest",
        }
    }
}
