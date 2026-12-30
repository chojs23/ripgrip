//! For servers that do not answer any more, as after a laptop was asleep or a VPN has gone.
//!
//! The system still takes the connection for a good one then, so everything would wait for it without an end.

use std::{
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::{Duration, Instant},
};

use socket2::{SockRef, TcpKeepalive};
use tokio::{net::TcpStream, sync::Notify, time::timeout};

use super::connection_error;
use crate::{DbError, Result};

/// How long a server has to answer what costs it nothing.
pub const ANSWER_TIME: Duration = Duration::from_secs(10);

/// How long a server has to end a statement that was stopped, if there is nobody to decide it. Undoing
/// what it has done so far can take a while.
pub const STOP_TIME: Duration = Duration::from_secs(30);

/// Some servers of clouds sleep, and only wake up for a login.
pub const LOGIN_TIME: Duration = Duration::from_secs(30);

/// After this time without a word, the system asks the other side whether it is still there. Some firewalls
/// also forget about connections that are silent for minutes, as they are while a long query runs.
pub const SILENCE: Duration = Duration::from_secs(30);
/// How often it asks again without an answer.
pub const QUESTIONS: u32 = 3;
pub const BETWEEN_QUESTIONS: Duration = Duration::from_secs(10);

/// Finds out when the other side has gone, also while there is only something to wait for.
pub fn watch(stream: &TcpStream) {
    let questions = TcpKeepalive::new().with_time(SILENCE).with_interval(BETWEEN_QUESTIONS).with_retries(QUESTIONS);
    // Without them, it only takes longer to find out.
    let _ = SockRef::from(stream).set_tcp_keepalive(&questions);
}

pub async fn log_in<T>(time: Duration, login: impl Future<Output = Result<T>>) -> Result<T> {
    LoginTime::new(time).on(login).await
}

/// The time that a server has for a login in several steps. What somebody else takes between them does not count.
pub struct LoginTime {
    whole: Duration,
    left: Duration,
}

impl LoginTime {
    pub fn new(whole: Duration) -> Self {
        Self { whole, left: whole }
    }

    pub async fn on<T>(&mut self, step: impl Future<Output = Result<T>>) -> Result<T> {
        let started = Instant::now();
        let late = |_| connection_error(format!("No login after {} s", self.whole.as_secs()));
        let result = timeout(self.left, step).await.map_err(late)?;
        self.left = self.left.saturating_sub(started.elapsed());
        result
    }
}

/// Ends what waits for an answer, and the connection with it.
#[derive(Default)]
pub struct GiveUp {
    is_given_up: AtomicBool,
    wanted: Notify,
    /// Changes whenever a statement starts or ends.
    statement: AtomicU64,
}

impl GiveUp {
    pub fn next_statement(&self) {
        self.statement.fetch_add(1, Ordering::Relaxed);
    }

    /// Gives up if this comes to nothing, unless the statement has ended by itself meanwhile.
    pub async fn unless<T, E>(&self, stopped: impl Future<Output = std::result::Result<T, E>>) {
        let statement = self.statement.load(Ordering::Relaxed);
        let is_stopped = matches!(timeout(ANSWER_TIME, stopped).await, Ok(Ok(_)));
        if !is_stopped && self.statement.load(Ordering::Relaxed) == statement {
            self.now();
        }
    }

    pub fn now(&self) {
        self.is_given_up.store(true, Ordering::Relaxed);
        self.wanted.notify_one();
    }

    pub async fn wanted(&self) {
        self.wanted.notified().await;
    }

    /// Tells the reason, in place of what the driver says about a closed connection.
    pub fn explain(&self, error: DbError) -> DbError {
        match self.is_given_up.load(Ordering::Relaxed) {
            true => connection_error("Stopped by closing the connection, as the server did not answer"),
            false => error,
        }
    }
}
