//! The execution of nodes: their agents, turns and hosts.
use super::*;

/// What the user chose on a start problem card that the domain does itself: cancel the task, or
/// let it start without the cancelled task it waited for. "Try again" is the daemon's to do.
pub(crate) fn settle_start_problem(domain: &mut DomainState, actor: &Actor, card: &InteractionId, option: &str, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    let Some(i) = domain.interactions.get(card).filter(|i| i.system_card == Some(SystemCard::StartProblem) && i.author == Author::System) else { return Ok(()) };
    let Scope::Task { task_id } = i.scope.clone() else { return Ok(()) };
    let Ok(problem) = serde_json::from_str::<StartProblem>(&i.body) else { return Ok(()) };
    if domain.tasks.get(&task_id).is_none_or(Task::over) {
        return Ok(());
    }
    match (option, problem) {
        (START_CANCEL, _) => domain.close_task(actor, &task_id, effects, lifecycles)?,
        (START_RETRY, StartProblem::StageStartRefused { .. }) => retry_stage_handover(domain, &task_id),
        (START_WITHOUT, StartProblem::DependencyCancelled { dependency }) => {
            domain.invalidate(&task_id);
            let t = domain.tasks.get_mut(&task_id).unwrap();
            t.dependencies.remove(&dependency);
            t.delivered_dependencies.remove(&dependency);
            if t.stack.as_ref().is_some_and(|stack| stack.upstream_task == dependency) {
                t.stack = None;
            }
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn raise_start_problem(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, problem: &StartProblem, effects: &mut Vec<DomainEffect>,
    created: &mut Vec<String>) -> Result<()> {
    system(actor)?;
    let task = domain.task(task_id)?;
    if task.over() {
        return fail("task_not_active", "A closed Task has nothing to start");
    }
    if domain.open_start_problem(task_id).is_some() {
        return Ok(());
    }
    let title = task.title.clone();
    let n = domain.interactions.keys().filter(|i| i.0.starts_with(&format!("{START_PROBLEM_PREFIX}{}-", task_id.0))).count() + 1;
    let problem_id = InteractionId(format!("{START_PROBLEM_PREFIX}{}-{n}", task_id.0));
    let dependency = match problem {
        StartProblem::DependencyCancelled { dependency } => domain.tasks.get(dependency).map(|t| t.title.as_str()),
        _ => None,
    };
    let card = CardSpec { system: Some(SystemCard::StartProblem), ..alondra_domain_model::start_problem::card(&title, problem, dependency, alondra_core::text::Lang::En) };
    let options = alondra_domain_model::start_problem::options(problem, alondra_core::text::Lang::En);
    let recipient = match problem {
        StartProblem::PlanRefused { .. } => Recipient::Orchestrator,
        _ => Recipient::User,
    };
    domain.insert_interaction(
        actor,
        &problem_id,
        &Scope::Task { task_id: task_id.clone() },
        &recipient,
        &serde_json::to_string(problem).map_err(|e| DomainError::new("invalid_input", e.to_string()))?,
        false,
        &[],
        InteractionPayload::Question { options, answer: None },
        &card,
        Source::Problem,
    )?;
    created.push(problem_id.0.clone());
    effects.push(match recipient {
        Recipient::Orchestrator => DomainEffect::NotifyOrchestrator { interaction_id: Some(problem_id), request_id: None },
        _ => DomainEffect::NotifyUser { task_id: Some(task_id.clone()), interaction_id: problem_id },
    });
    Ok(())
}

pub(crate) fn review_waits(domain: &mut DomainState, actor: &Actor, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    set_right_unseen_merged_reviews(domain, lifecycles)?;
    review_all_merged_work(domain, effects, created, lifecycles)?;
    Ok(())
}

pub(crate) fn register_agent(domain: &mut DomainState, actor: &Actor, agent_id: &AgentId, name: &String, at: &Millis, created: &mut Vec<String>) -> Result<()> {
    system(actor)?;
    id(&agent_id.0)?;
    nonempty(name)?;
    if domain.agents.contains_key(agent_id) {
        return fail("invalid_input", "Agent instance already exists");
    };
    domain.agents.insert(
        agent_id.clone(),
        Agent {
            id: agent_id.clone(),
            name: name.clone(),
            phase: NodePhase::ThroughSdk,
            since: *at,
        },
    );
    created.push(agent_id.0.clone());
    Ok(())
}

pub(crate) fn record_last_words(domain: &mut DomainState, actor: &Actor, agent_id: &AgentId, text: &String) -> Result<()> {
    system(actor)?;
    if !domain.agents.contains_key(agent_id) {
        return fail("not_found", "Agent missing");
    }
    domain.last_words.insert(agent_id.clone(), clip(text.trim(), LAST_WORDS_MAX));
    Ok(())
}

pub(crate) fn record_turn_holds(domain: &mut DomainState, actor: &Actor, holds: &BTreeMap<TaskId, alondra_domain_model::running_reason::TurnHold>) -> Result<()> {
    system(actor)?;
    let changed: Vec<TaskId> = domain.tasks.values()
        .filter(|task| task.turn_held != holds.get(&task.id).copied()).map(|task| task.id.clone()).collect();
    for id in changed {
        domain.tasks.get_mut(&id).unwrap().turn_held = holds.get(&id).copied();
    }
    Ok(())
}

pub(crate) fn return_slots(domain: &mut DomainState, actor: &Actor, task_ids: &BTreeSet<TaskId>) -> Result<()> {
    system(actor)?;
    for id in task_ids {
        if domain.at_a_pause(domain.task(id)?) {
            domain.tasks.get_mut(id).unwrap().slot_since = None;
        }
    }
    Ok(())
}

pub(crate) fn advance_orchestrator_generation(domain: &mut DomainState, actor: &Actor, generation: &u64) -> Result<()> {
    system(actor)?;
    if *generation <= domain.orchestrator_generation || *generation > MAX_REVISION {
        return fail("stale_generation", "Generation must advance monotonically");
    };
    domain.orchestrator_generation = *generation;
    Ok(())
}

pub(crate) fn bind_orchestrator_session(domain: &mut DomainState, actor: &Actor, session_id: &AgentId) -> Result<()> {
    system(actor)?;
    if session_id.0.trim().is_empty() {
        return fail("invalid_input", "The orchestrator's session id is empty");
    }
    domain.orchestrator_session = Some(session_id.clone());
    domain.orchestrator_batch_base = Some(domain.revision + 1);
    Ok(())
}

pub(crate) fn record_host_started(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, incarnation: &alondra_domain_model::slot::HostIncarnation) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    domain.tasks.get_mut(task_id).unwrap().slot.host_started(*incarnation);
    Ok(())
}

pub(crate) fn record_host_exited(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, incarnation: &alondra_domain_model::slot::HostIncarnation) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    domain.tasks.get_mut(task_id).unwrap().slot.host_exited(*incarnation);
    Ok(())
}

pub(crate) fn grant_slot(domain: &mut DomainState, actor: &Actor, task_id: &TaskId) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    if !domain.task(task_id)?.queued() {
        return fail("unchanged", &format!("Task {} does not wait for a slot", task_id.0));
    }
    domain.tasks.get_mut(task_id).unwrap().slot_since = Some(domain.revision + 1);
    Ok(())
}

pub(crate) fn reconcile_hosts(domain: &mut DomainState, actor: &Actor, alive: &BTreeMap<TaskId, alondra_domain_model::slot::HostIncarnation>, unknown: &BTreeSet<TaskId>) -> Result<()> {
    system(actor)?;
    for id in alive.keys().chain(unknown) {
        domain.task(id)?;
    }
    let ids: Vec<TaskId> = domain.tasks.values().filter(|t| t.slot.host().is_some() || alive.contains_key(&t.id))
        .map(|t| t.id.clone()).collect();
    for id in ids {
        domain.tasks.get_mut(&id).unwrap().slot.reconcile(alive.get(&id).copied(), unknown.contains(&id));
    }
    Ok(())
}

pub(crate) fn admit_execution(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, agent_id: &AgentId, conversation: &String, instance: &String, host: &String,
    model: &Option<TaskModel>, account: &Option<alondra_core::accounts::AccountId>, provider: &alondra_core::accounts::Provider, leaves_limit: &Option<InteractionId>,
    lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    not_held_for_plan_review(domain, task_id)?;
    domain.not_ending(task_id)?;
    domain.active(task_id)?;
    if !domain.agents.contains_key(agent_id) {
        return fail("not_found", "Agent missing");
    }
    if domain.task(task_id)?.agent_id.as_ref() != Some(agent_id) {
        domain.not_continued(task_id)?;
        used_by_other(domain, agent_id, task_id)?;
        free(domain, agent_id, task_id)?;
    }
    let task=domain.task(task_id)?;
    let previously_admitted=domain.lifecycle_journal.get(task_id).is_some_and(|records|records.iter().any(|record|matches!(record,LifecycleRecord::Admitted{execution:Some(_),..}|LifecycleRecord::ResourceAvailable)));
    let target=alondra_core::accounts::AccountKey::new(*provider,account.clone().unwrap_or_else(alondra_core::accounts::AccountId::default_account));
    let moved_here=target!=task.account_key() && task.selection.as_ref().and_then(|selection|selection.account.as_ref())==Some(&target) && task.pending_selection.is_none() && domain.lifecycle_of(task_id).is_ok_and(|lifecycle|lifecycle.execution().is_none());
    if (previously_admitted || task.started) && domain.pending_reopening(task_id).is_none()
        && target!=task.account_key() && domain.moving_to(task_id)!=Some(&target) && !moved_here{return fail("active_account_immutable","Choose an account and provider when creating a new node. This task keeps its original native session and account")}
    if let Some(card) = leaves_limit {
        let to = account.clone().unwrap_or_else(alondra_core::accounts::AccountId::default_account);
        leave_limit(domain, task_id, card, *provider, &to, lifecycles)?;
    }
    let identity = ExecutionIdentity { conversation: conversation.clone(), instance: instance.clone(), host: host.clone() };
    domain.admit_execution(task_id, agent_id, identity, lifecycles)?;
    let task = domain.tasks.get_mut(task_id).expect("admitted above");
    task.slot.execution_admitted();
    if model.is_some() {
        task.model = model.clone();
    }
    task.account = account.clone().filter(|account| !account.is_default());
    task.provider = *provider;
    if moved_here {
        task.move_refused = None;
    }
    let generation = domain.lifecycle(lifecycles, task_id)?.generation();
    record_run(domain, task_id, agent_id, generation, model.as_ref());
    domain.await_tools(task_id, generation);
    Ok(())
}

pub(crate) fn record_runtime_facts(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, generation: &u64, facts: &Vec<RuntimeObservation>,
    effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    domain.record_runtime_facts(task_id, *generation, facts, effects, lifecycles)?;
    Ok(())
}

pub(crate) fn record_turn_boundary(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, generation: &u64, turn: &String, failure: &Option<SdkApiFailure>,
    failed: &Option<String>, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    nonempty(turn)?;
    if let Some(code) = failed {
        nonempty(code)?;
    }
    domain.record_turn_boundary(task_id, *generation, turn, failure.as_ref(), failed.as_deref(), effects, lifecycles)?;
    Ok(())
}

pub(crate) fn record_native_cut(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, generation: &u64, turn: &String, cut: &NativeCut, at: &Millis,
    effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    nonempty(turn)?;
    domain.record_native_cut(task_id, *generation, turn, cut, *at, effects, lifecycles)?;
    Ok(())
}

pub(crate) fn record_claude_hold(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, generation: &u64, failure: &SdkApiFailure, effects: &mut Vec<DomainEffect>,
    lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    domain.sdk_execution(task_id, *generation, lifecycles)?;
    domain.hold_after_failure(task_id, failure, effects, lifecycles)?;
    Ok(())
}

pub(crate) fn record_dropped_input(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, generation: &u64, input: &String, text: &String,
    lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    nonempty(input)?;
    nonempty(text)?;
    domain.record_dropped_input(task_id, *generation, input, text, lifecycles)?;
    Ok(())
}

pub(crate) fn recover_stopped_tasks(domain: &mut DomainState, actor: &Actor, release: &String, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    let hosted: Vec<TaskId> = domain.tasks.values().filter(|task| task.slot.host().is_some()).map(|task| task.id.clone()).collect();
    for id in hosted {
        domain.tasks.get_mut(&id).unwrap().slot.owner_lost();
    }
    domain.recover_stopped_tasks(release, lifecycles)?;
    Ok(())
}

pub(crate) fn record_host_ended(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, generation: &u64, resumes: &bool, ended_work: &Vec<String>, by_alondra: &bool,
    end: &Option<alondra_domain_model::HostEnd>, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    domain.record_host_ended(task_id, *generation, *resumes, *by_alondra, ended_work, end.as_ref(), effects, lifecycles)?;
    if *resumes { domain.await_tools(task_id, *generation); }
    Ok(())
}

pub(crate) fn record_fresh_session(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, cause: &alondra_domain_model::FreshSessionCause) -> Result<()> {
    system(actor)?;
    domain.not_ending(task_id)?;
    domain.active(task_id)?;
    domain.may_start_anew(task_id)?;
    let task = domain.tasks.get_mut(task_id).expect("checked above");
    task.fresh_session = Some(cause.clone());
    task.cancelled_new_session = None;
    task.host_failures.starts_anew();
    Ok(())
}

pub(crate) fn record_cancelled_new_session(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, conversation: &String) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    let task = domain.tasks.get_mut(task_id).expect("checked above");
    task.host_failures.new_session_cancelled();
    task.cancelled_new_session = task.fresh_session.clone().map(|cause| alondra_domain_model::CancelledNewSession { conversation: conversation.clone(), cause });
    Ok(())
}

pub(crate) fn record_host_released(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, generation: &u64, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    domain.record_host_released(task_id, *generation, lifecycles)?;
    Ok(())
}

pub(crate) fn record_commands_stopped(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, at: &StoppedAtRecord, commands: &Vec<String>,
    lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    domain.record_commands_stopped(task_id, *at, commands, lifecycles)?;
    Ok(())
}

pub(crate) fn record_host_retaken(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, generation: &u64, end: &Option<alondra_domain_model::HostEnd>,
    effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    domain.record_host_retaken(task_id, *generation, end.as_ref(), effects, lifecycles)?;
    domain.await_tools(task_id, *generation);
    domain.validator_retaken(task_id, *generation);
    Ok(())
}

pub(crate) fn record_unapplied_evidence(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, generation: &u64, evidence: &UnappliedEvidence,
    effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    domain.record_unapplied_evidence(task_id, *generation, *evidence, effects, lifecycles)?;
    Ok(())
}

pub(crate) fn record_host_state(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, generation: &u64, state: &HostReport, handed: &Option<String>,
    effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    domain.record_host_state(task_id, *generation, state, handed.as_deref(), effects, lifecycles)?;
    Ok(())
}

pub(crate) fn record_owner_ended(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, generation: &u64, effects: &mut Vec<DomainEffect>,
    lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    domain.record_owner_ended(task_id, *generation, effects, lifecycles)?;
    Ok(())
}

pub(crate) fn record_force_unapplied(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, generation: &u64, effects: &mut Vec<DomainEffect>,
    lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    domain.record_force_unapplied(task_id, *generation, effects, lifecycles)?;
    Ok(())
}

pub(crate) fn record_provider_idle(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, generation: &u64, effects: &mut Vec<DomainEffect>,
    lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    domain.record_provider_idle(task_id, *generation, effects, lifecycles)?;
    Ok(())
}

pub(crate) fn record_doubtful_handoff(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, generation: &u64, input: &String, text: &String, resumes: &bool,
    effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    nonempty(input)?;
    nonempty(text)?;
    domain.record_doubtful_handoff(task_id, *generation, input, text, *resumes, effects, lifecycles)?;
    Ok(())
}

pub(crate) fn reconcile_recovery_cards(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    domain.reconcile_recovery_cards(task_id, lifecycles)?;
    Ok(())
}

pub(crate) fn record_host_lost(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, reason: &String, quiet: &bool, signed_out: &bool, node: &Option<AgentId>,
    cause: &Option<alondra_domain_model::HostLostCause>, release: &String, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    if node.is_some() && domain.task(task_id)?.agent_id != *node {
        return Err(DomainError::new("conflict", format!("Task {task_id} no longer runs on the node whose host was lost")));
    }
    domain.task(task_id)?;
    nonempty(reason)?;
    domain.record_host_lost(task_id, reason, *quiet, *signed_out, cause.as_ref(), release, effects, lifecycles)?;
    Ok(())
}

pub(crate) fn resend_untaken_input(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, generation: &u64, input: &String, text: &String,
    lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    nonempty(input)?;
    nonempty(text)?;
    domain.resend_untaken(task_id, *generation, input, text, lifecycles)?;
    Ok(())
}

pub(crate) fn interrupt_turn(domain: &mut DomainState, actor: &Actor, agent_id: &AgentId, lifecycles: &mut Lifecycles) -> Result<()> {
    let (task, record) = domain.interrupt_guard(actor, agent_id)?;
    domain.decide(lifecycles, &task, record)?;
    Ok(())
}

pub(crate) fn force_stop_turn(domain: &mut DomainState, actor: &Actor, agent_id: &AgentId, lifecycles: &mut Lifecycles) -> Result<()> {
    let (task, record) = domain.force_stop_guard(actor, agent_id)?;
    domain.decide(lifecycles, &task, record)?;
    Ok(())
}

pub(crate) fn record_interrupt_accepted(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, generation: &u64, turn: &String, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    nonempty(turn)?;
    domain.record_interrupt_accepted(task_id, *generation, turn, lifecycles)?;
    Ok(())
}

pub(crate) fn set_model(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, model: &String, lifecycles: &mut Lifecycles) -> Result<()> {
    let record = domain.control_guard(actor, task_id, ControlRecord::SetModel { model: model.clone() })?;
    domain.decide(lifecycles, task_id, record)?;
    Ok(())
}

pub(crate) fn set_permission_mode(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, mode: &PermissionModeRecord, lifecycles: &mut Lifecycles) -> Result<()> {
    let record = domain.control_guard(actor, task_id, ControlRecord::SetPermissionMode { mode: *mode })?;
    domain.decide(lifecycles, task_id, record)?;
    Ok(())
}

pub(crate) fn read_mcp_status(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, lifecycles: &mut Lifecycles) -> Result<()> {
    let record = domain.control_guard(actor, task_id, ControlRecord::ReadMcpStatus)?;
    domain.decide(lifecycles, task_id, record)?;
    Ok(())
}

pub(crate) fn reconnect_mcp(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, server: &String, lifecycles: &mut Lifecycles) -> Result<()> {
    let record = domain.mcp_reconnect_guard(actor, task_id, server)?;
    domain.decide(lifecycles, task_id, record)?;
    Ok(())
}

pub(crate) fn start_mcp_sign_in(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, server: &String, lifecycles: &mut Lifecycles) -> Result<()> {
    let record = domain.mcp_sign_in_guard(actor, task_id, server)?;
    domain.decide(lifecycles, task_id, record)?;
    Ok(())
}

pub(crate) fn clear_mcp_sign_in(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, server: &String, lifecycles: &mut Lifecycles) -> Result<()> {
    let record = domain.mcp_sign_out_guard(actor, task_id, server)?;
    domain.decide(lifecycles, task_id, record)?;
    Ok(())
}

pub(crate) fn record_tools_started(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, generation: &u64, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    domain.task(task_id)?;
    domain.record_tools_started(task_id, *generation, lifecycles)?;
    Ok(())
}

pub(crate) fn record_mcp_servers_command(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, generation: &u64, servers: &Vec<McpServerState>,
    lifecycles: &mut Lifecycles) -> Result<()> {
    record_mcp_servers(domain, actor, task_id, *generation, servers)?;
    mcp_reported(domain, task_id, lifecycles)?;
    Ok(())
}

pub(crate) fn tell_node(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, text: &String, from_user: &bool, answers: &Option<InteractionId>,
    effects: &mut Vec<DomainEffect>, created: &mut Vec<String>, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    nonempty(text)?;
    if *from_user && answers.is_none() && domain.is_scheduled_task(task_id) {
        return scheduled_message(domain, task_id, text, effects, created, lifecycles);
    }
    let task = domain.task(task_id)?;
    if task.state.terminal() || (*from_user && task.ending.is_some()) {
        return fail("task_not_active", &format!("Task {task_id} has ended or is closing"));
    }
    if let Some(card) = answers {
        node_answer(domain, task_id, card)?;
    }
    if (!*from_user || answers.is_some()) && domain.lifecycle(lifecycles, task_id)?.execution().is_some_and(|stamp| stamp.host().as_str() == alondra_domain::CLAUDE_BG_HOST) {
        return fail("conflict", &format!("Task {task_id} has a node that does not run through the Agent SDK"));
    }
    let held = domain.held_cards(task_id, lifecycles)?;
    // The user writing to a task whose host was lost is their «Try again», with what they wrote.
    let lost = held.iter().find(|card| *from_user && answers.is_none() && domain.interactions.get(*card).is_some_and(retakes)).cloned();
    let user_input = domain.next_input(task_id);
    if let Some(card) = lost {
        domain.settle_host_lost(&card, RETAKE, Some(text), lifecycles)?;
    } else if *from_user && answers.is_none() && domain.try_start_again(task_id, Some(text), lifecycles)? {
    } else {
        let input = domain.next_input(task_id);
        let record = LifecycleRecord::Told { input: input.clone(), text: Some(text.clone()), answers: answers.clone() };
        domain.decide(lifecycles, task_id, record)?;
    }
    if *from_user && answers.is_none() {
        awaits_answer_to_user(domain, task_id, user_input);
    }
    domain.retire_let_go(task_id, held, lifecycles)?;
    Ok(())
}

pub(crate) fn record_decision_request_command(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, generation: &u64, epoch: &u64, hold: &Hold,
    tool: &Option<String>, input: &serde_json::Value, mcp_server: &Option<McpServerOrigin>, prompt: &DecisionPrompt, effects: &mut Vec<DomainEffect>,
    created: &mut Vec<String>, lifecycles: &mut Lifecycles) -> Result<()> {
    record_decision_request(domain, actor, task_id, *generation, *epoch, *hold, tool.as_deref(), input,
        mcp_server.as_ref(), prompt, effects, created, lifecycles)?;
    Ok(())
}
