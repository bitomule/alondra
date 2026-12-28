// implements: host-state
//! What happens when a node's session ends for good: the user stopped or deleted it, or Alondra
//! replaced or closed it. Its open tasks go back to not started with no node, and the node closes.
use crate::live::LiveOf as _;
use crate::live::Relaunch;
use alondra_engine_ports::Runtime;
use alondra_domain_model::{AgentId, Command, CommandEnvelope, NodeEvent, TaskId, PROTOCOL_VERSION};

/// Whether the user stopped, killed or deleted the session in Claude agents, with Claude Code's home
/// at `claude_home`: its job file says `stopped`, or the job folder Alondra last saw is gone. A
/// session whose job was never seen is not known to be closed.
pub(crate) fn session_ended_in(domain: &dyn Runtime, claude_home: &std::path::Path, session: &str) -> bool {
    let known = crate::reports(domain).session(domain, session).and_then(|reported| reported.job_dir);
    let Some(dir) = known.or_else(|| crate::job_state::locate(claude_home, session)) else { return false };
    !dir.exists() || crate::job_state::read_in(&dir, session).is_some_and(|job| job.phase == crate::job_state::Phase::Stopped)
}

pub(crate) fn has_open_task(domain: &dyn Runtime, session: &str) -> bool {
    open_task(&domain.state(), session)
}

fn open_task(state: &alondra_domain_model::DomainState, session: &str) -> bool {
    let agent = AgentId(session.to_owned());
    state.agents.contains_key(&agent) && state.tasks.values().any(|task| task.agent_id.as_ref() == Some(&agent) && !task.over() && !task.archived && task.wrap_up.asked_at.is_none())
}

/// The user closed the session: the node closes, is not brought back, and the tasks it had
/// open go back to not started with no node, for the user to relaunch. What a relaunch needs of
/// the node is kept.
pub fn user_closed(domain: &dyn Runtime, session: &str) -> anyhow::Result<()> {
    let cwd = crate::reports(domain).session(domain, session).and_then(|reported| reported.cwd);
    take_out(domain, session, "node closed by the user", cwd, Relaunch::AskUser)?;
    Ok(())
}

/// `user_closed` for a session that ends for `reason`; a relaunch of its tasks starts in `cwd`,
/// by whoever `relaunch` names. The tasks it frees.
pub fn take_out(domain: &dyn Runtime, session: &str, reason: &str, cwd: Option<String>, relaunch: Relaunch) -> anyhow::Result<Vec<TaskId>> {
    let agent = AgentId(session.to_owned());
    let state = domain.state();
    let released: Vec<_> = state.tasks.values()
        .filter(|task| task.agent_id.as_ref() == Some(&agent) && !task.over() && !task.archived && task.final_presentation.is_none())
        .map(|task| task.id.clone())
        .collect();
    let mut freed = vec![];
    for task_id in released {
        let state = domain.state();
        let envelope = CommandEnvelope {
            protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: format!("release-{}-{}", task_id.0, alondra_foundation::random_hex(8)).into(),
            expected_revision: state.revision, command: Command::ReleaseTask { task_id: task_id.clone(), reason: reason.into(), relaunch, cwd: cwd.clone() },
        };
        match domain.execute_as_system(envelope) {
            Ok(_) => freed.push(task_id),
            Err(failure) => log!("could not free {task_id} after its node was closed: {failure:?}"),
        }
    }
    crate::domain_agent_lifecycle::node_event(domain, &agent, NodeEvent::SessionClosed).map_err(|failure| anyhow::anyhow!("{failure}"))?;
    crate::domain_transport::session_ended(domain, &agent)?;
    domain.live().mark_closed(session);
    domain.live().apply(&alondra_core::Event::NodeRemoved { session_id: session.to_owned() });
    domain.forget_ended_session(session)?;
    Ok(freed)
}
