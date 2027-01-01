//! Scheduled tasks.
use super::*;

pub(crate) fn schedule_unchanged(domain: &DomainState, id: &ScheduleId, expected: Option<i64>) -> Result<()> {
    let Some(expected) = expected else {
        return Ok(());
    };
    if domain
        .schedule
        .schedules
        .get(id)
        .is_some_and(|s| s.revision != expected)
    {
        let mut e = DomainError::new("stale_revision", "Schedule changed; refresh before applying");
        e.current_revision = Some(domain.revision);
        return Err(e);
    }
    Ok(())
}

pub(crate) fn create_schedule(domain: &mut DomainState, actor: &Actor, schedule: &Schedule, created: &mut Vec<String>) -> Result<()> {
    system(actor)?;
    id(&schedule.id.0)?;
    schedule.validate()?;
    if schedule.revision != 1 || schedule.deleted_at.is_some() {
        return fail("invalid_input", "New Schedule needs revision one and no deletion");
    }
    if domain.schedule.schedules.contains_key(&schedule.id) {
        return fail("idempotency_conflict", "Schedule ID already exists");
    }
    domain.schedule
        .schedules
        .insert(schedule.id.clone(), schedule.clone());
    created.push(schedule.id.0.clone());
    Ok(())
}

pub(crate) fn update_schedule(domain: &mut DomainState, actor: &Actor, schedule: &Schedule) -> Result<()> {
    system(actor)?;
    id(&schedule.id.0)?;
    schedule.validate()?;
    let current = domain
        .schedule
        .schedules
        .get(&schedule.id)
        .ok_or_else(|| DomainError::new("not_found", "Schedule does not exist"))?;
    if current.deleted_at.is_some() || schedule.deleted_at.is_some() {
        return fail("not_found", "Schedule was deleted");
    }
    if domain.schedule.runs.values().any(|run| {
        run.schedule_id == schedule.id && run.state == ScheduleRunState::Launching
    }) {
        return fail("conflict", "Schedule run is being sent");
    }
    if current.revision.checked_add(1) != Some(schedule.revision) {
        return fail("stale_revision", "Schedule revision must advance by one");
    }
    domain.schedule
        .schedules
        .insert(schedule.id.clone(), schedule.clone());
    Ok(())
}

pub(crate) fn delete_schedule(domain: &mut DomainState, actor: &Actor, schedule_id: &ScheduleId, deleted_at: &i64, expected_schedule_revision: &Option<i64>) -> Result<()> {
    system(actor)?;
    if *deleted_at < 0 {
        return fail("invalid_input", "Invalid deletion time");
    }
    schedule_unchanged(domain, schedule_id, *expected_schedule_revision)?;
    let schedule = domain
        .schedule
        .schedules
        .get_mut(schedule_id)
        .ok_or_else(|| DomainError::new("not_found", "Schedule does not exist"))?;
    if schedule.deleted_at.is_some() {
        return fail("not_found", "Schedule was deleted");
    }
    if domain.schedule.runs.values().any(|run| {
        &run.schedule_id == schedule_id && run.state == ScheduleRunState::Launching
    }) {
        return fail("conflict", "Schedule run is being sent");
    }
    if schedule.revision >= MAX_REVISION as i64 {
        return fail("invalid_input", "Schedule revision limit reached");
    }
    schedule.revision += 1;
    schedule.enabled = false;
    schedule.next_run = None;
    schedule.deleted_at = Some(*deleted_at);
    Ok(())
}

pub(crate) fn claim_schedule_run(domain: &mut DomainState, actor: &Actor, schedule_id: &ScheduleId, run_id: &ScheduleRunId, origin: &ScheduleRunOrigin, now: &i64,
    next_after_now: &Option<i64>, expected_schedule_revision: &Option<i64>, created: &mut Vec<String>) -> Result<()> {
    system(actor)?;
    id(&run_id.0)?;
    schedule_unchanged(domain, schedule_id, *expected_schedule_revision)?;
    domain.schedule.claim(
        schedule_id,
        run_id.clone(),
        *origin,
        *now,
        *next_after_now,
    )?;
    created.push(run_id.0.clone());
    Ok(())
}

pub(crate) fn record_schedule_run_sent(domain: &mut DomainState, actor: &Actor, run_id: &ScheduleRunId, request: &Request, task: &Task, launch: &ScheduleLaunchIntent,
    finished_at: &i64, created: &mut Vec<String>, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    id(&request.id.0)?;
    id(&task.id.0)?;
    nonempty(&request.body)?;
    nonempty(&task.title)?;
    let run = domain
        .schedule
        .runs
        .get(run_id)
        .ok_or_else(|| DomainError::new("not_found", "Schedule run not found"))?;
    let definition = run
        .definition_snapshot
        .as_ref()
        .ok_or_else(|| DomainError::new("invalid_input", "Run has no claimed definition"))?;
    launch.validate(definition)?;
    let project = definition.project.clone();
    if request.body != definition.text
        || task.title != definition.title
        || task.request_id != request.id
        || request.closed
        || task.agent_id.is_some()
        || task.state != TaskState::NotStarted
        || task.started
        || task.final_presentation.is_some()
        || task.pr_id.is_some()
        || !task.dependencies.is_empty()
        || task.stack.is_some()
        || !task.documents.is_empty()
        || task.archived
    {
        return fail("invalid_input", "Request and Task must match the claimed Schedule definition and initial Task state");
    }
    if domain.requests.contains_key(&request.id) || domain.tasks.contains_key(&task.id) {
        return fail("idempotency_conflict", "Scheduled Request or Task ID already exists");
    }
    domain.schedule.record_sent(
        run_id,
        request.id.clone(),
        task.id.clone(),
        launch.clone(),
        *finished_at,
    )?;
    domain.requests.insert(request.id.clone(), Request { origin: RequestOrigin::Schedule, ..request.clone() });
    domain.tasks.insert(task.id.clone(), Task { project, ..task.clone() });
    domain.plan_lifecycle(lifecycles, &task.id)?;
    created.push(request.id.0.clone());
    created.push(task.id.0.clone());
    Ok(())
}

pub(crate) fn claim_schedule_launch(domain: &mut DomainState, actor: &Actor, run_id: &ScheduleRunId, now: &i64) -> Result<()> {
    system(actor)?;
    domain.scheduled_launch_guard(run_id)?;
    domain.schedule.claim_launch(run_id, *now)?;
    Ok(())
}

pub(crate) fn record_schedule_launch_handed(domain: &mut DomainState, actor: &Actor, run_id: &ScheduleRunId, session_id: &Option<String>, agent_id: &Option<AgentId>,
    finished_at: &i64, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    if let Some(agent_id) = agent_id {
        if !domain.agents.contains_key(agent_id) {
            return fail("not_found", "Agent missing");
        }
        let task_id = domain.schedule.runs.get(run_id)
            .and_then(|run| run.task_id.clone())
            .ok_or_else(|| DomainError::new("conflict", "Scheduled Run has no Task"))?;
        let task = domain.active(&task_id)?;
        if task.agent_id.is_some() {
            return fail("conflict", "Scheduled Task is already assigned");
        }
        domain.schedule.record_launch_handed(run_id, session_id.clone(), Some(agent_id.clone()), *finished_at)?;
        domain.admit_node(&task_id, agent_id, lifecycles)?;
    } else {
        domain.schedule.record_launch_handed(run_id, session_id.clone(), None, *finished_at)?;
    }
    Ok(())
}

pub(crate) fn record_schedule_run_failed(domain: &mut DomainState, actor: &Actor, run_id: &ScheduleRunId, reason: &String, finished_at: &i64,
    effects: &mut Vec<DomainEffect>, created: &mut Vec<String>) -> Result<()> {
    system(actor)?;
    domain.schedule
        .record_failed(run_id, reason.clone(), *finished_at)?;
    let open_task = domain.schedule.runs[run_id].task_id.as_ref().and_then(|id| domain.tasks.get(id))
        .filter(|task| !task.over() && !task.archived).cloned();
    if let Some(task) = open_task {
        effects.push(DomainEffect::ScheduleLaunchFailed {
            task_id: task.id.clone(),
            title: task.title.clone(),
            reason: reason.trim().to_owned(),
        });
        let problem = InteractionId(format!("{LAUNCH_PROBLEM_PREFIX}{}", run_id.0));
        let mut card = CardSpec::new(CardKind::Problem, clip(&format!("Scheduled task \"{}\" could not start", task.title), CardSpec::NEED_MAX))
            .why(clip(reason, CardSpec::WHY_MAX))
            .content(ContentKind::Diagnosis, reason.trim());
        card.system = Some(SystemCard::LaunchProblem { run: run_id.0.clone() });
        domain.insert_interaction(
            actor,
            &problem,
            &Scope::Task { task_id: task.id.clone() },
            &Recipient::User,
            reason.trim(),
            false,
            &[],
            InteractionPayload::Question {
                options: vec![
                    QuestionOption { id: LAUNCH_RETRY_OPTION.into(), label: "Try again".into(), description: Some("Launch this schedule once more".into()) },
                    QuestionOption { id: "seen".into(), label: "Skip it".into(), description: Some("Its task is cancelled; the schedule runs again at its next time".into()) },
                ],
                answer: None,
            },
            &card,
            Source::Problem,
        )?;
        created.push(problem.0.clone());
        effects.push(DomainEffect::NotifyUser { task_id: Some(task.id), interaction_id: problem });
    }
    Ok(())
}
