//! A command that answers Ok changed something, and says what. One that would change nothing is
//! refused with `no_effect`, so a caller never reads a confirmation that nothing backs. A repeated
//! command (same command id) is answered by the store with its first outcome before it gets here.
use super::*;

/// The refusal of `command`, which left the state as it was.
pub(crate) fn no_effect(domain: &DomainState, command: &Command) -> DomainError {
    DomainError::new("no_effect", format!(
        "{} changed nothing: {} Nothing was recorded.", command_name(command), why_unchanged(domain, command)))
}
pub(crate) fn why_unchanged(domain: &DomainState, command: &Command) -> String {
    let state = |task: &TaskId| domain.tasks.get(task).map_or_else(String::new, |t| state_words(t.state));
    match command {
        Command::StartTask { task_id } => format!("task {task_id} is already started ({}).", state(task_id)),
        Command::AssignTask { task_id, agent_id, .. } => format!("task {task_id} is already assigned to {agent_id}."),
        Command::CancelTask { task_id, .. } | Command::ReopenTask { task_id } => format!("task {task_id} is already {}.", state(task_id)),
        Command::RegisterPr { pr_id, task_id, .. } => format!("PR {pr_id} is already registered to task {task_id} at this head and base."),
        Command::RecordVerdict { presentation_id, .. } =>
            format!("the verdict on delivery {presentation_id} is already recorded; a new verdict counts once the task delivers again."),
        Command::MarkRead { interaction_id } => format!("card {interaction_id} is already read."),
        Command::Withdraw { interaction_id } => format!("card {interaction_id} is already withdrawn or settled."),
        Command::CloseRequest { request_id, .. } => format!("request {request_id} is already closed this way."),
        Command::WaitForTasks { task_id, .. } => format!("task {task_id} already has those tasks in its dependencies. If one is still open, end your turn: Alondra tells you when that wait is over."),
        Command::RunCommands { task_id, interaction_id, .. } | Command::RunSpecs { task_id, interaction_id, .. } =>
            format!("call {interaction_id} of task {task_id} already started its commands; Alondra tells you once, when they all end."),
        Command::RecordCommandStarted { run, index, .. } | Command::RecordCommandEnded { run, index, .. } =>
            format!("command {index} of call {run} already has that recorded."),
        Command::SetDependencies { task_id, .. } | Command::SetRelations { task_id, .. } => format!("task {task_id} already has those dependencies."),
        Command::RetitleTask { task_id, .. } => format!("task {task_id} already has this title."),
        Command::TitleRequest { request_id, .. } => format!("request {request_id} already has this title."),
        _ => "everything it asks for is already so.".into(),
    }
}
/// What a command changed, in the words a caller reads instead of a bare "Recorded".
pub(crate) fn describe_effect(domain: &DomainState, next: &DomainState, touched: &BTreeSet<TaskId>) -> Vec<String> {
    let mut lines = vec![];
    // Only what the command wrote can read differently: the requests and cards it changed, and the
    // final deliveries of the tasks it touched, whose being open follows their task.
    let requests = next.requests.changes_from(&domain.requests).changed;
    for id in requests.iter().copied().filter(|id| !domain.requests.contains_key(*id)) {
        lines.push(format!("Request {id} created."));
    }
    for id in requests {
        if next.requests[id].closed && domain.requests.get(id).is_some_and(|before| !before.closed) {
            lines.push(format!("Request {id} closed."));
        }
    }
    for id in touched {
        let after = &next.tasks[id];
        match domain.tasks.get(id) {
            None => lines.push(format!("Task {id} created, {}.", state_words(after.state))),
            Some(before) if before.state != after.state =>
                lines.push(format!("Task {id} went from {} to {}.", state_words(before.state), state_words(after.state))),
            Some(_) => {}
        }
    }
    let mut cards: BTreeSet<&InteractionId> = next.interactions.changes_from(&domain.interactions).changed.into_iter().collect();
    for id in touched {
        let finals = [domain.tasks.get(id), next.tasks.get(id)].into_iter().flatten().filter_map(|t| t.final_presentation.as_ref());
        cards.extend(finals.filter(|card| next.interactions.contains_key(*card)));
    }
    for (id, card) in cards.into_iter().map(|id| (id, &next.interactions[id])) {
        match domain.interactions.get(id) {
            None => lines.push(format!("Card {id} created{}.", if next.open(card) { "" } else { " and already settled" })),
            Some(before) if domain.open(before) && !next.open(card) => lines.push(format!("Card {id} settled.")),
            Some(_) => {}
        }
    }
    for id in next.pull_requests.keys().filter(|id| !domain.pull_requests.contains_key(*id)) {
        lines.push(format!("PR {id} registered."));
    }
    for id in touched {
        let (Some(before), after) = (domain.tasks.get(id), &next.tasks[id]) else { continue };
        let closing = |t: &Task| matches!(t.open_pr, Some(OpenPrPending::Close { .. })) && t.ending == Some(TaskEnding::Cancelling);
        if closing(after) && !closing(before) {
            lines.push(format!("Task {id} is cancelled; Alondra closes its {} on GitHub.", pull_requests(next, after)));
        }
    }
    if lines.is_empty() {
        let tasks: Vec<String> = touched.iter().map(|id| id.0.clone()).collect();
        lines.push(if tasks.is_empty() { "The state changed.".to_owned() } else { format!("Task {} updated.", tasks.join(", ")) });
    }
    lines
}
/// The open pull requests of `task`, as a reader names them: "pull request example/repo#7".
fn pull_requests(state: &DomainState, task: &Task) -> String {
    let names: Vec<String> = state.open_prs(task).map(|pr| format!("{}#{}", pr.repository, pr.number)).collect();
    match names.as_slice() {
        [one] => format!("pull request {one}"),
        many => format!("pull requests {}", many.join(", ")),
    }
}
/// What a command the domain only authorizes does outside it: the daemon runs it once the domain
/// accepts, so the state stays as it was and the caller still reads what happens.
pub(crate) fn effect_outside_the_domain(command: &Command) -> Option<&'static str> {
    match command {
        Command::ChangeAccounts { change: alondra_core::accounts::AccountChange::Connect, .. } => Some("Alondra connects the provider on this Mac."),
        Command::ChangeAccounts { change: alondra_core::accounts::AccountChange::Add { .. }, .. } => Some("Alondra adds the account and opens its sign-in."),
        Command::ReportFailure { .. } => Some("Alondra prepares the crash report of the task's last failure."),
        _ => None,
    }
}
/// Whether `actor` reads the answer as a confirmation, so an unchanged state is refused. Users,
/// the orchestrator and nodes do. Alondra's own commands are observations and sweeps: they report
/// what it saw (a worktree, an account check, a host's facts) and may find the state already so;
/// several share one transaction, and the daemon reads `changed` instead of a confirmation.
pub(crate) fn answers_with_its_effect(actor: &Actor) -> bool {
    !matches!(actor, Actor::System)
}
pub(crate) fn state_words(state: TaskState) -> String {
    serde_json::to_value(state).ok().and_then(|value| value.as_str().map(|s| s.replace('_', " "))).unwrap_or_default()
}
