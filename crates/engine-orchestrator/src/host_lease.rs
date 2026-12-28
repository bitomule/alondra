// implements: session-recovery
//! The one host the orchestrator's batches run on at a time: taken before its process exists, and
//! free once that process ended. A daemon that stops ends the host whatever moment of it it meets,
//! and starts no other.
use crate::locks::{AfterPanic as _, Poisonable as _};
use alondra_engine_ports::agent_host::HostStop;
use std::sync::{Condvar, Mutex, MutexGuard};

#[derive(Default)]
enum Slot {
    #[default]
    Free,
    /// A batch is about to start its host, or its process is so new that nothing can stop it yet.
    Starting(String),
    Running(String, HostStop),
}

#[derive(Default)]
struct State {
    slot: Slot,
    stopping: bool,
}

/// Recovered after panic: each holder replaces one complete value.
#[derive(Default)]
pub struct HostLease {
    state: Mutex<State>,
    freed: Condvar,
}

const NAME: &str = "the orchestrator host";

impl HostLease {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock_or_recover(NAME)
    }

    pub fn running(&self) -> Option<HostStop> {
        match &self.state().slot {
            Slot::Running(_, stop) => Some(stop.clone()),
            Slot::Free | Slot::Starting(_) => None,
        }
    }

    /// Whether the daemon asked for the end of every host: none starts any more.
    pub fn stopping(&self) -> bool {
        self.state().stopping
    }

    pub(crate) fn take(&self, run: &str) -> anyhow::Result<()> {
        let mut state = self.state();
        anyhow::ensure!(!state.stopping, "the daemon is stopping");
        anyhow::ensure!(matches!(state.slot, Slot::Free), "another orchestrator host is still registered");
        state.slot = Slot::Starting(run.to_owned());
        Ok(())
    }

    /// The host `run` just started. `false` when the daemon stops: whoever started it ends it.
    pub(crate) fn started(&self, run: &str, stop: HostStop) -> bool {
        let mut state = self.state();
        if state.stopping {
            return false;
        }
        state.slot = Slot::Running(run.to_owned(), stop);
        true
    }

    pub(crate) fn free(&self, run: &str) {
        let mut state = self.state();
        if matches!(&state.slot, Slot::Starting(held) | Slot::Running(held, _) if held == run) {
            state.slot = Slot::Free;
            self.freed.notify_all();
        }
    }

    /// Ends the host, and returns once the batch that held it saw its process end.
    pub fn stop(&self) {
        let mut state = self.state();
        state.stopping = true;
        if let Slot::Running(run, stop) = &state.slot && let Err(error) = stop.kill() {
            return log!("orchestrator: the host of batch {run} did not stop with the daemon: {error}");
        }
        while !matches!(state.slot, Slot::Free) {
            state = self.freed.wait(state).or_recover(NAME, || self.state.clear_poison());
        }
    }
}
