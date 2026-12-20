// implements: command-runs
//! The commands a node hands Alondra with `run_command`: Alondra runs them in the task's worktree
//! while the node spends no turn, and the task flow wakes the node once, when the last one ends.
//! It reads the task flow's state and records in it; it knows nothing of nodes or providers.

#[cfg(test)]
#[path = "../../test_support.rs"]
pub mod test_support;

#[macro_use]
extern crate alondra_foundation;

pub mod runner;
pub mod runs;

use alondra_domain_model::{Command, CommandEnvelope, DomainState, PROTOCOL_VERSION};
use alondra_domain_model::TaskId;
use alondra_engine_ports::Runtime;
use alondra_engine_ports::gate::GateOf as _;
use alondra_engine_ports::journal::StoreError;
use alondra_foundation::clock;
use runs::{Ended, Runs, Slots};
use std::sync::{Arc, Mutex, mpsc};

/// Keeps the commands of every task in line with the domain for as long as the daemon runs.
pub async fn run(domain: Arc<dyn Runtime>) {
    let changes = domain.subscribe();
    let granted = domain.gate().subscribe();
    let reader = domain.clone();
    let slots = Arc::new(Gate(domain.clone()));
    serve(changes, Some(granted), slots, Arc::new(move || reader.state()), Arc::new(move |command| record(&*domain, command))).await;
}

/// The admission gate of the daemon's runtime.
struct Gate(Arc<dyn Runtime>);

impl Slots for Gate {
    fn may_start(&self, task: &TaskId) -> bool {
        self.0.gate().may_run_commands(task, clock::now_millis())
    }
    fn ended(&self, task: &TaskId) {
        self.0.gate().commands_ended(task);
    }
}

type ReadState = Arc<dyn Fn() -> Arc<DomainState> + Send + Sync>;
type Record = Arc<dyn Fn(Command) + Send + Sync>;

/// One pass each time the state changes, the gate gives a slot, a command ends or the earliest
/// time limit comes; it ends when the state stops changing.
async fn serve<T: Send + Sync>(mut changes: tokio::sync::watch::Receiver<T>, mut granted: Option<tokio::sync::watch::Receiver<u64>>,
    slots: Arc<dyn Slots>, state: ReadState, recorder: Record) {
    let boot = alondra_foundation::random_hex(16);
    let (sender, ended) = mpsc::channel::<Ended>();
    let (wake, mut woken) = tokio::sync::mpsc::unbounded_channel::<()>();
    let ended = Arc::new(Mutex::new(ended));
    let runs = Arc::new(Mutex::new(Runs::new(boot, forwarding(sender, wake)).gated(slots)));
    loop {
        let (state_now, recorder_now, runs_now, ended_now) = (state.clone(), recorder.clone(), runs.clone(), ended.clone());
        let pass = clock::spawn_blocking(move || {
            let mut runs = runs_now.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut commands: Vec<Command> = ended_now.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .try_iter().map(|end| runs.ended(end)).collect();
            runs.expire(clock::instant());
            commands.extend(runs.reconcile(&state_now(), clock::now_millis()));
            let next = runs.next_deadline();
            drop(runs);
            for command in commands {
                recorder_now(command);
            }
            next
        });
        let next = pass.await.unwrap_or_else(|_| {
            log!("a pass over the commands Alondra runs for nodes failed");
            None
        });
        let time_limit = async {
            match next {
                Some(deadline) => clock::sleep_until(deadline).await,
                None => std::future::pending().await,
            }
        };
        let slot_given = async {
            match granted.as_mut() {
                Some(granted) => granted.changed().await.is_ok(),
                None => std::future::pending().await,
            }
        };
        let mut gate_gone = false;
        tokio::select! {
            changed = changes.changed() => if changed.is_err() { return },
            _ = woken.recv() => {}
            () = time_limit => {}
            open = slot_given => gate_gone = !open,
        }
        if gate_gone {
            granted = None;
        }
    }
}

/// A sender whose every message also wakes the loop.
fn forwarding(sender: mpsc::Sender<Ended>, wake: tokio::sync::mpsc::UnboundedSender<()>) -> mpsc::Sender<Ended> {
    let (forward, received) = mpsc::channel::<Ended>();
    std::thread::spawn(move || {
        for ended in received {
            if sender.send(ended).is_err() || wake.send(()).is_err() {
                return;
            }
        }
    });
    forward
}

/// How many times a record is tried again when another commit landed between reading the state
/// and committing on it.
const STALE_ATTEMPTS: usize = 3;

/// Records `command` as Alondra. A command that changes nothing (its task ended, or it was
/// recorded already) is not an error.
fn record(domain: &dyn Runtime, command: Command) {
    for _ in 0..STALE_ATTEMPTS {
        let state: Arc<DomainState> = domain.state();
        let envelope = CommandEnvelope {
            protocol_version: PROTOCOL_VERSION,
            data_epoch: state.data_epoch.clone(),
            command_id: format!("command-run-{}", alondra_foundation::random_hex(16)).into(),
            expected_revision: state.revision,
            command: command.clone(),
        };
        let refused = match domain.execute_as_system(envelope) {
            Ok(_) => return,
            Err(StoreError::Domain(error)) => error,
            Err(StoreError::Storage(error)) => {
                log!("could not record a command Alondra ran for a node: {error}");
                return;
            }
        };
        match refused.code.as_str() {
            "stale_revision" => continue,
            "no_effect" | "no_task" | "task_not_active" => return,
            _ => {
                log!("could not record a command Alondra ran for a node: {}", refused.message);
                return;
            }
        }
    }
    log!("could not record a command Alondra ran for a node: the state kept moving");
}

#[cfg(test)]
#[path = "serve_tests.rs"]
mod serve_tests;
