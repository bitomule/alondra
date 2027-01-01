//! Creating and assigning tasks, their priority, dependencies, waits and queue.
use super::*;

pub(crate) fn no_cancelled_dependency(domain: &DomainState, dependencies: &BTreeSet<TaskId>) -> Result<()> {
    match dependencies.iter().find(|d| domain.tasks.get(*d).is_some_and(Task::cancelled)) {
        Some(cancelled) => refuse("invalid_input", "dependencies", &format!(
            "Task {cancelled} is cancelled, so a task that waits for it would never start: leave it out, wait for the task that replaces it, or reopen it")),
        None => Ok(()),
    }
}

pub(crate) fn busy_with<'a>(domain: &'a DomainState, agent: &AgentId, except: &TaskId) -> Option<&'a Task> {
    domain.tasks.values().find(|t| &t.id != except && t.agent_id.as_ref() == Some(agent) && !t.over())
}

/// A node works on one Task for its whole life: the other Task, open or not, it holds or held.
pub(crate) fn used_by_other(domain: &DomainState, agent: &AgentId, except: &TaskId) -> Result<()> {
    match domain.tasks.values().find(|t| &t.id != except && t.agent_id.as_ref() == Some(agent)) {
        Some(other) => fail("agent_used", &format!(
            "Node {} already worked on task “{}”, and a node works on one task only: launch a new node for this task with launch.",
            domain.agents.get(agent).map_or(agent.0.as_str(), |a| a.name.as_str()), other.title)),
        None => Ok(()),
    }
}

pub(crate) fn free(domain: &DomainState, agent: &AgentId, task: &TaskId) -> Result<()> {
    match busy_with(domain, agent, task) {
        Some(other) => fail("agent_busy", &format!("Agent {} already works on Task {}: launch a new node for this Task", agent.0, other.id.0)),
        None => Ok(()),
    }
}

pub(crate) fn task_editor(domain: &DomainState, actor: &Actor, task: &TaskId) -> Result<()> {
    domain.active(task)?;
    if matches!(actor, Actor::Agent { .. }) {
        domain.assigned(actor, task)?;
    } else {
        domain.manager(actor)?;
    }
    Ok(())
}

/// The Tasks a node's work after its merge waits on, from the Tasks or pull requests it named.
pub(crate) fn wait_targets(domain: &DomainState, task: &TaskId, targets: &[WaitTarget], with_reason: bool) -> Result<BTreeSet<TaskId>> {
    if targets.is_empty() {
        return Ok(BTreeSet::new());
    }
    if !with_reason {
        return refuse("invalid_input", "reason",
            "waits_for needs reason: say in one line what you will do once what you wait for lands");
    }
    if domain.merged_pr(domain.task(task)?).is_none() {
        return refuse("invalid_input", "waits_for",
            "waits_for is for work after your pull request merged; before that, declare wait_for_tasks with the other task id");
    }
    let mut waited = BTreeSet::new();
    for target in targets {
        let other = match target {
            WaitTarget::Task { task_id } => match domain.tasks.get(task_id) {
                Some(t) => t,
                None => return refuse("invalid_input", "waits_for",
                    &format!("No Alondra task is called {task_id}: name the task by its id, or its pull request by repository and number")),
            },
            WaitTarget::PullRequest { repository, number } => {
                let pr = domain.pull_requests.values().find(|pr| pr.is_tracked() && !pr.identity.is_unresolvable() && pr.number == *number
                    && (pr.repository.eq_ignore_ascii_case(repository) || pr.aliases.iter().any(|alias| alias.eq_ignore_ascii_case(repository))));
                match pr.and_then(|pr| domain.tasks.get(&pr.task_id)) {
                    Some(t) => t,
                    None => return refuse("invalid_input", "waits_for", &format!(
                        "No Alondra task registered {repository}#{number}, so Alondra cannot see when it lands: ask the orchestrator for a task that delivers it, then wait on that task")),
                }
            }
        };
        if other.id == *task {
            return refuse("invalid_input", "waits_for", "Your task cannot wait on itself: name the other task or its pull request");
        }
        if other.cancelled() {
            return refuse("invalid_input", "waits_for",
                &format!("“{}” was cancelled, so it never lands: ask the orchestrator what replaces it", other.title));
        }
        if domain.landed(other) {
            return refuse("invalid_input", "waits_for",
                &format!("“{}” has already landed: go on with your work without waiting for it", other.title));
        }
        waited.insert(other.id.clone());
    }
    Ok(waited)
}

pub(crate) fn task_wait_result(domain: &DomainState, task: &Task) -> Landed {
    Landed {
        title: task.title.clone(),
        cancelled: task.cancelled(),
        result: task.final_presentation.as_ref().and_then(|p| domain.interactions.get(p)).map(|p| result_excerpt(&p.body).text),
        merged_pr: domain.merged_pr(task).map(|pr| format!("https://{}/{}/pull/{}", pr.host, pr.repository, pr.number)),
        reason: None,
        told: false,
    }
}

/// Each Task `t` depends on, with what it left: its final result and its merged PR, and the
/// cancelled ones Alondra took out of its waits since its node was last told.
pub(crate) fn landed_dependencies(domain: &DomainState, t: &Task) -> Vec<Landed> {
    t.dependencies.iter()
        .filter_map(|id| t.ended_task_waits.get(id).cloned().or_else(|| domain.tasks.get(id).map(|dep| task_wait_result(domain, dep))))
        .chain(untold_waits(t).cloned())
        .collect()
}

/// Moves one phase of an approved plan to a new Task: the points leave the Task that held
/// them, so each point of the plan stays with exactly one Task. A task whose every point is
/// taken (a design-only task whose plan is built elsewhere) is left with none, so nothing it owes blocks its delivery.
pub(crate) fn take_plan_items(domain: &mut DomainState, task_id: &TaskId, request_id: &RequestId, taken: &PlanItems) -> Result<()> {
    let source = domain.tasks.get(&taken.from_task).filter(|t| t.request_id == *request_id);
    let Some(source) = source else {
        return refuse("invalid_input", "plan_items.from_task", "plan_items takes points from a task of this same request");
    };
    if matches!(source.state, TaskState::AwaitingBlocker | TaskState::ForYourReview | TaskState::Closing | TaskState::Done | TaskState::Cancelled) {
        return refuse("plan_items_unavailable", "plan_items.from_task",
            "that task has already delivered or closed, so its points are no longer free to take: create a new request for the work left");
    }
    let Some(held) = domain.checklists.get(&taken.from_task) else {
        return refuse("invalid_input", "plan_items.from_task", "that task has no approved plan to take points from");
    };
    let wanted: BTreeSet<&str> = taken.items.iter().map(String::as_str).collect();
    if wanted.is_empty() || wanted.len() != taken.items.len() || wanted.iter().any(|id| !held.items.iter().any(|item| item.id == *id)) {
        return refuse("plan_items_unknown", "plan_items.items",
            "name each point once, by its number in the approved plan, among the points that task still holds");
    }
    let (moved, kept): (Vec<_>, Vec<_>) = held.items.iter().cloned().partition(|item| wanted.contains(item.id.as_str()));
    let plan = held.plan.clone();
    domain.checklists.insert(taken.from_task.clone(), Checklist { plan: plan.clone(), items: kept });
    domain.checklists.insert(task_id.clone(), Checklist { plan, items: moved });
    Ok(())
}

pub(crate) fn ready_to_start(domain: &DomainState, t: &Task) -> Result<()> {
    domain.waits_are_over(t)?;
    domain.stack_ready(t)
}

pub(crate) fn plan_waits(domain: &DomainState, task: &TaskId) -> Result<()> {
    let waited = domain.waited_tasks(task);
    if waited.is_empty() {
        return Ok(());
    }
    refuse("task_waiting", "option_id", &plan_while_waiting_notice(&waited))
        .map_err(|error| error.because(Refusal::WaitsForTask { title: waited.join(", ") }))
}

pub(crate) fn create_task(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, request_id: &RequestId, title: &String, agent_id: &Option<AgentId>,
    review_prs: &bool, dependencies: &BTreeSet<TaskId>, stack: &Option<StackDependency>, launch: &Option<LaunchPlan>, plan_items: &Option<PlanItems>,
    continues: &Option<TaskId>, priority: &TaskPriority, created: &mut Vec<String>, lifecycles: &mut Lifecycles) -> Result<()> {
    domain.fence(actor)?;
    if !matches!(actor, Actor::Orchestrator { .. }) {
        return fail("forbidden", "Only the orchestrator creates Tasks: the user asks for work with a Request, which the orchestrator splits into Tasks");
    }
    id(&task_id.0)?;
    nonempty(title)?;
    match launch.as_ref().map(LaunchPlan::missing) {
        None => return refuse("launch_plan_required", "launch",
            "every Task is created with its launch plan: pass launch with at least name and cwd (and, with auto effort, model and reason), so Alondra starts it by itself when there is room and what it depends on is done"),
        Some(Some(field)) => return refuse("launch_plan_required", field, "a launch plan needs a name and a folder to start the node in"),
        Some(None) => {}
    }
    if domain.tasks.contains_key(task_id) {
        return fail("invalid_input", "Task already exists");
    };
    no_cancelled_dependency(domain, dependencies)?;
    let Some(request) = domain.requests.get(request_id).filter(|r| !r.closed) else {
        return fail("not_found", "Open Request required");
    };
    if request.title.is_none() && domain.tasks.values().any(|task| task.request_id == *request_id) {
        return refuse(
            "request_title_required",
            "request.title",
            "Name the Request with title_request (a few words, in the user's language, never the prompt) before adding a second Task",
        );
    }
    if continues.is_none() && plan_items.is_none() && !may_add_task(domain, request_id) {
        return refuse("request_has_tasks", "request_id",
            "this Request already has Tasks from an earlier batch: fold what is new into the Task that covers it (send it to that Task's node), or create a new Request for separate work");
    }
    if let Some(original) = continues {
        continuation_refusal(domain, original, request_id, plan_items.is_some())?;
    }
    if agent_id
        .as_ref()
        .is_some_and(|a| !domain.agents.contains_key(a))
    {
        return fail("not_found", "Agent missing");
    };
    if let Some(agent) = agent_id {
        free(domain, agent, task_id)?;
        if matches!(actor, Actor::Orchestrator { .. }) {
            used_by_other(domain, agent, task_id)?;
        }
    }
    domain.tasks.insert(
        task_id.clone(),
        Task {
            id: task_id.clone(),
            request_id: request_id.clone(),
            agent_id: agent_id.clone(),
            title: title.clone(),
            state: TaskState::NotStarted,
            revision: domain.revision + 1,
            created_revision: domain.revision + 1,
            started: false,
            review_prs: *review_prs,
            final_presentation: None, pending_user_inputs: Default::default(),
            pr_id: None,
            later_prs: vec![],
            opened_prs: BTreeSet::new(),
            dependencies: dependencies.clone(),
            stack: stack.clone(),
            documents: BTreeMap::new(),
            archived: false,
            model: None,
            ended_task_waits: Default::default(), command_runs: Default::default(), github_wait: None, delivered_dependencies: Default::default(), blocks: Default::default(), verdict: None, review_rounds: 0, wrap_up: WrapUp::default(), priority: *priority, paused_in_queue: None, running_reason: None, turn_held: None, slot_since: None, slot: Default::default(), host_failures: Default::default(), node_tools: None, ending: None, stalls: 0, stall_closing: None, open_pr: None, released: None, stages: Default::default(), specs: Default::default(), validation: Default::default(), continues: continues.clone(), worktrees: Default::default(), provider: Default::default(), selection: None, pending_selection: None, move_refused: None, fresh_session: None, native_retries: None, cancelled_new_session: None, account: None, allowed: Default::default(), project: launch.as_ref().and_then(|launch| launch.project.clone()),
        },
    );
    domain.dependency_graph()?;
    if let Some(original) = continues {
        take_over(domain, task_id, original);
    } else if let Some(taken) = plan_items {
        take_plan_items(domain, task_id, request_id, taken)?;
    } else if let Some(approved) = domain.request_plans.get(request_id) {
        if domain.checklists.values().any(|c| c.plan == approved.presentation_id) {
            return refuse("approved_plan_has_task", "plan_items",
                "this request's approved plan already has a task: name with plan_items the points of that plan this task takes from the task that holds them, or create a new request for work the plan does not cover");
        }
        let plan = &domain.interactions[&approved.presentation_id];
        let checklist = Checklist { plan: approved.presentation_id.clone(), items: checklist_items(plan.card.plan.as_deref().unwrap_or_default()) };
        domain.checklists.insert(task_id.clone(), checklist);
    }
    domain.plan_lifecycle(lifecycles, task_id)?;
    if let Some(agent) = agent_id {
        domain.decide(lifecycles, task_id, LifecycleRecord::Admitted { node: agent.clone(), execution: None })?;
    }
    created.push(task_id.0.clone());
    Ok(())
}

pub(crate) fn assign_task(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, agent_id: &AgentId, model: &Option<TaskModel>, lifecycles: &mut Lifecycles) -> Result<()> {
    domain.not_continued(task_id)?;
    not_held_for_plan_review(domain, task_id)?;
    domain.not_ending(task_id)?;
    if matches!(actor, Actor::System) {
        let t = domain.task(task_id)?;
        if t.state != TaskState::NotStarted || t.started || t.agent_id.is_some() {
            return fail("conflict", "Task already has a node");
        }
    } else {
        domain.manager(actor)?;
    }
    domain.active(task_id)?;
    if domain.schedule.runs.values().any(|run| run.task_id.as_ref() == Some(task_id)
        && run.launch.as_ref().is_some_and(|launch| matches!(launch.state,
            ScheduleLaunchState::Pending | ScheduleLaunchState::Dispatching))) {
        return fail("conflict", "Scheduled Task launch is pending or dispatching");
    }
    if !domain.agents.contains_key(agent_id) {
        return fail("not_found", "Agent missing");
    };
    if domain.task(task_id)?.agent_id.as_ref() != Some(agent_id) {
        if matches!(actor, Actor::Orchestrator { .. } | Actor::System) {
            used_by_other(domain, agent_id, task_id)?;
        }
        free(domain, agent_id, task_id)?;
        domain.invalidate(task_id);
        domain.admit_node(task_id, agent_id, lifecycles)?;
    }
    if model.is_some() {
        domain.tasks.get_mut(task_id).unwrap().model = model.clone();
    }
    Ok(())
}

pub(crate) fn retitle_task(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, title: &String) -> Result<()> {
    domain.manager(actor)?;
    nonempty(title)?;
    domain.task(task_id)?;
    domain.tasks.get_mut(task_id).unwrap().title = title.clone();
    Ok(())
}

pub(crate) fn wait_for_tasks(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, tasks: &BTreeSet<TaskId>) -> Result<()> {
    let task = domain.assigned(actor, task_id)?;
    domain.not_ending(task_id)?;
    if let Some(presentation) = task.final_presentation.as_ref().and_then(|id| domain.interactions.get(id))
        && domain.handed_back(presentation).is_none() {
        return refuse("conflict", "task_id", "Your final result is still under review: withdraw it before declaring a task wait");
    }
    if tasks.is_empty() {
        return refuse("invalid_input", "tasks", "Name at least one task to wait for");
    }
    for other in tasks {
        id(&other.0)?;
        domain.task(other)?;
        if other == task_id {
            return refuse("dependency_cycle", "tasks", "A task cannot wait for itself");
        }
    }
    let mut ended = vec![];
    let mut waited = vec![];
    for other in tasks {
        let task = domain.task(other)?;
        if task.cancelled() || domain.landed(task) {
            ended.push((other.clone(), Landed { told: true, ..task_wait_result(domain, task) }));
        }
        if !task.cancelled() {
            waited.push(other.clone());
        }
    }
    let task = domain.tasks.get_mut(task_id).unwrap();
    for other in &waited {
        task.ended_task_waits.remove(other);
    }
    task.dependencies.extend(waited);
    task.ended_task_waits.extend(ended);
    domain.dependency_graph()?;
    Ok(())
}

pub(crate) fn set_dependencies(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, dependencies: &BTreeSet<TaskId>, stack: &Option<StackDependency>) -> Result<()> {
    domain.manager(actor)?;
    domain.active(task_id)?;
    if domain.schedule.runs.values().any(|run| run.task_id.as_ref() == Some(task_id)
        && run.launch.as_ref().is_some_and(|launch| matches!(launch.state,
            ScheduleLaunchState::Pending | ScheduleLaunchState::Dispatching))) {
        return fail("conflict", "Scheduled Task launch is pending or dispatching");
    }
    no_cancelled_dependency(domain, dependencies)?;
    if domain.task(task_id)?.stack != *stack {
        domain.invalidate(task_id);
    }
    let t = domain.tasks.get_mut(task_id).unwrap();
    t.dependencies = dependencies.clone();
    t.stack = stack.clone();
    domain.dependency_graph()?;
    Ok(())
}

pub(crate) fn set_relations(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, delivered_dependencies: &BTreeSet<TaskId>, blocks: &BTreeSet<TaskId>) -> Result<()> {
    domain.manager(actor)?;
    domain.active(task_id)?;
    for other in delivered_dependencies.iter().chain(blocks) {
        if domain.task(other)?.state == TaskState::Cancelled {
            return refuse("invalid_input", "relations", "A cancelled task cannot be related: reopen it or leave it out");
        }
    }
    for blocked in blocks {
        let over = domain.task(blocked)?;
        if over.over() || domain.finished(over) {
            return refuse(
                "invalid_input",
                "blocks",
                &format!("Task {blocked} is already over, so there is nothing to block or review: leave it out"),
            );
        }
    }
    if !blocks.is_empty() && domain.task(task_id)?.pr_id.is_some() {
        return refuse(
            "invalid_input",
            "blocks",
            "A task with a registered pull request cannot block others: a reviewer delivers a verdict, not a pull request",
        );
    }
    let reviewed = blocks.iter().filter_map(|blocked| domain.tasks.get(blocked)).map(|blocked| blocked.priority).min();
    let t = domain.tasks.get_mut(task_id).unwrap();
    t.delivered_dependencies = delivered_dependencies.clone();
    t.blocks = blocks.clone();
    if let Some(priority) = reviewed {
        t.priority = priority;
    }
    domain.dependency_graph()?;
    Ok(())
}

pub(crate) fn set_priority(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, priority: &TaskPriority) -> Result<()> {
    domain.manager(actor)?;
    domain.active(task_id)?;
    let reviewers: Vec<TaskId> = domain.tasks.values()
        .filter(|other| other.blocks.contains(task_id) && !other.over())
        .map(|other| other.id.clone()).collect();
    if std::iter::once(task_id).chain(&reviewers).all(|id| domain.tasks[id].priority == *priority) {
        return fail("unchanged", &format!("Task {} is already {} priority: nothing changed", task_id.0, format!("{priority:?}").to_lowercase()));
    }
    for id in std::iter::once(task_id).chain(&reviewers) {
        domain.tasks.get_mut(id).unwrap().priority = *priority;
    }
    Ok(())
}

pub(crate) fn pause_queued_task(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, at: &Millis) -> Result<()> {
    if !matches!(actor, Actor::System) {
        domain.manager(actor)?;
    }
    domain.active(task_id)?;
    let t = domain.task(task_id)?;
    if t.agent_id.is_some() {
        return fail("conflict", "This task already has a node: pause its node instead");
    }
    if t.paused_in_queue.is_some() {
        return fail("unchanged", "This task is already paused");
    }
    domain.tasks.get_mut(task_id).unwrap().paused_in_queue = Some(*at);
    Ok(())
}

pub(crate) fn stamp_queued(domain: &mut DomainState, actor: &Actor, task_ids: &BTreeSet<TaskId>, at: &Millis) -> Result<()> {
    system(actor)?;
    for id in task_ids {
        domain.task(id)?;
    }
    for id in task_ids {
        if let Some(task) = domain.tasks.get_mut(id) {
            task.slot.stamp(*at);
        }
    }
    Ok(())
}

pub(crate) fn import_queue_times(domain: &mut DomainState, actor: &Actor, since: &BTreeMap<TaskId, Millis>) -> Result<()> {
    system(actor)?;
    for id in since.keys() {
        domain.task(id)?;
    }
    domain.settle_slots(domain.revision + 1);
    for (id, at) in since {
        if let Some(task) = domain.tasks.get_mut(id) {
            task.slot.import(*at);
        }
    }
    Ok(())
}

pub(crate) fn resume_queued_task(domain: &mut DomainState, actor: &Actor, task_id: &TaskId) -> Result<()> {
    if !matches!(actor, Actor::System) {
        domain.manager(actor)?;
    }
    if domain.task(task_id)?.paused_in_queue.is_none() {
        return fail("conflict", "This node or task is not paused");
    }
    domain.tasks.get_mut(task_id).unwrap().paused_in_queue = None;
    Ok(())
}

pub(crate) fn start_task(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, lifecycles: &mut Lifecycles) -> Result<()> {
    domain.not_continued(task_id)?;
    task_editor(domain, actor, task_id)?;
    domain.not_ending(task_id)?;
    let t = domain.task(task_id)?;
    if t.agent_id.is_none() {
        return fail("not_assigned", "Task requires an Agent");
    };
    not_held_for_plan_review(domain, task_id)?;
    let t = domain.task(task_id)?;
    ready_to_start(domain, t)?;
    domain.node_has_run(task_id, lifecycles)?;
    Ok(())
}

pub(crate) fn archive_task(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, archived: &bool) -> Result<()> {
    domain.archive_guard(actor, task_id, *archived)?;
    domain.tasks.get_mut(task_id).unwrap().archived = *archived;
    Ok(())
}

pub(crate) fn revoke_task_grant(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, card: &InteractionId) -> Result<()> {
    domain.revoke_grant_guard(actor, task_id, card)?;
    domain.tasks.get_mut(task_id).unwrap().allowed.remove(card);
    Ok(())
}

pub(crate) fn clear_completed(domain: &mut DomainState, actor: &Actor, seen: &Revision) -> Result<()> {
    let (tasks, requests) = domain.clear_guard(actor, *seen)?;
    for id in tasks {
        domain.tasks.get_mut(&id).unwrap().archived = true;
    }
    for id in requests {
        domain.requests.get_mut(&id).unwrap().cleared = true;
    }
    Ok(())
}
