// implements: task-flow
//! What the model of the whole machine (`crates/machine-model`) runs of the hosts' owners and the
//! moves between providers: their decisions, called as they are.
use alondra_domain_model::{Command, DomainError, DomainState, TaskId};

pub mod provider_transition {
    use super::*;
    pub use crate::provider_transition::MoveStart;

    pub fn move_start(state: &DomainState, task: &TaskId) -> Result<MoveStart, DomainError> {
        crate::provider_transition::move_start(state, task)
    }
    pub fn ready_in(state: &DomainState, task: &TaskId) -> Result<bool, DomainError> {
        crate::provider_transition::ready_in(state, task)
    }
}

pub mod sdk_owner {
    use super::*;

    pub const HOST: &str = alondra_engine_ports::hosts::HOST;

    pub fn ended_node_tasks(state: &DomainState) -> Vec<TaskId> {
        crate::sdk_owner::ended_node_tasks(state)
    }
    pub fn reads_as_working(state: &DomainState) -> Vec<TaskId> {
        crate::sdk_owner::reads_as_working(state)
    }
    pub fn takeable(state: &DomainState, task: &TaskId) -> bool {
        crate::sdk_owner::takeable(state, task)
    }
    pub fn answered_without_the_gate(state: &DomainState, command: &Command) -> Option<TaskId> {
        crate::sdk_owner::answered_without_the_gate(state, command)
    }
}
