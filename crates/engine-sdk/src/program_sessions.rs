//! What a program update asks of the nodes that run that program.
// implements: program-updates
use alondra_core::accounts::Provider;
use alondra_domain_model::TaskId;
use alondra_engine_ports::Runtime;

use crate::sdk_owner::SdkOwners as _;

/// Nodes with a turn under way, a command left running or a turn on its way to them.
pub fn node_turns_under_way(domain: &dyn Runtime, provider: Provider, given_slot: &dyn Fn(&TaskId) -> bool) -> usize {
    let read = domain.read();
    let state = read.state();
    state.tasks.values().filter(|task| !task.over() && task.provider == provider && task.agent_id.is_some())
        .filter(|task| state.lifecycle_of(&task.id).is_ok_and(|lifecycle| lifecycle.turn().is_some() || !lifecycle.running_work().is_empty())
            || given_slot(&task.id))
        .count()
}

/// Asks to close the hosts of the resting nodes of `provider`; whether any is still open.
pub fn close_resting_nodes(domain: &dyn Runtime, provider: Provider) -> bool {
    let read = domain.read();
    let state = read.state();
    let mut open = false;
    for task in state.tasks.values().filter(|task| !task.over() && task.provider == provider) {
        let Some(agent) = &task.agent_id else { continue };
        if domain.owns_sdk_host(agent) && state.host_releasable(&task.id) {
            domain.ask_to_release_host(agent);
            open = true;
        }
    }
    open
}
