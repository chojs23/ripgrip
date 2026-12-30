//! Shows the server who the user is, without a password: with Kerberos where a domain knows the server.
//!
//! Windows can also do it without a domain, with NTLM. That is the case for a server on the same computer, for one.
//! It has one name for both ways, "Negotiate", but no crate offers it in a way that stays safe if there is no ticket.
//! So this does what it does.

use crate::{Result, session::kerberos::Kerberos};

pub enum WindowsLogin {
    Kerberos(Kerberos),
    #[cfg(windows)]
    Ntlm(ntlm::Login),
}

impl WindowsLogin {
    /// Returns the first message for the server as well.
    pub async fn start(host: &str, port: u16) -> Result<(Self, Vec<u8>)> {
        // Domains only know whole names. Only Windows has this variable.
        let domain = std::env::var("USERDNSDOMAIN").ok().filter(|_| !host.contains('.'));
        let host = domain.map_or_else(|| host.to_owned(), |domain| format!("{host}.{}", domain.to_lowercase()));
        let service = format!("MSSQLSvc/{host}:{port}");
        match Kerberos::start(service.clone()).await {
            Ok((login, first)) => Ok((Self::Kerberos(login), first)),
            #[cfg(windows)]
            Err(no_ticket) => {
                let (login, first) = ntlm::Login::start(service).await.map_err(|_| no_ticket)?;
                Ok((Self::Ntlm(login), first))
            }
            #[cfg(not(windows))]
            Err(no_ticket) => Err(no_ticket),
        }
    }

    /// Returns `None` instead of a message if the server needs nothing more.
    pub async fn answer(self, message: Vec<u8>) -> Result<(Self, Option<Vec<u8>>)> {
        match self {
            Self::Kerberos(login) => login.answer(message).await.map(|(login, next)| (Self::Kerberos(login), next)),
            #[cfg(windows)]
            Self::Ntlm(login) => login.answer(message).await.map(|(login, next)| (Self::Ntlm(login), next)),
        }
    }
}

#[cfg(windows)]
mod ntlm {
    use winauth::{
        NextBytes as _,
        windows::{NtlmSspi, NtlmSspiBuilder},
    };

    use crate::{
        DbError, Result,
        session::{connection_error, kerberos::without_blocking},
    };

    pub struct Login(NtlmSspi);

    impl Login {
        pub async fn start(service: String) -> Result<(Self, Vec<u8>)> {
            without_blocking(move || {
                let mut ntlm = NtlmSspiBuilder::new().target_spn(&service).build().map_err(refused)?;
                let first = ntlm.next_bytes(None).map_err(refused)?;
                first.map(|first| (Self(ntlm), first)).ok_or_else(|| refused("it has nothing to say"))
            })
            .await
        }

        pub async fn answer(mut self, message: Vec<u8>) -> Result<(Self, Option<Vec<u8>>)> {
            without_blocking(move || {
                let next = self.0.next_bytes(Some(&message)).map_err(refused)?;
                Ok((self, next))
            })
            .await
        }
    }

    fn refused(error: impl std::fmt::Display) -> DbError {
        connection_error(format!("Windows does not log in to the server: {error}"))
    }
}
