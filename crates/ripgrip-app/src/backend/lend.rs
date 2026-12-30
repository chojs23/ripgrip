//! Lends data sources to AI tools, for as long as the user wants it.

use std::{
    collections::BTreeSet,
    io::{self, ErrorKind},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use ripgrip_db::{DataSource, McpAccess, Result, Session};
use ripgrip_mcp::{Approval, Host, Lent, Server, Wish};
use tokio::sync::{Mutex, mpsc, oneshot};
use uuid::Uuid;

use super::{Access, Backend, Job, connect};

/// Those that systems give to outgoing connections start above, so nothing else gets one of these by chance.
const PORTS: std::ops::RangeInclusive<u16> = 17433..=17442;

#[derive(Default)]
pub(super) struct Lending {
    server: Mutex<Option<Server>>,
    /// Counts what the user has wanted. Only the last wish counts, whichever task is the first to run.
    wishes: AtomicU64,
}

/// What the user has to do with a statement of an AI tool.
pub enum ToolEvent {
    /// Whether this may run. Nobody waits any more if the sender is closed.
    Approve(Wish, oneshot::Sender<Option<Approval>>),
    /// They have allowed this one, and it is over.
    HasRun(Wish),
}

struct Lender {
    access: Arc<Access>,
    lent: BTreeSet<Uuid>,
    writable: BTreeSet<Uuid>,
    user: mpsc::UnboundedSender<ToolEvent>,
    /// The user gets one question at a time.
    turn: Mutex<()>,
}

impl Host for Lender {
    fn sources(&self) -> Vec<Lent> {
        let sources = self.access.sources.lock().unwrap();
        let lent = sources.iter().filter(|source| can_be_lent(source) && self.lent.contains(&source.id));
        lent.map(|source| Lent {
            source: source.clone(),
            may_write: self.writable.contains(&source.id) && !source.read_only,
        })
        .collect()
    }

    async fn connect(&self, source: DataSource) -> Result<Session> {
        connect(&source, &self.access).await
    }

    async fn approve(&self, wish: Wish) -> Option<Approval> {
        let _turn = self.turn.lock().await;
        let (answer, answered) = oneshot::channel();
        self.user.send(ToolEvent::Approve(wish, answer)).ok()?;
        answered.await.ok()?
    }

    fn has_run(&self, wish: Wish) {
        let _ = self.user.send(ToolEvent::HasRun(wish));
    }
}

/// Not one that joins the others, as it also reaches those that the user does not lend. SQL files have no rows.
pub fn can_be_lent(source: &DataSource) -> bool {
    !source.joins && !source.is_written()
}

impl Backend {
    /// Starts the server for AI tools, or ends it. What was running for them until now ends in any case, so nobody
    /// goes on with a data source that is not lent any more. Returns the port, or `None` if a later call has
    /// come before this one.
    pub fn lend(
        &self,
        mcp: McpAccess,
        key: String,
        user: mpsc::UnboundedSender<ToolEvent>,
    ) -> Job<io::Result<Option<u16>>> {
        let (access, lending) = (self.access.clone(), self.lending.clone());
        let wish = lending.wishes.fetch_add(1, Ordering::SeqCst) + 1;
        self.spawn(async move {
            let mut server = lending.server.lock().await;
            if lending.wishes.load(Ordering::SeqCst) != wish {
                return Ok(None);
            }
            if let Some(server) = server.take() {
                server.stop().await;
            }
            if !mcp.is_on {
                return Ok(None);
            }
            let start = |port| {
                let lender = Lender {
                    access: access.clone(),
                    lent: mcp.sources.clone(),
                    writable: mcp.writes.clone(),
                    user: user.clone(),
                    turn: Mutex::default(),
                };
                Server::start(lender, &key, port)
            };
            let started = match mcp.port {
                // The tools know this one.
                Some(port) => start(port).await?,
                None => {
                    let mut ports = PORTS;
                    loop {
                        let Some(port) = ports.next() else { return Err(ErrorKind::AddrInUse.into()) };
                        match start(port).await {
                            Err(error) if error.kind() == ErrorKind::AddrInUse => {}
                            started => break started?,
                        }
                    }
                }
            };
            let port = started.port();
            *server = Some(started);
            Ok(Some(port))
        })
    }
}
