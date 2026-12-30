//! Shows a server who the user is with a ticket of Kerberos, which `kinit` or the login to a domain has fetched. The
//! libraries of the system do the work, so no password passes through here.

use cross_krb5::{ClientCtx, InitiateFlags, K5Ctx as _, PendingClientCtx, Step};

use crate::{DbError, Result, session::connection_error};

pub struct Kerberos(State);

enum State {
    /// The server still has to say something.
    Asking(PendingClientCtx),
    /// Both sides know each other.
    Done(ClientCtx),
}

impl Kerberos {
    /// Returns the first message for the server as well. `service` is the name that the domain knows the server by,
    /// such as `mongodb/db.example.com`.
    pub async fn start(service: String) -> Result<(Self, Vec<u8>)> {
        without_blocking(move || match ClientCtx::new(InitiateFlags::empty(), None, &service, None) {
            Ok((context, first)) => Ok((Self(State::Asking(context)), first.to_vec())),
            Err(error) => {
                let reason = error.to_string();
                let hint = if reason.contains("credentials") { "\nLog in with: kinit" } else { "" };
                Err(connection_error(format!("There is no Kerberos ticket for {service}: {}{hint}", reason.trim())))
            }
        })
        .await
    }

    pub fn is_done(&self) -> bool {
        matches!(self.0, State::Done(_))
    }

    /// Returns `None` instead of a message if the server needs nothing more.
    pub async fn answer(self, message: Vec<u8>) -> Result<(Self, Option<Vec<u8>>)> {
        without_blocking(move || match self.0 {
            State::Done(_) => Ok((self, None)),
            State::Asking(context) => Ok(match context.step(&message).map_err(refused)? {
                Step::Finished((context, last)) => (Self(State::Done(context)), last.map(|last| last.to_vec())),
                Step::Continue((context, next)) => (Self(State::Asking(context)), Some(next.to_vec())),
            }),
        })
        .await
    }

    /// The last step of the logins with SASL (RFC 4752): the server offers to protect what follows, and this declines,
    /// as that is up to TLS. `user` can be empty for the one of the ticket.
    pub fn decline_protection(&mut self, offer: &[u8], user: &str) -> Result<Vec<u8>> {
        const NO_LAYER: u8 = 1;
        let State::Done(context) = &mut self.0 else { return Err(refused("the server has ended the login too early")) };
        let offer = context.unwrap(offer).map_err(refused)?;
        if offer.first().is_none_or(|layers| layers & NO_LAYER == 0) {
            return Err(refused("the server insists on a protection by Kerberos"));
        }
        let choice = [&[NO_LAYER, 0, 0, 0], user.as_bytes()].concat();
        Ok(context.wrap(false, &choice).map_err(refused)?.to_vec())
    }
}

/// The libraries can ask the domain for a ticket meanwhile.
pub async fn without_blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(work).await.map_err(refused)?
}

fn refused(error: impl std::fmt::Display) -> DbError {
    connection_error(format!("The login with Kerberos has failed: {error}"))
}
