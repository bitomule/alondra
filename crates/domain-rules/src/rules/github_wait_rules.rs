//! The wait of a task for GitHub, whose rate limit held back its final delivery.
use super::*;
use alondra_domain_model::github_wait::GithubWait;

/// A delivery held back again before GitHub answered goes on with the wait it already had.
pub(crate) fn record_wait(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, delivery: &InteractionId) -> Result<()> {
    system(actor)?;
    id(&delivery.0)?;
    let task = domain.task(task_id)?;
    if task.closing() || task.ending.is_some() {
        return fail("task_not_active", &format!("Task {task_id} has ended or is closing"));
    }
    let since = task.github_wait.as_ref().map_or(domain.revision + 1, |wait| wait.since);
    domain.tasks.get_mut(task_id).expect("found above").github_wait = Some(GithubWait { delivery: delivery.clone(), since });
    Ok(())
}

/// Ends the wait and tells the node to present its result again, in one step.
pub(crate) fn end_wait(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    let Some(wait) = domain.tasks.get_mut(task_id).expect("found above").github_wait.take() else { return Ok(()) };
    let held = domain.held_cards(task_id, lifecycles)?;
    domain.decide(lifecycles, task_id, LifecycleRecord::Told { input: wait.over_input(task_id), text: Some(wait.over_text()), answers: None })?;
    domain.retire_let_go(task_id, held, lifecycles)
}

/// Drops the wait of a task that ended or is closing, and of one with no pull request left whose
/// read could end it: its node, if it rests on that wait, is woken as for any wait that lapsed.
pub(crate) fn drop_waits_nothing_ends(domain: &mut DomainState) {
    let over: Vec<TaskId> = domain.tasks.values().filter(|task| task.github_wait.is_some())
        .filter(|task| task.closing() || task.ending.is_some() || domain.task_prs(task).next().is_none())
        .map(|task| task.id.clone()).collect();
    for id in over {
        domain.tasks.get_mut(&id).expect("listed above").github_wait = None;
    }
}
