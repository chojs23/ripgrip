//! Runs a routine under the debugger.
//!
//! On the server, a routine that has lost its debugger runs on to its end. So every run is stopped
//! before its tab or the app goes away.

use std::{collections::VecDeque, pin::pin, sync::Arc, time::Duration};

use gpui_kit::{Context, Task, Window as UiWindow};
use ripgrip_db::{
    Canceller, DataSource, DbError, DbObject, Result,
    debugger::{Breakpoint, Debugger, Ending, Launch, Pause, Progress, Step, Subject, Subjects, Variable, subject},
};
use tokio::{
    sync::{mpsc, watch},
    time::{interval, timeout},
};

use super::{Access, Backend, Job, caught, connect};

pub enum Order {
    Go(Step),
    /// Asks for the variables of a frame.
    Look(usize),
    /// Gives a variable another value, which is SQL.
    SetVariable(Variable, String),
    SetBreakpoint(Breakpoint, bool),
    Stop,
}

pub enum Report {
    /// The routine waits, and these are the texts of all its frames.
    Paused(Pause, Subjects),
    /// Those of the frame that was looked at last.
    Variables(Vec<Variable>),
    /// This order cannot be done, but the routine still waits.
    Refused(DbError),
    /// Nothing comes after this.
    Ended(Ending),
}

/// Dropping it stops the run.
pub struct DebugHandle {
    orders: mpsc::UnboundedSender<Order>,
    _reports: Task<()>,
}

impl DebugHandle {
    pub fn send(&self, order: Order) {
        // The run can have ended right now, and then the report about it is on its way.
        let _ = self.orders.send(order);
    }
}

impl Backend {
    pub fn debug_subject(&self, source: &DataSource, object: &DbObject) -> Job<Result<Subject>> {
        let (source, object, access) = (source.clone(), object.clone(), self.access.clone());
        self.spawn(async move { subject(&mut connect(&source, &access).await?, &object).await })
    }

    pub fn debug<T: 'static>(
        &self,
        source: &DataSource,
        launch: Launch,
        window: &UiWindow,
        cx: &mut Context<T>,
        handle: fn(&mut T, Report, &mut UiWindow, &mut Context<T>),
    ) -> DebugHandle {
        let (orders, inbox) = mpsc::unbounded_channel();
        let (sender, mut reports) = mpsc::unbounded_channel();
        let run = Run {
            source: source.clone(),
            access: self.access.clone(),
            orders: Orders {
                inbox,
                later: VecDeque::new(),
                app_ends: self.access.debuggers.subscribe(),
                is_over: false,
            },
            reports: sender,
        };
        self.runtime.spawn(run.run(launch));
        let _reports = cx.spawn_in(window, async move |tab, cx| {
            while let Some(report) = reports.recv().await {
                if tab.update_in(cx, |tab, window, cx| handle(tab, report, window, cx)).is_err() {
                    break;
                }
            }
        });
        DebugHandle { orders, _reports }
    }

    /// Stops what still runs, and waits for it. The app must not end before.
    pub fn end_debugging(&self) {
        let debuggers = &self.access.debuggers;
        if debuggers.receiver_count() > 0 {
            debuggers.send_replace(true);
            let _ = self.runtime.block_on(async { timeout(Duration::from_secs(4), debuggers.closed()).await });
        }
    }
}

struct Orders {
    inbox: mpsc::UnboundedReceiver<Order>,
    /// Came while the routine was running.
    later: VecDeque<Order>,
    app_ends: watch::Receiver<bool>,
    is_over: bool,
}

impl Orders {
    /// `None` if the run has to stop.
    async fn next(&mut self) -> Option<Order> {
        if self.is_over {
            return None;
        }
        let order = tokio::select! {
            order = self.inbox.recv() => order,
            _ = self.app_ends.wait_for(|ends| *ends) => None,
        };
        let order = order.filter(|order| !matches!(order, Order::Stop));
        self.is_over = order.is_none();
        order
    }

    /// Waits for work of the debugger, which must not be dropped before it is done. If the run has
    /// to stop, the statement is cancelled, and then the work ends by itself.
    async fn wait<T>(&mut self, work: impl Future<Output = T>, canceller: &Canceller) -> T {
        let mut work = pin!(work);
        // The server forgets about it if there was nothing to cancel yet.
        let mut again = interval(Duration::from_millis(500));
        loop {
            let is_over = self.is_over;
            tokio::select! {
                result = &mut work => return result,
                order = self.next(), if !is_over => self.later.extend(order),
                _ = again.tick(), if is_over => {
                    let _ = canceller.cancel().await;
                }
            }
        }
    }

    async fn end(&mut self) {
        while self.next().await.is_some() {}
    }
}

struct Run {
    source: DataSource,
    access: Arc<Access>,
    orders: Orders,
    reports: mpsc::UnboundedSender<Report>,
}

impl Run {
    async fn run(mut self, launch: Launch) {
        let ending = match caught(self.debug(launch)).await.and_then(|ending| ending) {
            Ok(ending) => ending,
            Err(error) => Ending { result: Err(error), messages: Vec::new(), is_reached: false },
        };
        self.report(Report::Ended(ending));
    }

    fn report(&self, report: Report) {
        // Without its tab, the run only goes on until it has stopped.
        let _ = self.reports.send(report);
    }

    async fn debug(&mut self, launch: Launch) -> Result<Ending> {
        let (source, access) = (self.source.clone(), self.access.clone());
        let sessions = async { Ok::<_, DbError>((connect(&source, &access).await?, connect(&source, &access).await?)) };
        let (control, target) = tokio::select! {
            sessions = sessions => sessions?,
            () = self.orders.end() => return Ok(Ending { result: Ok(None), messages: Vec::new(), is_reached: true }),
        };
        let canceller = target.canceller();
        let start = Debugger::start(control, target, launch);
        match self.orders.wait(start, &canceller).await? {
            (_, Progress::Ended(ending)) => Ok(ending),
            (None, Progress::Paused(_)) => unreachable!("only a debugger can pause"),
            (Some(mut debugger), Progress::Paused(pause)) => {
                match self.follow(&mut debugger, pause, &canceller).await {
                    Ok(Some(ending)) => Ok(ending),
                    Ok(None) => Ok(debugger.stop().await),
                    Err(error) => {
                        debugger.stop().await;
                        Err(error)
                    }
                }
            }
        }
    }

    /// Does what the user wants until the routine ends. `None` if it still waits, but has to stop.
    async fn follow(
        &mut self,
        debugger: &mut Debugger,
        mut pause: Pause,
        canceller: &Canceller,
    ) -> Result<Option<Ending>> {
        loop {
            let subjects = debugger.subjects(&pause.frames).await?;
            self.report(Report::Paused(pause, subjects));
            let step = loop {
                let order = match self.orders.later.pop_front() {
                    Some(order) => Some(order),
                    None => self.orders.next().await,
                };
                let answer = match order {
                    None | Some(Order::Stop) => return Ok(None),
                    Some(Order::Go(step)) => break step,
                    Some(Order::Look(frame)) => debugger.look(frame).await.map(Some),
                    Some(Order::SetVariable(variable, value)) => {
                        debugger.set_variable(&variable, &value).await.map(Some)
                    }
                    Some(Order::SetBreakpoint(place, is_on)) => {
                        debugger.set_breakpoint(place, is_on).await.map(|()| None)
                    }
                };
                match answer {
                    Ok(Some(variables)) => self.report(Report::Variables(variables)),
                    Ok(None) => {}
                    Err(error) => self.report(Report::Refused(error)),
                }
            };
            match self.orders.wait(debugger.go(step), canceller).await? {
                Progress::Paused(next) => pause = next,
                Progress::Ended(ending) => return Ok(Some(ending)),
            }
        }
    }
}
