// implements: task-slot
//! What the model of the whole machine (`crates/machine-model`) runs of the gate: its decisions,
//! called as they are, which the gate itself keeps crate-private.
use alondra_core::Millis;
use alondra_domain_model::{DomainState, ReadIndex, Returns, TaskId};
use alondra_view_model::LivePacing;
use std::collections::BTreeSet;

pub mod admission {
    use super::*;
    pub use crate::admission::{Hold, Key, Waiting};
    pub use crate::machine_state::NoRoom;
    pub use crate::turn_permit::{Permits, TurnPermit};
    pub use alondra_engine_ports::hosts::{Carrier, Claim, ExecutionHold};

    /// What the screens and the log are told of one reading of the gate.
    pub struct Told {
        pub pacing: LivePacing,
        /// The line of the log that says why the queue does not move; none when it moves.
        pub line: Option<String>,
    }

    pub fn told(state: &DomainState, queue: Vec<Waiting>, working: BTreeSet<TaskId>, limit: u32, returns: &Returns, hold: Option<Hold>) -> Told {
        let snapshot = crate::admission::Snapshot::of_queue(state, queue, working, limit, returns, hold);
        Told {
            pacing: LivePacing { working: snapshot.working, limit, queued: snapshot.live_queue(state, &crate::pauses::Pauses::default()), ..LivePacing::default() },
            line: snapshot.held_line(state, 0),
        }
    }
    pub fn decide_pacing(working: usize, limit: u32, warned: bool, last_admission: Option<Millis>, spacing: Millis, now: Millis) -> Result<(), Hold> {
        crate::admission::decide_pacing(working, limit, warned, last_admission, spacing, now)
    }
    pub fn ordered(queue: Vec<Waiting>) -> Vec<Waiting> {
        crate::admission::ordered(queue)
    }
    pub fn slot_tasks(state: &DomainState, index: &ReadIndex) -> BTreeSet<TaskId> {
        crate::admission::slot_tasks(state, index)
    }
    pub fn turns_to_grant(queue: &[Waiting], free: usize, start_reserves: bool) -> Vec<TaskId> {
        crate::admission::turns_to_grant(queue, free, start_reserves)
    }
    pub fn waiting_turns(state: &DomainState) -> BTreeSet<TaskId> {
        crate::admission::waiting_turns(state)
    }
}
