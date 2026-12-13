//! The checks of the daemon's memory: a HOME of the size and shape of a real one, a counter of the
//! bytes the process keeps allocated, and the scenarios of `specs/daemon-memory` run on them.
#![cfg(test)]

#[path = "../../test_support.rs"]
mod test_support;

mod allocation;
mod boundary;
mod budget;
mod command_cost;
mod command_time;
mod context_retention;
mod ended_details;
mod ended_journals;
mod history_summary;
mod summary_on_a_copy;
mod home;
mod measure;
#[path = "../../alondrad/src/measure_memory.rs"]
#[allow(dead_code)]
mod measure_memory;
mod runtime;
