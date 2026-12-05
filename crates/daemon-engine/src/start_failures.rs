//! What keeps every open task in someone's hands once its start goes wrong: the failures are
//! recorded in the kernel (`alondra_engine_kernel_api::start_failures`); the engine adds what it knows
//! of how each open task gets going.
use crate::gate::GateOf as _;
use crate::live::LiveOf as _;
use crate::locks::Poisonable as _;
use crate::live::Relaunch;
use alondra_engine_ports::Runtime;
use crate::domain_store::{AutoLaunchReason, AutoLaunchState};
use alondra_domain_model::{DomainState, LifecycleRecord, NodeFact, Start, StartFacts, TaskId};
use anyhow::Result;
use std::collections::BTreeMap;
pub use alondra_engine_kernel_api::start_failures::{ended, failed, plan_changed, problem_of, raise};

/// What the daemon knows of how every open task gets going. A task a move left without an execution
/// waits for its start on the new account (`provider_transition::start_moved`) as a launch does.
pub fn facts(domain: &dyn Runtime, state: &DomainState) -> Result<BTreeMap<TaskId, StartFacts>> {
    let store = domain.store().lock_or_exit("the domain store");
    let planned = store.planned_tasks()?;
    let autos = store.auto_launches()?;
    let retries = store.start_retries()?;
    let queued: Vec<TaskId> = store.launch_queue()?.into_iter().map(|row| row.task_id).collect();
    let now = alondra_core::now_millis();
    let mut out = BTreeMap::new();
    for task in state.tasks.values().filter(|task| !task.over() && !task.archived) {
        let scheduled = state.schedule.runs.values().any(|run| run.task_id.as_ref() == Some(&task.id));
        let auto = autos.iter().find(|row| row.task_id == task.id);
        let closed = task.released.as_ref().map(|node| node.relaunch);
        let relaunching = closed == Some(Relaunch::ByItself);
        let moving = store.deferred_move(&task.id)?.is_some_and(|change| awaits_its_start(state, &task.id, change.plan.source.instance.as_str()));
        let start = match (retries.get(&task.id).filter(|(_, at)| *at > now), auto.map(|row| (row.state, row.reason))) {
            (Some((attempt, at)), _) => Start::Retry { attempt: *attempt, at: *at },
            _ if moving => Start::Launching,
            (None, Some((AutoLaunchState::Blocked, Some(AutoLaunchReason::UsageExhausted)))) => Start::Ready,
            (None, Some((AutoLaunchState::Blocked, _))) => Start::Blocked,
            (None, Some((AutoLaunchState::Launching, _))) => Start::Launching,
            (None, Some((AutoLaunchState::Launched, _))) if relaunching => Start::Ready,
            (None, Some((AutoLaunchState::Launched, _))) => Start::Launched,
            (None, None) if domain.live().is_launching(&task.id.0) || queued.contains(&task.id) => Start::Launching,
            (None, None) if !relaunching && store.task_was_launched(&task.id)? => Start::Launched,
            (None, None) => Start::Ready,
        };
        let node = match task.agent_id.as_ref().and_then(|id| state.agents.get(id)) {
            Some(agent) if agent.phase.live() => crate::domain_transport::stopped_without_delivering(domain, state, &agent.id,
                |task| store.stop_blocks(task).ok().flatten()).map_or(NodeFact::Alive, |sent_back| NodeFact::Stopped { sent_back }),
            Some(_) | None => NodeFact::Gone,
        };
        out.insert(task.id.clone(), StartFacts {
            planned: scheduled || planned.contains_key(&task.id),
            start,
            node,
            held: task.paused_in_queue.is_some(),
            closed: closed == Some(Relaunch::AskUser),
        });
    }
    Ok(out)
}

/// Whether a move whose start was deferred has yet to start the task on its new account: the task
/// has no execution and none was admitted since the one the move took it from.
fn awaits_its_start(state: &DomainState, task: &TaskId, source: &str) -> bool {
    let idle = state.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.execution().is_none());
    let last = state.lifecycle_journal.get(task).and_then(|journal| journal.iter().rev().find_map(|record| match record {
        LifecycleRecord::Admitted { execution: Some(execution), .. } => Some(execution.instance.as_str()),
        _ => None,
    }));
    idle && last == Some(source)
}
