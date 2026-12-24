// implements: task-flow/codex-cut
//! The server's clock for snoozed cards: it wakes at the nearest return time, brings back every
//! card already due when the daemon starts, and looks again after each committed change of the
//! cards and each change of the Mac's clock or time zone. A return time is an absolute instant,
//! so a new time zone never moves one; the clock only re-reads it against the present. The same
//! clock ends the waits of Codex turns a failure that passes ended, so they go on.
use crate::domain_schedule_runner::execute_system;
use alondra_domain_model::{Command, DomainEffect};
use alondra_engine_ports::Runtime;
use alondra_engine_ports::schedule_clock::{ClockChange, ScheduleClock, Watch};
use std::future::Future;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClockWake {
    Deadline,
    Changed(ClockChange),
    Closed,
}

/// What the loop needs from time: the present, and a wait that ends at a deadline or when the
/// Mac's clock or time zone changes.
pub(crate) trait Clock: Send {
    fn now(&self) -> i64;
    fn wait(&mut self, deadline: Option<i64>) -> impl Future<Output = ClockWake> + Send;
}

pub(crate) struct WallClock {
    wall: Arc<dyn ScheduleClock>,
    changes: Watch<ClockChange>,
}

impl WallClock {
    pub(crate) fn new(wall: Arc<dyn ScheduleClock>) -> Self {
        let changes = wall.changes();
        Self { wall, changes }
    }
}

impl Clock for WallClock {
    fn now(&self) -> i64 {
        alondra_core::now_millis()
    }

    async fn wait(&mut self, deadline: Option<i64>) -> ClockWake {
        let changes = &mut self.changes.receiver;
        let Some(deadline) = deadline else {
            return changed(changes.changed().await.is_ok(), changes);
        };
        let mut timer = self.wall.timer_at(deadline);
        tokio::select! {
            result = changes.changed() => changed(result.is_ok(), changes),
            result = timer.receiver.wait_for(|fired| *fired) => if result.is_ok() { ClockWake::Deadline } else { ClockWake::Closed },
        }
    }
}

fn changed(open: bool, changes: &mut tokio::sync::watch::Receiver<ClockChange>) -> ClockWake {
    if open { ClockWake::Changed(*changes.borrow_and_update()) } else { ClockWake::Closed }
}

/// Sends on the Codex turns whose wait after a failure that passes is over at `now`.
fn retry_due(domain: &dyn Runtime, now: i64) -> anyhow::Result<()> {
    if domain.read().state().next_native_retry().is_some_and(|due| due <= now) {
        execute_system(domain, Command::RetryNativeTurns { now })?;
    }
    Ok(())
}

/// Brings back the snoozed cards already due at `now`; how many came back.
fn return_due(domain: &dyn Runtime, now: i64) -> anyhow::Result<usize> {
    let outcome = execute_system(domain, Command::ResurfaceDueCards { now })?;
    Ok(outcome.effects.iter().filter(|effect| matches!(effect, DomainEffect::NotifyUser { .. })).count())
}

pub(crate) async fn run_with<C: Clock>(domain: Arc<dyn Runtime>, mut clock: C) {
    let mut commits = domain.subscribe();
    loop {
        let now = clock.now();
        let retried = match retry_due(&*domain, now) {
            Ok(()) => true,
            Err(error) => {
                log!("could not send on the Codex turns whose wait is over: {error}");
                false
            }
        };
        let failed = match return_due(&*domain, now) {
            Ok(0) => false,
            Ok(returned) => {
                log!("{returned} snoozed cards came back");
                false
            }
            Err(error) => {
                log!("could not bring back the snoozed cards that are due: {error}");
                true
            }
        };
        commits.borrow_and_update();
        let snoozed = if failed { None } else { domain.read().index().next_snoozed_until() };
        let retry = if retried { domain.read().state().next_native_retry() } else { None };
        let deadline = [snoozed, retry].into_iter().flatten().min();
        tokio::select! {
            result = commits.changed() => if result.is_err() { return },
            wake = clock.wait(deadline) => if wake == ClockWake::Closed { return },
        }
    }
}

pub async fn run(domain: Arc<dyn Runtime>) {
    let clock = WallClock::new(domain.ports().schedule_clock());
    run_with(domain, clock).await
}

#[cfg(all(test, not(feature = "whole-engine")))]
#[path = "snooze_clock_tests.rs"]
mod tests;
