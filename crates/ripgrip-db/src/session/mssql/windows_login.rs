//! Shows the server who the user is on Windows, with the system's own SSPI. No password passes through here.
//!
//! Windows has one name for both ways, "Negotiate", but no crate offers it in a way that stays safe if there is no
//! ticket. So this does what it does: Kerberos where a domain knows the server, and otherwise NTLM. That is the case
//! for a server on the same computer, for one.

#[cfg(not(windows))]
pub use elsewhere::WindowsLogin;
#[cfg(windows)]
pub use system::WindowsLogin;

#[cfg(not(windows))]
mod elsewhere {
    use crate::{Result, session::connection_error};

    /// Nobody has one.
    pub enum WindowsLogin {}

    impl WindowsLogin {
        pub async fn start(_: &str, _: u16) -> Result<(Self, Vec<u8>)> {
            Err(connection_error("A login with the Windows account only works on Windows"))
        }

        pub async fn answer(self, _: Vec<u8>) -> Result<(Self, Option<Vec<u8>>)> {
            match self {}
        }
    }
}

#[cfg(windows)]
mod system {
    use cross_krb5::{ClientCtx, InitiateFlags, PendingClientCtx, Step};
    use winauth::{
        NextBytes as _,
        windows::{NtlmSspi, NtlmSspiBuilder},
    };

    use crate::{Result, session::connection_error};

    pub struct WindowsLogin(Way);

    enum Way {
        /// `None` once both sides know each other.
        Kerberos(Option<PendingClientCtx>),
        Ntlm(NtlmSspi),
    }

    impl WindowsLogin {
        /// Returns the first message for the server as well. Windows can ask the domain for it.
        pub async fn start(host: &str, port: u16) -> Result<(Self, Vec<u8>)> {
            // Domains only know whole names.
            let domain = std::env::var("USERDNSDOMAIN").ok().filter(|_| !host.contains('.'));
            let host = domain.map_or_else(|| host.to_owned(), |domain| format!("{host}.{}", domain.to_lowercase()));
            let service = format!("MSSQLSvc/{host}:{port}");
            without_blocking(move || {
                let no_ticket = match ClientCtx::new(InitiateFlags::empty(), None, &service, None) {
                    Ok((context, first)) => return Ok((Self(Way::Kerberos(Some(context))), first.to_vec())),
                    Err(error) => error,
                };
                let mut ntlm = NtlmSspiBuilder::new().target_spn(&service).build().map_err(refused)?;
                match ntlm.next_bytes(None) {
                    Ok(Some(first)) => Ok((Self(Way::Ntlm(ntlm)), first)),
                    _ => Err(refused(no_ticket)),
                }
            })
            .await
        }

        /// Returns `None` instead of a message if the server needs nothing more.
        pub async fn answer(self, message: Vec<u8>) -> Result<(Self, Option<Vec<u8>>)> {
            without_blocking(move || match self.0 {
                Way::Kerberos(None) => Ok((self, None)),
                Way::Kerberos(Some(context)) => Ok(match context.step(&message).map_err(refused)? {
                    Step::Finished((_, last)) => (Self(Way::Kerberos(None)), last.map(|last| last.to_vec())),
                    Step::Continue((context, next)) => (Self(Way::Kerberos(Some(context))), Some(next.to_vec())),
                }),
                Way::Ntlm(mut ntlm) => {
                    let next = ntlm.next_bytes(Some(&message)).map_err(refused)?;
                    Ok((Self(Way::Ntlm(ntlm)), next))
                }
            })
            .await
        }
    }

    async fn without_blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
        tokio::task::spawn_blocking(work).await.map_err(refused)?
    }

    fn refused(error: impl std::fmt::Display) -> crate::DbError {
        connection_error(format!("Windows does not log in to the server: {error}"))
    }
}
