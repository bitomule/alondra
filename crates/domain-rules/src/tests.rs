// implements: sdd-record
use super::*;
use std::collections::{BTreeMap, BTreeSet};
fn user() -> Actor {
    Actor::User {
        user_id: "u".into(),
    }
}
fn agent() -> Actor {
    Actor::Agent {
        agent_id: "a".into(),
    }
}
fn agent_b() -> Actor {
    Actor::Agent {
        agent_id: "b".into(),
    }
}
fn register_b(s: &mut DomainState) {
    exec(s, Actor::System, Command::RegisterAgent { agent_id: "b".into(), name: "Instance B".into(), at: 0 }).unwrap();
}
/// The receipt a cancelled task waits for before it is cancelled: its node's end, or Alondra's
/// cleanup when it has no node.
fn receipt(s: &mut DomainState, task: &str) {
    let t = &s.tasks[&task.into()];
    if t.state.terminal() {
        return;
    }
    assert!(t.ending(), "{task} is not ending");
    let command = match t.agent_id.clone() {
        Some(agent) if t.wrap_up.node.is_none() => Command::RecordNodeEnd { task_id: task.into(), end: NodeEnd::Closed, agent_id: Some(agent) },
        _ => Command::RecordTaskCleanup { task_id: task.into() },
    };
    exec(s, Actor::System, command).unwrap();
}
/// A task an older daemon created before the lifecycle journal: the old writers still move it.
/// The state an older daemon left, as the migration journals it: the task's columns say `state`.
/// A done task always kept its final delivery, so one is presented first.
fn left_by_an_older_daemon(s: &mut DomainState, task: &str, state: TaskState) {
    let t = s.tasks.get_mut(&task.into()).unwrap();
    t.state = state;
    s.lifecycle_journal.remove(&TaskId::from(task));
    assert!(s.journal_every_task(), "the migration journals the task");
    // The daemon reads such a state from its store, and sweeps it whole on its first command.
    s.swept = Swept(false);
}
/// The task waits in Closing for its node; Alondra records the node closed and the task is done.
fn end_node(s: &mut DomainState, task: &str) {
    assert_eq!(s.tasks[&task.into()].state, TaskState::Closing);
    exec(s, Actor::System, Command::RecordNodeEnd { task_id: task.into(), end: NodeEnd::Closed, agent_id: None }).unwrap();
}
/// Every card in Waiting for You has something the user can do now and nothing holding it back,
/// whatever state a test reached (the property of the cards design, checked after every command).
fn assert_cards_usable(s: &DomainState) {
    for item in inbox_items(&s).iter().filter(|item| item.pending) {
        assert!(item.blocked_by.is_empty(), "{} is listed while held back", item.id);
        assert!(item.available_actions.iter().any(|action| action.enabled), "{} is listed with nothing the user can do", item.id);
    }
}
fn exec(s: &mut DomainState, a: Actor, c: Command) -> Result<CommandOutcome, DomainError> {
    s.seed_mergeable_for(&c);
    let outcome = s.execute(
        &a,
        &CommandEnvelope {
            protocol_version: 2,
            data_epoch: s.data_epoch.clone(),
            command_id: format!("c-{}", s.revision).into(),
            expected_revision: s.revision,
            command: c,
        },
    );
    assert_cards_usable(s);
    assert_index_matches(s);
    outcome
}
fn fixture() -> DomainState {
    let mut s = DomainState::new("epoch");
    exec(
        &mut s,
        Actor::System,
        Command::RegisterAgent {
            agent_id: "a".into(),
            name: "Instance A".into(), at: 0
        },
    )
    .unwrap();
    exec(
        &mut s,
        user(),
        Command::CreateRequest {
            request_id: "r".into(),
            body: "Build requested result".into(), auto_merge: false, maintenance: false, message: false,
        },
    )
    .unwrap();
    exec(
        &mut s,
        orchestrator(),
        Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "t".into(),
            request_id: "r".into(),
            title: "Result".into(),
            agent_id: Some("a".into()),
            review_prs: true,
            dependencies: BTreeSet::new(),
            stack: None,
            launch: Some(crate::LaunchPlan::new("node", "/tmp")),
        },
    )
    .unwrap();
    s.requests.get_mut(&"r".into()).unwrap().title = Some("Requested result".into());
    s
}
fn schedule() -> Schedule {
    Schedule {
        paid_account_grant: None,
        id: "schedule-1".into(),
        title: "Daily review".into(),
        text: "Review the project".into(),
        project: Some("alondra".into()),
        options: BTreeMap::new(),
        disallowed_tools: vec!["mcp__example__write-*".into()],
        frequency: ScheduleFrequency::Daily,
        hour: 9,
        minute: 0,
        weekday: None,
        interval: None,
        start_at: None,
        enabled: true,
        next_run: Some(100),
        revision: 1,
        deleted_at: None,
    }
}
fn scheduled_request_task(request_id: &str, task_id: &str) -> (Request, Task) {
    let request = Request::new(request_id.into(), "Review the project".into());
    let task = Task {
        id: task_id.into(),
        request_id: request.id.clone(),
        agent_id: None,
        title: "Updated review".into(),
        state: TaskState::NotStarted,
        revision: 0,
        started: false,
        review_prs: false,
        created_revision: 0, pending_user_inputs: Default::default(), final_presentation: None,
        pr_id: None,
        later_prs: vec![],
        opened_prs: Default::default(),
        dependencies: BTreeSet::new(),
        stack: None,
        documents: BTreeMap::new(),
        archived: false,
        model: None,
        ended_task_waits: Default::default(), command_runs: Default::default(), github_wait: None, delivered_dependencies: Default::default(), blocks: Default::default(), verdict: None, review_rounds: 0, wrap_up: WrapUp::default(), priority: Default::default(), paused_in_queue: None, running_reason: None, turn_held: None, slot_since: None, slot: Default::default(), host_failures: Default::default(), node_tools: None, ending: None, stalls: 0, stall_closing: None, open_pr: None, released: None, stages: Default::default(), specs: Default::default(), validation: Default::default(), continues: None, worktrees: Default::default(), provider: Default::default(), selection: None, pending_selection: None, move_refused: None, fresh_session: None, native_retries: None, cancelled_new_session: None, account: None, allowed: Default::default(), project: None,
    };
    (request, task)
}
fn scheduled_launch() -> ScheduleLaunchIntent {
    let options = alondra_core::options::OptionsFile::default()
        .resolve(Some("alondra"), &BTreeMap::new())
        .unwrap();
    ScheduleLaunchIntent {
        name: "scheduled/run-1".into(),
        cwd: "/synthetic/Projects/alondra".into(),
        prompt: "Review the project".into(),
        options_json: serde_json::to_string(&options).unwrap(),
    }
}
fn text() -> Vec<DeliveryTarget> {
    vec![DeliveryTarget::Text {
        text: "The result".into(),
    }]
}

#[test]
fn schedule_commands_preserve_claim_and_result_history() {
    let mut state = fixture();
    reject_unchanged(
        &mut state,
        user(),
        Command::CreateSchedule {
            schedule: schedule(),
        },
        "forbidden",
    );
    exec(
        &mut state,
        Actor::System,
        Command::CreateSchedule {
            schedule: schedule(),
        },
    )
    .unwrap();
    let original = state.schedule.schedules[&ScheduleId::from("schedule-1")].clone();
    let mut stale = original.clone();
    stale.title = "Stale edit".into();
    reject_unchanged(
        &mut state,
        Actor::System,
        Command::UpdateSchedule { schedule: stale },
        "stale_revision",
    );
    let mut updated = original;
    updated.revision += 1;
    updated.title = "Updated review".into();
    exec(
        &mut state,
        Actor::System,
        Command::UpdateSchedule { schedule: updated },
    )
    .unwrap();
    reject_unchanged(
        &mut state,
        user(),
        Command::ClaimScheduleRun {
            schedule_id: "schedule-1".into(),
            run_id: "run-1".into(),
            origin: ScheduleRunOrigin::Due,
            now: 100,
            next_after_now: Some(200),
            expected_schedule_revision: None,
        },
        "forbidden",
    );
    exec(
        &mut state,
        Actor::System,
        Command::ClaimScheduleRun {
            schedule_id: "schedule-1".into(),
            run_id: "run-1".into(),
            origin: ScheduleRunOrigin::Due,
            now: 100,
            next_after_now: Some(200),
            expected_schedule_revision: None,
        },
    )
    .unwrap();
    let run = &state.schedule.runs[&ScheduleRunId::from("run-1")];
    assert_eq!(run.due_at, Some(100));
    assert_eq!(run.definition_snapshot.as_ref().unwrap().title, "Updated review");
    let (request, mut task) = scheduled_request_task("scheduled-request", "scheduled-task");
    task.request_id = "wrong-request".into();
    reject_unchanged(
        &mut state,
        Actor::System,
        Command::RecordScheduleRunSent {
            run_id: "run-1".into(),
            request,
            task,
            launch: scheduled_launch(),
            finished_at: 101,
        },
        "invalid_input",
    );
    let (request, task) = scheduled_request_task("scheduled-request", "scheduled-task");
    exec(
        &mut state,
        Actor::System,
        Command::RecordScheduleRunSent {
            run_id: "run-1".into(),
            request,
            task,
            launch: scheduled_launch(),
            finished_at: 101,
        },
    )
    .unwrap();
    reject_unchanged(&mut state, user(), Command::AssignTask {
        task_id: "scheduled-task".into(), agent_id: "a".into(), model: None
    }, "conflict");
    reject_unchanged(&mut state, user(), Command::SetDependencies {
        task_id: "scheduled-task".into(), dependencies: ["t".into()].into_iter().collect(), stack: None, reason: None,}, "conflict");
    state.tasks.get_mut(&TaskId::from("scheduled-task")).unwrap().agent_id = Some("a".into());
    state.validate().unwrap();
    reject_unchanged(&mut state, Actor::System, Command::ClaimScheduleLaunch {
        run_id: "run-1".into(), now: 102,
    }, "conflict");
    state.tasks.get_mut(&TaskId::from("scheduled-task")).unwrap().agent_id = None;
    state.tasks.get_mut(&TaskId::from("scheduled-task")).unwrap().dependencies = ["t".into()].into_iter().collect();
    reject_unchanged(&mut state, Actor::System, Command::ClaimScheduleLaunch {
        run_id: "run-1".into(), now: 102,
    }, "conflict");
    state.tasks.get_mut(&TaskId::from("scheduled-task")).unwrap().dependencies.clear();
    let failed = exec(
        &mut state,
        Actor::System,
        Command::RecordScheduleRunFailed {
            run_id: "run-1".into(),
            reason: "Workspace not trusted.\n".into(),
            finished_at: 102,
        },
    )
    .unwrap();
    assert_eq!(failed.effects, [
        DomainEffect::ScheduleLaunchFailed {
            task_id: "scheduled-task".into(),
            title: "Updated review".into(),
            reason: "Workspace not trusted.".into(),
        },
        DomainEffect::NotifyUser { task_id: Some("scheduled-task".into()), interaction_id: "problem-launch-run-1".into() },
    ]);
    let problem = &state.interactions[&"problem-launch-run-1".into()];
    assert_eq!((problem.card.kind, problem.author.clone()), (CardKind::Problem, Author::System));
    assert!(problem.card.effective_title().contains("Updated review") && problem.card.why.contains("Workspace not trusted."), "{:?}", problem.card);
    assert_eq!(problem.card.content.as_ref().map(|c| c.kind), Some(ContentKind::Diagnosis));
    let run = &state.schedule.runs[&ScheduleRunId::from("run-1")];
    assert_eq!(run.state, ScheduleRunState::Failed);
    assert_eq!(run.finished_at, Some(101));
    assert_eq!(run.request_id, Some("scheduled-request".into()));
    assert_eq!(run.task_id, Some("scheduled-task".into()));
    assert_eq!(state.schedule.schedules[&ScheduleId::from("schedule-1")].next_run, Some(200));
    state.validate().unwrap();
}

#[test]
fn the_user_cancels_a_task_whose_scheduled_launch_failed() {
    let mut state = fixture();
    let mut definition = schedule();
    definition.title = "Updated review".into();
    exec(&mut state, Actor::System, Command::CreateSchedule { schedule: definition }).unwrap();
    exec(&mut state, Actor::System, Command::ClaimScheduleRun {
        schedule_id: "schedule-1".into(), run_id: "run-1".into(), origin: ScheduleRunOrigin::Due,
        now: 100, next_after_now: Some(200), expected_schedule_revision: None,
    }).unwrap();
    let (request, task) = scheduled_request_task("scheduled-request", "scheduled-task");
    exec(&mut state, Actor::System, Command::RecordScheduleRunSent {
        run_id: "run-1".into(), request, task, launch: scheduled_launch(), finished_at: 101,
    }).unwrap();
    exec(&mut state, Actor::System, Command::RecordScheduleRunFailed {
        run_id: "run-1".into(), reason: "Workspace not trusted.\n".into(), finished_at: 102,
    }).unwrap();
    let cancel = state.task_actions(&"scheduled-task".into()).unwrap()
        .into_iter().find(|action| action.kind == "cancel_task").unwrap();
    assert!(cancel.enabled, "{cancel:?}");
    exec(&mut state, user(), Command::CancelTask { task_id: "scheduled-task".into(), reason: None }).unwrap();
    receipt(&mut state, "scheduled-task");
    assert_eq!(state.tasks[&TaskId::from("scheduled-task")].state, TaskState::Cancelled);
    assert_eq!(state.schedule.runs[&ScheduleRunId::from("run-1")].state, ScheduleRunState::Failed);
    state.validate().unwrap();
}

fn sent_scheduled_task(state: &mut DomainState) {
    let mut definition = schedule();
    definition.title = "Updated review".into();
    exec(state, Actor::System, Command::CreateSchedule { schedule: definition }).unwrap();
    exec(state, Actor::System, Command::ClaimScheduleRun {
        schedule_id: "schedule-1".into(), run_id: "run-1".into(), origin: ScheduleRunOrigin::Due,
        now: 100, next_after_now: Some(200), expected_schedule_revision: None,
    }).unwrap();
    let (request, task) = scheduled_request_task("scheduled-request", "scheduled-task");
    exec(state, Actor::System, Command::RecordScheduleRunSent {
        run_id: "run-1".into(), request, task, launch: scheduled_launch(), finished_at: 101,
    }).unwrap();
}

#[test]
fn cancelling_a_scheduled_task_before_it_launches_ends_its_run() {
    let mut state = fixture();
    sent_scheduled_task(&mut state);
    exec(&mut state, user(), Command::CancelTask { task_id: "scheduled-task".into(), reason: None }).unwrap();
    receipt(&mut state, "scheduled-task");
    let run = &state.schedule.runs[&ScheduleRunId::from("run-1")];
    assert_eq!(run.state, ScheduleRunState::Failed);
    assert_eq!(run.error.as_deref(), Some(SCHEDULED_TASK_CANCELLED));
    assert_eq!(run.finished_at, Some(101));
    assert_eq!(run.launch.as_ref().map(|launch| launch.state), Some(ScheduleLaunchState::Failed));
    assert!(!state.interactions.contains_key(&InteractionId::from("problem-launch-run-1")), "a cancelled task gets no launch problem");
    assert!(state.scheduled_launches_of_ended_tasks().is_empty());
    reject_unchanged(&mut state, Actor::System, Command::ClaimScheduleLaunch { run_id: "run-1".into(), now: 102 }, "conflict");
    state.validate().unwrap();
}

#[test]
fn a_launch_left_waiting_by_a_cancelled_task_is_never_ready_and_is_found_to_settle() {
    let mut state = fixture();
    sent_scheduled_task(&mut state);
    let run_id = ScheduleRunId::from("run-1");
    assert!(state.scheduled_launch_guard(&run_id).is_ok());
    assert!(state.scheduled_launches_of_ended_tasks().is_empty());
    state.tasks.get_mut(&TaskId::from("scheduled-task")).unwrap().state = TaskState::Cancelled;
    assert_eq!(state.scheduled_launch_guard(&run_id).map_err(|error| error.code), Err("conflict".to_owned()));
    assert_eq!(state.scheduled_launches_of_ended_tasks(), [(run_id.clone(), SCHEDULED_TASK_CANCELLED)]);
    exec(&mut state, Actor::System, Command::RecordScheduleRunFailed {
        run_id: run_id.clone(), reason: SCHEDULED_TASK_CANCELLED.into(), finished_at: 102,
    }).unwrap();
    assert_eq!(state.schedule.runs[&run_id].state, ScheduleRunState::Failed);
    assert!(!state.interactions.contains_key(&InteractionId::from("problem-launch-run-1")));
    assert!(state.scheduled_launches_of_ended_tasks().is_empty());
}

#[test]
fn a_scheduled_request_tells_the_user_its_answer() {
    let mut state = fixture();
    let mut definition = schedule();
    definition.title = "Updated review".into();
    exec(&mut state, Actor::System, Command::CreateSchedule { schedule: definition }).unwrap();
    exec(&mut state, Actor::System, Command::ClaimScheduleRun {
        schedule_id: "schedule-1".into(), run_id: "run-1".into(), origin: ScheduleRunOrigin::Due,
        now: 100, next_after_now: Some(200), expected_schedule_revision: None,
    }).unwrap();
    let (request, task) = scheduled_request_task("scheduled-request", "scheduled-task");
    exec(&mut state, Actor::System, Command::RecordScheduleRunSent {
        run_id: "run-1".into(), request, task, launch: scheduled_launch(), finished_at: 101,
    }).unwrap();
    assert_eq!(state.requests[&RequestId::from("scheduled-request")].origin, RequestOrigin::Schedule);
    exec(&mut state, user(), Command::CancelTask { task_id: "scheduled-task".into(), reason: None }).unwrap();
    receipt(&mut state, "scheduled-task");
    exec(&mut state, Actor::Orchestrator { generation: 0 }, Command::CloseRequest { covered_by: vec![], outcome: Some(CloseOutcome::TasksEnded),
        request_id: "scheduled-request".into(), answer: Some("Nothing to review this week".into()), withdrawn: false, title: None, headline: None, folded_into: None }).unwrap();
    let done = &state.interactions[&InteractionId::from("request-done-scheduled-request")];
    assert_eq!(crate::request_outcome::DoneCard::from_body(&done.body).and_then(|card| card.summary), None);
}

#[test]
fn schedule_delete_and_restart_keep_history_without_replaying_due_slots() {
    let mut state = DomainState::new("epoch");
    exec(
        &mut state,
        Actor::System,
        Command::CreateSchedule {
            schedule: schedule(),
        },
    )
    .unwrap();
    exec(
        &mut state,
        Actor::System,
        Command::ClaimScheduleRun {
            schedule_id: "schedule-1".into(),
            run_id: "run-1".into(),
            origin: ScheduleRunOrigin::Due,
            now: 100,
            next_after_now: Some(200),
            expected_schedule_revision: None,
        },
    )
    .unwrap();
    let mut changed = state.schedule.schedules[&ScheduleId::from("schedule-1")].clone();
    changed.revision += 1;
    changed.title = "Changed while sending".into();
    reject_unchanged(
        &mut state,
        Actor::System,
        Command::UpdateSchedule { schedule: changed },
        "conflict",
    );
    reject_unchanged(
        &mut state,
        Actor::System,
        Command::DeleteSchedule {
            schedule_id: "schedule-1".into(),
            deleted_at: 150,
            expected_schedule_revision: None,
        },
        "conflict",
    );
    exec(
        &mut state,
        Actor::System,
        Command::InterruptScheduleRunsOnRestart,
    )
    .unwrap();
    assert_eq!(state.schedule.runs[&ScheduleRunId::from("run-1")].state, ScheduleRunState::Interrupted);
    reject_unchanged(
        &mut state,
        Actor::System,
        Command::ClaimScheduleRun {
            schedule_id: "schedule-1".into(),
            run_id: "run-2".into(),
            origin: ScheduleRunOrigin::Due,
            now: 100,
            next_after_now: Some(200),
            expected_schedule_revision: None,
        },
        "conflict",
    );
    exec(
        &mut state,
        Actor::System,
        Command::DeleteSchedule {
            schedule_id: "schedule-1".into(),
            deleted_at: 150,
            expected_schedule_revision: None,
        },
    )
    .unwrap();
    assert_eq!(state.schedule.schedules[&ScheduleId::from("schedule-1")].deleted_at, Some(150));
    reject_unchanged(
        &mut state,
        Actor::System,
        Command::ClaimScheduleRun {
            schedule_id: "schedule-1".into(),
            run_id: "run-2".into(),
            origin: ScheduleRunOrigin::Manual,
            now: 150,
            next_after_now: None,
            expected_schedule_revision: None,
        },
        "not_found",
    );
    state.validate().unwrap();
}

#[test]
fn schedule_state_deserializes_old_snapshots_and_rejects_broken_links() {
    let old = serde_json::json!({
        "data_epoch": "epoch", "revision": 0, "orchestrator_generation": 0,
        "requests": {}, "agents": {}, "tasks": {}, "documents": {},
        "document_revisions": {}, "document_reviews": [], "pull_requests": {},
        "interactions": {}, "merge_authorizations": {}, "stack_readiness": {}
    });
    let old: DomainState = serde_json::from_value(old).unwrap();
    assert_eq!(old.schedule, ScheduleState::default());
    let mut state = fixture();
    exec(&mut state, Actor::System, Command::CreateSchedule { schedule: schedule() }).unwrap();
    exec(&mut state, Actor::System, Command::ClaimScheduleRun {
        schedule_id: "schedule-1".into(), run_id: "run-1".into(),
        origin: ScheduleRunOrigin::Due, now: 100, next_after_now: Some(200),
        expected_schedule_revision: None,
    }).unwrap();
    let (request, mut task) = scheduled_request_task("scheduled-request", "scheduled-task");
    task.title = "Daily review".into();
    exec(&mut state, Actor::System, Command::RecordScheduleRunSent {
        run_id: "run-1".into(), request, task, launch: scheduled_launch(), finished_at: 101,
    }).unwrap();
    let encoded = serde_json::to_value(&state).unwrap();
    let decoded: DomainState = serde_json::from_value(encoded).unwrap();
    assert_eq!(decoded, state);
    state.schedule.runs.get_mut(&ScheduleRunId::from("run-1")).unwrap().request_id = Some("other".into());
    assert_eq!(state.validate().unwrap_err().code, "invalid_input");
}
fn present(s: &mut DomainState, id: &str, targets: Vec<DeliveryTarget>) {
    exec(
        s,
        agent(),
        Command::PresentResult {
            checklist: Vec::new(),
            attachments: vec![],
            task_id: "t".into(),
            interaction_id: id.into(),
            body: "Result ready".into(),
            targets,
            is_final: true, nothing_to_review: false, card: crate::CardSpec::delivery("Review the result", &[], true),
        },
    )
    .unwrap();
}
fn reject_unchanged(s: &mut DomainState, a: Actor, c: Command, code: &str) {
    s.seed_mergeable_for(&c);
    let before = s.clone();
    assert_eq!(exec(s, a, c).unwrap_err().code, code);
    assert_eq!(*s, before, "Rejected command changed state");
}
#[test]
fn information_read_is_not_a_reply_or_acceptance() {
    let mut s = fixture();
    exec(
        &mut s,
        Actor::System,
        Command::PublishInformation {
            attachments: vec![],
            interaction_id: "info".into(),
            scope: Scope::Task {
                task_id: "t".into(),
            },
            recipient: Recipient::User,
            body: "Useful result".into(), card: crate::CardSpec::derived(crate::CardKind::Know, "Read the update"),
        },
    )
    .unwrap();
    let task = s.tasks[&"t".into()].clone();
    let out = exec(
        &mut s,
        user(),
        Command::MarkRead {
            interaction_id: "info".into(),
        },
    )
    .unwrap();
    assert!(out.effects.is_empty());
    assert_eq!(s.tasks[&"t".into()], task);
    assert_eq!(ReadIndex::build(&s).counts().unread_information, 0);
}
#[test]
fn explicit_acceptance_completes_the_task_and_feedback_revokes_it_first() {
    let mut s = fixture();
    present(&mut s, "delivery", text());
    reject_unchanged(
        &mut s,
        Actor::System,
        Command::CompleteTask {
            task_id: "t".into(),
            presentation_id: "delivery".into(),
        },
        "acceptance_missing",
    );
    exec(
        &mut s,
        user(),
        Command::SubmitFeedback { merge_failure: None,
            attachments: vec![],
            presentation_id: "delivery".into(),
            targets: text(),
            body: "One correction".into(),
            instruction: Instruction::Changes,
        },
    )
    .unwrap();
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Running);
    exec(
        &mut s,
        Actor::System,
        Command::MoveNode { agent_id: "a".into(), event: NodeEvent::SessionClosed},
    )
    .unwrap();
    exec(
        &mut s,
        user(),
        Command::AcceptDelivery {
            presentation_id: "delivery".into(),
            targets: text(),
        },
    )
    .unwrap();
    end_node(&mut s, "t");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done);
    reject_unchanged(
        &mut s,
        Actor::System,
        Command::CompleteTask {
            task_id: "t".into(),
            presentation_id: "delivery".into(),
        },
        "task_not_active",
    );
}
#[test]
fn reassigning_a_task_waiting_for_its_merge_needs_fresh_acceptance() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    authorize(&mut s);
    assert_eq!(s.tasks[&"t".into()].state, TaskState::WaitingDependency, "accepted, waiting for Alondra's merge");
    exec(
        &mut s,
        Actor::System,
        Command::RegisterAgent {
            agent_id: "b".into(),
            name: "Instance B".into(), at: 0
        },
    )
    .unwrap();
    exec(
        &mut s,
        user(),
        Command::AssignTask {
            task_id: "t".into(),
            agent_id: "b".into(), model: None
        },
    )
    .unwrap();
    assert_eq!(s.tasks[&"t".into()].state, TaskState::ForYourReview);
    reject_unchanged(&mut s, Actor::System, complete(), "acceptance_missing");
    merged_by_someone_else(&mut s);
    end_node(&mut s, "t");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done, "a merged delivery needs no acceptance");
}
#[test]
fn an_option_carries_an_optional_description() {
    let ask = |id: &str, description: Option<&str>| Command::AskQuestion {
        attachments: vec![],
        interaction_id: id.into(),
        scope: Scope::Task { task_id: "t".into() },
        recipient: Recipient::User,
        body: "Which one?".into(),
        blocking: false,
        options: vec![QuestionOption {
            id: "keep".into(),
            label: "Keep it".into(),
            description: description.map(String::from),
        }], card: crate::CardSpec::derived(crate::CardKind::Provide, "Answer the question"),
    };
    let mut s = fixture();
    reject_unchanged(&mut s, agent(), ask("blank", Some("  ")), "invalid_input");
    exec(&mut s, agent(), ask("q", Some("Nothing changes for the release"))).unwrap();
    let InteractionPayload::Question { options, .. } = &s.interactions[&"q".into()].payload else { panic!("not a question") };
    assert_eq!(options[0].description.as_deref(), Some("Nothing changes for the release"));
    let wire = serde_json::to_value(&options[0]).unwrap();
    assert_eq!(wire["description"], "Nothing changes for the release");
    let bare = QuestionOption { id: "keep".into(), label: "Keep it".into(), description: None };
    assert_eq!(serde_json::to_value(&bare).unwrap(), serde_json::json!({"id": "keep", "label": "Keep it"}),
        "an option is a button: it carries no fields of its own");
    let older: QuestionOption = serde_json::from_value(serde_json::json!({"id": "keep", "label": "Keep it",
        "inputs": [{"id": "why", "kind": "text", "required": true}]})).unwrap();
    assert_eq!(older, bare, "a stored option that asked for text reads as a plain button");
}
#[test]
fn typed_option_ids_and_open_question_guard() {
    let mut s = fixture();
    present(&mut s, "d", text());
    exec(
        &mut s,
        agent(),
        Command::AskQuestion {
            attachments: vec![],
            interaction_id: "q".into(),
            scope: Scope::Task {
                task_id: "t".into(),
            },
            recipient: Recipient::User,
            body: "Explain decision".into(),
            blocking: true,
            options: vec![QuestionOption {
                id: "yes".into(),
                label: "Sí".into(),
                description: None,
            }], card: crate::CardSpec::derived(crate::CardKind::Provide, "Answer the question"),
        },
    )
    .unwrap();
    reject_unchanged(&mut s, user(), Command::AcceptDelivery { presentation_id: "d".into(), targets: text() }, "acceptance_stale");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::NeedsYou);
    reject_unchanged(
        &mut s,
        Actor::System,
        Command::CompleteTask {
            task_id: "t".into(),
            presentation_id: "d".into(),
        },
        "acceptance_stale",
    );
    reject_unchanged(
        &mut s,
        user(),
        Command::AnswerQuestion {
            attachments: vec![],
            interaction_id: "q".into(),
            option_id: "Sí".into(),
            inputs: BTreeMap::new(),
        },
        "invalid_input",
    );
    reject_unchanged(
        &mut s,
        user(),
        Command::AnswerQuestion {
            attachments: vec![],
            interaction_id: "q".into(),
            option_id: "yes".into(),
            inputs: BTreeMap::from([
                ("text".into(), InputValue::Text("Reason".into())),
                ("count".into(), InputValue::Integer(3)),
            ]),
        },
        "invalid_input",
    );
    let out = exec(
        &mut s,
        user(),
        Command::AnswerQuestion {
            attachments: vec![],
            interaction_id: "q".into(),
            option_id: "yes".into(),
            inputs: BTreeMap::from([("text".into(), InputValue::Text("Reason".into()))]),
        },
    )
    .unwrap();
    assert_eq!(out.effects.len(), 1, "the node hears the answer; there is no delivery to bring back");
    present(&mut s, "d2", text());
    exec(&mut s, user(), Command::AcceptDelivery { presentation_id: "d2".into(), targets: text() }).unwrap();
    end_node(&mut s, "t");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done, "answered, the node delivers again and the Task completes");
}
#[test]
fn a_provide_card_is_answered_with_the_words_or_the_file_written_on_it() {
    let ask = |id: &str| Command::AskQuestion {
        attachments: vec![], interaction_id: id.into(), scope: Scope::Task { task_id: "t".into() },
        recipient: Recipient::User, body: "Send the key".into(), blocking: false,
        options: vec![QuestionOption { id: "skip".into(), label: "I can't provide it".into(), description: None }],
        card: crate::CardSpec::derived(crate::CardKind::Provide, "Send the key"),
    };
    let answer = |id: &str, text: Option<&str>, attachments: Vec<AttachmentRef>| Command::AnswerQuestion {
        attachments, interaction_id: id.into(), option_id: String::new(),
        inputs: text.map(|text| BTreeMap::from([("text".into(), InputValue::Text(text.into()))])).unwrap_or_default(),
    };
    let file = AttachmentRef { id: "att-1".into(), name: "key.p8".into(), content_digest: "a".repeat(64), content_reference: "files/key.p8".into(), bytes: 1 };
    let mut s = fixture();
    exec(&mut s, agent(), ask("q")).unwrap();
    reject_unchanged(&mut s, user(), answer("q", None, vec![]), "invalid_input");
    reject_unchanged(&mut s, user(), answer("q", Some("  "), vec![]), "invalid_input");
    exec(&mut s, user(), answer("q", None, vec![file.clone()])).unwrap();
    exec(&mut s, agent(), ask("q2")).unwrap();
    exec(&mut s, user(), answer("q2", Some("sk-123"), vec![])).unwrap();
    exec(&mut s, agent(), ask("q3")).unwrap();
    exec(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: "q3".into(), option_id: "skip".into(),
        inputs: BTreeMap::from([("text".into(), InputValue::Text("I have no access to that account".into()))]) }).unwrap();
}
fn register(s: &mut DomainState) {
    exec(
        s,
        agent(),
        Command::RegisterPr {
            task_id: "t".into(),
            pr_id: "pr".into(),
            host: "github.com".into(),
            repository: "owner/repo".into(),
            number: 1,
            head: "head1".into(),
            base: "main".into(),
            allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
        },
    )
    .unwrap();
}
fn register_with(host: &str, head: &str) -> Command {
    Command::RegisterPr {
        task_id: "t".into(),
        pr_id: "pr".into(),
        host: host.into(),
        repository: "owner/repo".into(),
        number: 1,
        head: head.into(),
        base: "main".into(),
        allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
    }
}
#[test]
fn a_host_that_is_not_a_real_host_is_refused_with_the_fix() {
    let mut s = fixture();
    for host in ["github", "localhost"] {
        let error = exec(&mut s, agent(), register_with(host, "head1")).unwrap_err();
        assert_eq!(error.code, "invalid_input");
        assert!(error.message.contains("use github.com"), "{}", error.message);
    }
    assert!(s.pull_requests.is_empty());
    exec(&mut s, agent(), register_with("github.example.com", "head1")).unwrap();
}
#[test]
fn a_pr_id_the_views_cannot_address_is_refused_with_the_fix() {
    let mut s = fixture();
    for pr_id in ["bitomule/alondra#688", "owner/repo#1", "pr 1", "pr:1"] {
        let mut command = register_with("github.com", "head1");
        if let Command::RegisterPr { pr_id: id, .. } = &mut command {
            *id = pr_id.into();
        }
        let error = exec(&mut s, agent(), command).unwrap_err();
        assert_eq!(error.code, "invalid_input", "{pr_id}");
        assert!(error.message.contains("github.com/owner/repo#1"), "{}", error.message);
    }
    assert!(s.pull_requests.is_empty());
    for pr_id in ["pr-1", "github.com/owner/repo#1"] {
        let mut s = fixture();
        let mut command = register_with("github.com", "head1");
        if let Command::RegisterPr { pr_id: id, .. } = &mut command {
            *id = pr_id.into();
        }
        exec(&mut s, agent(), command).unwrap();
    }
}
#[test]
fn the_owning_task_corrects_its_registration_of_the_same_pr() {
    let mut s = fixture();
    register(&mut s);
    exec(&mut s, agent(), register_with("github.com", "head2")).unwrap();
    let pr = &s.pull_requests[&"pr".into()];
    assert_eq!((pr.host.as_str(), pr.head.as_str()), ("github.com", "head2"));
    assert_eq!(s.pull_requests.len(), 1);
    reject_unchanged(
        &mut s,
        agent(),
        Command::RegisterPr {
            task_id: "t".into(),
            pr_id: "pr".into(),
            host: "github.com".into(),
            repository: "owner/repo".into(),
            number: 9,
            head: "head3".into(),
            base: "main".into(),
            allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
        },
        "invalid_input",
    );
}
fn with_second_task(s: &mut DomainState) {
    exec(s, Actor::System, Command::RegisterAgent { agent_id: "b".into(), name: "Instance B".into(), at: 0 }).unwrap();
    exec(s, orchestrator(), Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "t2".into(), request_id: "r".into(),
        title: "Second task".into(), agent_id: Some("b".into()), review_prs: false, dependencies: BTreeSet::new(),
        stack: None, launch: Some(crate::LaunchPlan::new("node", "/tmp")) }).unwrap();
}
fn second_task_registers(pr_id: &str, host: &str, repository: &str, number: u64) -> Command {
    Command::RegisterPr { task_id: "t2".into(), pr_id: pr_id.into(), host: host.into(), repository: repository.into(),
        number, head: "head1".into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None }
}
#[test]
fn the_same_repository_and_number_on_another_host_is_another_pr() {
    let mut s = fixture();
    register(&mut s);
    with_second_task(&mut s);
    let b = Actor::Agent { agent_id: "b".into() };
    reject_unchanged(&mut s, b.clone(), second_task_registers("github.com/owner/repo#1", "github.com", "owner/repo", 1), "pr_owned_by_other_task");
    exec(&mut s, b, second_task_registers("ghe.example.com/owner/repo#1", "ghe.example.com", "owner/repo", 1)).unwrap();
    assert_eq!(s.pull_requests[&"ghe.example.com/owner/repo#1".into()].task_id, "t2".into());
    assert_eq!(s.pull_requests[&"pr".into()].task_id, "t".into());
}
#[test]
fn an_id_another_repositorys_pr_holds_is_refused_naming_the_id_to_use() {
    let mut s = fixture();
    register(&mut s);
    with_second_task(&mut s);
    let b = Actor::Agent { agent_id: "b".into() };
    let error = exec(&mut s, b.clone(), second_task_registers("pr", "github.com", "owner/lumo", 1)).unwrap_err();
    assert_eq!(error.code, "invalid_input");
    assert!(error.message.contains("github.com/owner/lumo#1"), "{}", error.message);
    let error = exec(&mut s, b.clone(), second_task_registers("github.com/owner/repo#1", "github.com", "owner/lumo", 1)).unwrap_err();
    assert_eq!(error.code, "invalid_input", "a hosted id names exactly its own PR: {}", error.message);
    assert_eq!(s.pull_requests.len(), 1);
    exec(&mut s, b, second_task_registers("github.com/owner/lumo#1", "github.com", "owner/lumo", 1)).unwrap();
    assert_eq!(s.pull_requests.len(), 2);
}
#[test]
fn a_second_pr_for_a_task_is_one_more_of_its_prs() {
    let mut s = fixture();
    register(&mut s);
    let mut second = register_with("github.com", "head9");
    if let Command::RegisterPr { pr_id, number, .. } = &mut second {
        *pr_id = "pr-2".into();
        *number = 2;
    }
    exec(&mut s, agent(), second).unwrap();
    assert_eq!(s.task_prs(&s.tasks[&"t".into()]).map(|pr| pr.number).collect::<Vec<_>>(), [1, 2]);
}
fn pr_targets() -> Vec<DeliveryTarget> {
    vec![DeliveryTarget::PullRequest {
        pr_id: "pr".into(),
        head: "head1".into(),
    }]
}
fn authorize(s: &mut DomainState) {
    exec(
        s,
        user(),
        Command::AuthorizeMerge {
            authorization_id: "auth".into(),
            presentation_id: "d".into(),
            pr_id: "pr".into(),
            expected_head: "head1".into(),
            method: MergeMethod::Squash, despite_pending_message: false,
        },
    )
    .unwrap();
}
fn merged_by_someone_else(s: &mut DomainState) {
    exec(s, Actor::System, Command::ObservePrState { pr_id: "pr".into(), head: "head1".into(), base: "main".into(),
        state: PrState::Merged, merged_head: Some("head1".into()) }).unwrap();
}
fn complete() -> Command {
    Command::CompleteTask { task_id: "t".into(), presentation_id: "d".into() }
}
#[test]
fn an_observed_merge_completes_an_auto_merge_task_without_the_users_authorization() {
    let mut s = fixture();
    s.requests.get_mut(&"r".into()).unwrap().auto_merge = true;
    register(&mut s);
    present(&mut s, "d", pr_targets());
    reject_unchanged(&mut s, Actor::System, complete(), "merge_not_confirmed");
    merged_by_someone_else(&mut s);
    assert_eq!(s.pull_requests[&"pr".into()].state, PrState::Merged);
    end_node(&mut s, "t");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done, "the merge settles the delivery, no call needed");
}
#[test]
fn a_pr_merged_outside_alondra_while_in_review_closes_the_task_and_tells_the_node() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    assert_eq!(s.tasks[&"t".into()].state, TaskState::ForYourReview);
    let out = exec(&mut s, Actor::System, Command::ObservePrState { pr_id: "pr".into(), head: "head1".into(),
        base: "main".into(), state: PrState::Merged, merged_head: Some("head1".into()) }).unwrap();
    end_node(&mut s, "t");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done, "the user does not have to accept a merged delivery");
    assert_eq!(out.effects, vec![
        DomainEffect::NotifyAgent { agent_id: "a".into(), task_id: Some("t".into()), interaction_id: None, message: cleanup_request("Result", &"t".into(), &[]) },
    ]);
    assert_eq!(merged_notice(1, 0), "Pull request #1 is merged; no pull request of this task is left to merge.");
}
#[test]
fn a_node_can_neither_claim_a_merge_nor_complete_its_task() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    authorize(&mut s);
    let claim = Command::ClaimMergeAuthorization { authorization_id: "auth".into(), remote_head: "head1".into(),
        remote_base: "main".into(), base_verified: true };
    for command in [claim, complete()] {
        let before = s.clone();
        let error = exec(&mut s, agent(), command).unwrap_err();
        assert_eq!((error.code.as_str(), error.message.as_str()), ("forbidden", ALONDRA_MERGES));
        assert_eq!(s, before);
    }
}
#[test]
fn accepting_a_pr_delivery_authorizes_alondra_to_merge_it() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    let out = exec(&mut s, user(), Command::AcceptDelivery { presentation_id: "d".into(), targets: pr_targets() }).unwrap();
    let authorization = s.merge_authorizations.values().next().expect("an authorization for the PR");
    assert_eq!((authorization.head.as_str(), authorization.method, authorization.attempt, authorization.stands()),
        ("head1", MergeMethod::Squash, MergeAttemptState::Unclaimed, true));
    assert_eq!(s.tasks[&"t".into()].state, TaskState::WaitingDependency, "accepted, waiting for Alondra's merge");
    assert!(!out.effects.iter().any(|e| matches!(e, DomainEffect::NotifyAgent { .. })), "nothing for the node to do: {:?}", out.effects);
}
#[test]
fn a_node_claim_left_from_before_is_taken_over_by_alondra() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    authorize(&mut s);
    let a = s.merge_authorizations.get_mut(&"auth".into()).unwrap();
    a.attempt = MergeAttemptState::Claimed;
    a.claimed_by = Some("a".into());
    let claim = Command::ClaimMergeAuthorization { authorization_id: "auth".into(), remote_head: "head1".into(),
        remote_base: "main".into(), base_verified: true };
    exec(&mut s, Actor::System, claim.clone()).unwrap();
    assert_eq!(s.merge_authorizations[&"auth".into()].claimed_by, None);
    reject_unchanged(&mut s, Actor::System, claim, "delivery_uncertain");
}
#[test]
fn alondra_authorizes_its_own_merge_only_for_an_untouched_auto_merge_delivery() {
    let auto = |id: &str| Command::AuthorizeMerge { authorization_id: id.into(), presentation_id: "d".into(),
        pr_id: "pr".into(), expected_head: "head1".into(), method: MergeMethod::Squash, despite_pending_message: false };
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    reject_unchanged(&mut s, Actor::System, auto("auto-1"), "forbidden");
    let mut s = fixture();
    s.requests.get_mut(&"r".into()).unwrap().auto_merge = true;
    register(&mut s);
    present(&mut s, "d", pr_targets());
    let out = exec(&mut s, Actor::System, auto("auto-1")).unwrap();
    assert!(out.effects.is_empty(), "nothing to tell anyone before the merge");
    let authorization = &s.merge_authorizations[&"auto-1".into()];
    assert_eq!((authorization.user_id.as_str(), authorization.stands()), (Feedback::ALONDRA, true));
    assert!(s.pull_requests[&"pr".into()].review.as_ref().unwrap().decisions.is_empty(), "no review decision is made up");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::ForYourReview, "no acceptance is made up");
    exec(&mut s, user(), Command::SubmitFeedback { merge_failure: None, attachments: vec![], presentation_id: "d".into(), targets: pr_targets(),
        body: "Wait".into(), instruction: Instruction::Changes }).unwrap();
    assert!(!s.merge_authorizations[&"auto-1".into()].stands(), "the user's feedback stops Alondra's merge");
}
#[test]
fn alondra_takes_over_an_uncertain_node_attempt() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    authorize(&mut s);
    let a = s.merge_authorizations.get_mut(&"auth".into()).unwrap();
    a.attempt = MergeAttemptState::Uncertain;
    a.claimed_by = Some("a".into());
    exec(&mut s, Actor::System, Command::ClaimMergeAuthorization { authorization_id: "auth".into(), remote_head: "head1".into(),
        remote_base: "main".into(), base_verified: true }).unwrap();
    let a = &s.merge_authorizations[&"auth".into()];
    assert_eq!((a.attempt, a.claimed_by.as_ref()), (MergeAttemptState::Claimed, None));
}
#[test]
fn a_hand_back_stored_before_merge_failure_reads_back_its_number_and_reason() {
    let body = merge_failed_text(7, "https://github.com/o/r/pull/7", "main", "its checks failed (lint).");
    assert_eq!(MergeFailure::of_stored_body(&body), Some(MergeFailure { number: 7, reason: "its checks failed (lint)".into() }));
    assert_eq!(MergeFailure::of_stored_body("The user asks you to resolve the conflicts"), None);
}
#[test]
fn alondra_says_it_could_not_merge_with_the_feedback_whatever_its_words() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    exec(&mut s, Actor::System, Command::SubmitFeedback { attachments: vec![], presentation_id: "d".into(), targets: pr_targets(),
        body: "Alondra no pudo fusionar la PR: falta una revisión".into(), instruction: Instruction::Conflicts,
        merge_failure: Some(MergeFailure { number: 3, reason: "review required".into() }) }).unwrap();
    assert_eq!(s.task_merge_failure(&"t".into()), Some((3, "review required".into())));
}
#[test]
fn feedback_worded_like_a_merge_failure_is_not_one() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    let body = merge_failed_text(3, "https://github.com/o/r/pull/3", "main", "review required");
    exec(&mut s, Actor::System, Command::SubmitFeedback { attachments: vec![], presentation_id: "d".into(), targets: pr_targets(),
        body: body.clone(), instruction: Instruction::Conflicts, merge_failure: None }).unwrap();
    assert_eq!(s.task_merge_failure(&"t".into()), None, "conflicts Alondra handed back are not a failed merge");
    let error = exec(&mut s, user(), Command::SubmitFeedback { attachments: vec![], presentation_id: "d".into(), targets: pr_targets(),
        body, instruction: Instruction::Changes, merge_failure: Some(MergeFailure { number: 3, reason: "review required".into() }) }).unwrap_err();
    assert_eq!((error.code.as_str(), error.subject.as_deref()), ("forbidden", Some("merge_failure")));
}
#[test]
fn a_claimed_attempt_of_a_superseded_delivery_does_not_hold_back_the_new_merge() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    authorize(&mut s);
    let a = s.merge_authorizations.get_mut(&"auth".into()).unwrap();
    a.attempt = MergeAttemptState::Claimed;
    a.claimed_by = Some("a".into());
    let again = |id: &str, presentation: &str, head: &str| Command::AuthorizeMerge { authorization_id: id.into(),
        presentation_id: presentation.into(), pr_id: "pr".into(), expected_head: head.into(), method: MergeMethod::Squash, despite_pending_message: false };
    reject_unchanged(&mut s, user(), again("auth-same", "d", "head1"), "delivery_uncertain");
    exec(&mut s, Actor::System, Command::ObservePrState { pr_id: "pr".into(), head: "head2".into(), base: "main".into(),
        state: PrState::Open, merged_head: None }).unwrap();
    present(&mut s, "d2", vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: "head2".into() }]);
    exec(&mut s, user(), again("auth2", "d2", "head2")).unwrap();
    assert_eq!(s.tasks[&"t".into()].state, TaskState::WaitingDependency);
}
#[test]
fn authorization_merge_and_completion_are_three_distinct_steps() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    authorize(&mut s);
    assert_eq!(s.pull_requests[&"pr".into()].state, PrState::Open);
    reject_unchanged(
        &mut s,
        Actor::System,
        Command::CompleteTask {
            task_id: "t".into(),
            presentation_id: "d".into(),
        },
        "merge_not_confirmed",
    );
    exec(
        &mut s,
        Actor::System,
        Command::ClaimMergeAuthorization {
            authorization_id: "auth".into(),
            remote_head: "head1".into(),
            remote_base: "main".into(),
            base_verified: true,
        },
    )
    .unwrap();
    reject_unchanged(
        &mut s,
        Actor::System,
        Command::ClaimMergeAuthorization {
            authorization_id: "auth".into(),
            remote_head: "head1".into(),
            remote_base: "main".into(),
            base_verified: true,
        },
        "delivery_uncertain",
    );
    exec(
        &mut s,
        Actor::System,
        Command::ObservePrState {
            pr_id: "pr".into(),
            head: "head1".into(),
            base: "main".into(),
            state: PrState::Merged,
            merged_head: Some("head1".into()),
        },
    )
    .unwrap();
    end_node(&mut s, "t");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done, "the observed merge of the authorized head completes it");
}
#[test]
fn head_push_invalidates_authorization_and_merge_external_does_not_accept() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    authorize(&mut s);
    exec(
        &mut s,
        Actor::System,
        Command::ObservePrState {
            pr_id: "pr".into(),
            head: "head2".into(),
            base: "main".into(),
            state: PrState::Open,
            merged_head: None,
        },
    )
    .unwrap();
    reject_unchanged(
        &mut s,
        Actor::System,
        Command::ClaimMergeAuthorization {
            authorization_id: "auth".into(),
            remote_head: "head2".into(),
            remote_base: "main".into(),
            base_verified: true,
        },
        "acceptance_stale",
    );
    assert!(s.interactions[&"d".into()].withdrawn, "the delivery behind the PR is withdrawn");

    assert!(!s.merge_authorizations[&"auth".into()].stands());
}
#[test]
fn lifetime_pr_survives_cancel_reopen_and_register_is_noop() {
    let mut s = fixture();
    register(&mut s);
    let before = s.clone();
    let again = exec(&mut s, agent(), Command::RegisterPr { task_id: "t".into(), pr_id: "pr".into(), host: "github.com".into(),
        repository: "owner/repo".into(), number: 1, head: "head1".into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
    assert_eq!(again.unwrap_err().code, "no_effect", "registering the same PR again is refused, never a second confirmation");
    assert_eq!(before, s);
    exec(
        &mut s,
        user(),
        Command::CancelTask {
            task_id: "t".into(), reason: None,},
    )
    .unwrap();
    exec(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::KeptByUser, agent_id: Some("a".into()) }).unwrap();
    exec(
        &mut s,
        user(),
        Command::ReopenTask {
            task_id: "t".into(),
        },
    )
    .unwrap();
    exec(&mut s, Actor::System, Command::AssignTask { task_id: "t".into(), agent_id: "a".into(), model: None }).unwrap();
    exec(
        &mut s,
        agent(),
        Command::RegisterPr {
            task_id: "t".into(),
            pr_id: "pr2".into(),
            host: "github.com".into(),
            repository: "owner/repo".into(),
            number: 2,
            head: "other".into(),
            base: "main".into(),
            allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
        },
    )
    .unwrap();
    assert_eq!(s.tasks[&"t".into()].pr_id, Some("pr".into()), "the first PR stays the task's");
}
/// A task that is open again, by whatever path, takes its Request back: a closed or cleared Request with open work
/// under it read as completed and hid the task from the Tasks list.
#[test]
fn a_request_closed_or_cleared_under_an_open_task_is_open_again() {
    for (closed, cleared, withdrawn) in [(true, false, false), (false, true, false), (true, true, true)] {
        let mut s = fixture();
        let request = s.requests.get_mut(&"r".into()).unwrap();
        (request.closed, request.cleared, request.withdrawn, request.answer) = (closed, cleared, withdrawn, Some("Done".into()));
        assert!(!s.tasks[&"t".into()].over());
        exec(&mut s, user(), Command::SetMergeMethod { method: MergeMethod::Rebase }).unwrap();
        let request = &s.requests[&"r".into()];
        assert_eq!((request.closed, request.cleared, request.withdrawn, request.answer.as_deref()), (false, false, false, None),
            "closed={closed} cleared={cleared}");
    }
}

#[test]
fn closed_request_prevents_reopening_its_terminal_task() {
    let mut s = fixture();
    exec(
        &mut s,
        user(),
        Command::CancelTask {
            task_id: "t".into(), reason: None,},
    )
    .unwrap();
    receipt(&mut s, "t");
    exec(
        &mut s,
        user(),
        Command::CloseRequest { covered_by: vec![], outcome: None,
            request_id: "r".into(),
            answer: None,
            withdrawn: false,
            title: None, headline: None, folded_into: None },
    )
    .unwrap();
    reject_unchanged(
        &mut s,
        user(),
        Command::ReopenTask {
            task_id: "t".into(),
        },
        "not_found",
    );
    assert!(s.requests[&"r".into()].closed);
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Cancelled);
}
fn orchestrator() -> Actor {
    Actor::Orchestrator { generation: 0 }
}
// spec: merged-delivery/schedule-merge/request-automatic-merge-is-refused
#[test]
fn only_the_user_chooses_automatic_merge_for_a_request() {
    let mut s = fixture();
    reject_unchanged(&mut s, orchestrator(), Command::CreateRequest { request_id: "o".into(), body: "Ship the fix".into(), auto_merge: true, maintenance: false, message: false }, "forbidden");
    exec(&mut s, orchestrator(), Command::CreateRequest { request_id: "o".into(), body: "Ship the fix".into(), auto_merge: false, maintenance: false, message: false }).unwrap();
    assert!(!s.requests[&"o".into()].auto_merge);
    exec(&mut s, user(), Command::CreateRequest { request_id: "u".into(), body: "Ship the fix".into(), auto_merge: true, maintenance: false, message: false }).unwrap();
    assert!(s.requests[&"u".into()].auto_merge);
}
#[test]
fn a_request_that_needed_no_task_closes_with_its_answer_title_or_withdrawal() {
    let mut s = fixture();
    exec(&mut s, user(), Command::CreateRequest { request_id: "q".into(), body: "Is main green?".into(), auto_merge: false, maintenance: false, message: false }).unwrap();
    reject_unchanged(&mut s, agent(), Command::CloseRequest { covered_by: vec![], outcome: None, request_id: "q".into(), answer: Some("Yes".into()), withdrawn: false, title: None, headline: None, folded_into: None }, "forbidden");
    reject_unchanged(&mut s, orchestrator(), Command::CloseRequest { covered_by: vec![], outcome: Some(CloseOutcome::Answered), request_id: "q".into(), answer: Some(" ".into()), withdrawn: false, title: None, headline: None, folded_into: None }, "invalid_input");
    exec(&mut s, orchestrator(), Command::CloseRequest { covered_by: vec![], outcome: Some(CloseOutcome::Answered), request_id: "q".into(), answer: Some("Main is green".into()),
        withdrawn: false, title: Some("CI status".into()), headline: None, folded_into: None }).unwrap();
    let closed = &s.requests[&"q".into()];
    assert!(closed.closed && !closed.withdrawn);
    assert_eq!((closed.answer.as_deref(), closed.title.as_deref()), (Some("Main is green"), Some("CI status")));
    exec(&mut s, user(), Command::CreateRequest { request_id: "w".into(), body: "Never mind".into(), auto_merge: false, maintenance: false, message: false }).unwrap();
    exec(&mut s, user(), Command::CloseRequest { covered_by: vec![], outcome: None, request_id: "w".into(), answer: None, withdrawn: true, title: None, headline: None, folded_into: None }).unwrap();
    assert!(s.requests[&"w".into()].withdrawn);
    reject_unchanged(&mut s, user(), Command::CloseRequest { covered_by: vec![], outcome: None, request_id: "r".into(), answer: None, withdrawn: true, title: None, headline: None, folded_into: None }, "task_not_active");
}
/// Every `alondra send` used to be a Request whose answer became a card for the user.
#[test]
fn a_maintenance_message_closes_without_a_card_unless_it_asked_for_an_answer() {
    let mut s = fixture();
    let cards = |s: &DomainState| s.interactions.values().filter(|i| i.recipient == Recipient::User).count();
    let info = |id: &str, request: &str| Command::PublishInformation {
        attachments: vec![], interaction_id: id.into(), scope: Scope::Orchestrator { request_id: Some(request.into()) },
        recipient: Recipient::User, body: "Done".into(), card: crate::CardSpec::derived(crate::CardKind::Know, "Done"),
    };
    exec(&mut s, user(), Command::CreateRequest { request_id: "m".into(), body: "Launch two more".into(), auto_merge: false, maintenance: true, message: false }).unwrap();
    let error = exec(&mut s, orchestrator(), info("m-info", "m")).unwrap_err();
    assert_eq!(error.code, "maintenance_request");
    assert!(error.message.contains("only when it asks for one"), "{error}");
    let closed = exec(&mut s, orchestrator(), Command::CloseRequest { covered_by: vec![], outcome: Some(CloseOutcome::Answered), request_id: "m".into(), answer: Some("Launched".into()),
        withdrawn: false, title: Some("Two more nodes".into()), headline: None, folded_into: None }).unwrap();
    assert_eq!(cards(&s), 0);
    assert!(!closed.effects.iter().any(|e| matches!(e, DomainEffect::NotifyUser { .. })));
    exec(&mut s, user(), Command::CreateRequest { request_id: "q".into(), body: "Is main green?".into(), auto_merge: false, maintenance: false, message: false }).unwrap();
    exec(&mut s, orchestrator(), Command::CloseRequest { covered_by: vec![], outcome: Some(CloseOutcome::Answered), request_id: "q".into(), answer: Some("Main is green".into()),
        withdrawn: false, title: None, headline: None, folded_into: None }).unwrap();
    assert_eq!(cards(&s), 1);
    exec(&mut s, user(), Command::CreateRequest { request_id: "q2".into(), body: "And now?".into(), auto_merge: false, maintenance: false, message: false }).unwrap();
    assert_eq!(exec(&mut s, orchestrator(), info("q2-info", "q2")).unwrap_err().code, "outcome_card",
        "the user hears the answer of their request from Alondra, never a second time from the orchestrator");
    assert_eq!(cards(&s), 1);
}
#[test]
fn the_orchestrator_names_a_request_with_a_short_title() {
    let mut s = fixture();
    reject_unchanged(&mut s, agent(), Command::TitleRequest { request_id: "r".into(), title: "Mine".into() }, "forbidden");
    reject_unchanged(&mut s, orchestrator(), Command::TitleRequest { request_id: "r".into(), title: " ".into() }, "invalid_input");
    reject_unchanged(&mut s, orchestrator(), Command::TitleRequest { request_id: "r".into(), title: "x".repeat(61) }, "invalid_input");
    reject_unchanged(&mut s, orchestrator(), Command::TitleRequest { request_id: "missing".into(), title: "X".into() }, "not_found");
    exec(&mut s, orchestrator(), Command::TitleRequest { request_id: "r".into(), title: "x".repeat(60) }).unwrap();
    exec(&mut s, orchestrator(), Command::TitleRequest { request_id: "r".into(), title: "Conflicts before push".into() }).unwrap();
    assert_eq!(s.requests[&"r".into()].title.as_deref(), Some("Conflicts before push"));
}
fn task_in(request: &str, id: &str) -> Command {
    Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: id.into(), request_id: request.into(), title: id.into(), agent_id: None,
        review_prs: false, dependencies: Default::default(), stack: None,
        launch: Some(crate::LaunchPlan::new("node", "/tmp")), }
}
#[test]
fn a_task_never_exists_without_its_launch_plan() {
    let mut s = fixture();
    exec(&mut s, user(), Command::CreateRequest { request_id: "weekly".into(), body: "Weekly improvement".into(), auto_merge: false, maintenance: false, message: false }).unwrap();
    let mut planless = task_in("weekly", "registry");
    if let Command::CreateTask { launch, .. } = &mut planless {
        *launch = None;
    }
    let before = s.clone();
    let error = exec(&mut s, orchestrator(), planless).unwrap_err();
    assert_eq!((error.code.as_str(), error.subject.as_deref()), ("launch_plan_required", Some("launch")));
    assert!(error.message.contains("name and cwd"), "{error}");
    assert_eq!(s, before, "no task is left behind");
    let mut folderless = task_in("weekly", "registry");
    if let Command::CreateTask { launch: Some(plan), .. } = &mut folderless {
        plan.cwd = "  ".into();
    }
    let error = exec(&mut s, orchestrator(), folderless).unwrap_err();
    assert_eq!((error.code.as_str(), error.subject.as_deref()), ("launch_plan_required", Some("launch.cwd")));
    exec(&mut s, orchestrator(), task_in("weekly", "registry")).unwrap();
    assert!(s.tasks.contains_key(&"registry".into()));
}
#[test]
fn only_the_orchestrator_creates_tasks() {
    let mut s = fixture();
    exec(&mut s, user(), Command::CreateRequest { request_id: "two".into(), body: "Two things".into(), auto_merge: false, maintenance: false, message: false }).unwrap();
    reject_unchanged(&mut s, user(), task_in("two", "mine"), "forbidden");
    reject_unchanged(&mut s, agent(), task_in("two", "mine"), "forbidden");
    reject_unchanged(&mut s, Actor::System, task_in("two", "mine"), "forbidden");
    exec(&mut s, orchestrator(), task_in("two", "mine")).unwrap();
}
#[test]
fn a_request_needs_its_title_before_it_gets_a_second_task() {
    let mut s = fixture();
    exec(&mut s, user(), Command::CreateRequest { request_id: "two".into(), body: "Two things".into(), auto_merge: false, maintenance: false, message: false }).unwrap();
    exec(&mut s, orchestrator(), task_in("two", "first")).unwrap();
    let error = exec(&mut s, orchestrator(), task_in("two", "second")).unwrap_err();
    assert_eq!((error.code.as_str(), error.subject.as_deref()), ("request_title_required", Some("request.title")));
    assert!(error.message.contains("title_request"), "{error}");
    assert!(!s.tasks.contains_key(&"second".into()));
    exec(&mut s, orchestrator(), Command::TitleRequest { request_id: "two".into(), title: "Two things".into() }).unwrap();
    exec(&mut s, orchestrator(), task_in("two", "second")).unwrap();
    assert!(s.tasks.contains_key(&"second".into()));
}
#[test]
fn a_manager_retitles_a_task_and_moves_its_revision() {
    let mut s = fixture();
    let before = s.tasks[&"t".into()].revision;
    reject_unchanged(&mut s, agent(), Command::RetitleTask { task_id: "t".into(), title: "Mine".into() }, "forbidden");
    reject_unchanged(&mut s, orchestrator(), Command::RetitleTask { task_id: "t".into(), title: "".into() }, "invalid_input");
    reject_unchanged(&mut s, orchestrator(), Command::RetitleTask { task_id: "missing".into(), title: "X".into() }, "not_found");
    exec(&mut s, orchestrator(), Command::RetitleTask { task_id: "t".into(), title: "Editor colours".into() }).unwrap();
    assert_eq!(s.tasks[&"t".into()].title, "Editor colours");
    assert!(s.tasks[&"t".into()].revision > before);
}
#[test]
fn only_its_author_withdraws_an_open_question_which_then_neither_blocks_nor_takes_an_answer() {
    let mut s = fixture();
    let option = QuestionOption { id: "yes".into(), label: "Yes".into(), description: None };
    exec(&mut s, agent(), Command::AskQuestion { attachments: vec![], interaction_id: "q".into(), scope: Scope::Task { task_id: "t".into() },
        recipient: Recipient::User, body: "Ship?".into(), blocking: true, options: vec![option.clone()], card: crate::CardSpec::derived(crate::CardKind::Provide, "Answer the question") }).unwrap();
    assert_eq!(s.tasks[&"t".into()].state, TaskState::NeedsYou);
    reject_unchanged(&mut s, user(), Command::Withdraw { interaction_id: "q".into() }, "forbidden");
    reject_unchanged(&mut s, orchestrator(), Command::Withdraw { interaction_id: "q".into() }, "forbidden");
    exec(&mut s, agent(), Command::Withdraw { interaction_id: "q".into() }).unwrap();
    assert!(s.interactions[&"q".into()].withdrawn);
    assert_ne!(s.tasks[&"t".into()].state, TaskState::NeedsYou, "a withdrawn question no longer blocks");
    let action = inbox_items(&s).iter()
        .find(|i| matches!(&i.subject, InboxSubject::Interaction { interaction_id, .. } if interaction_id.0 == "q"))
        .map(|i| i.available_actions[0].clone());
    assert_eq!(action.map(|a| (a.enabled, a.disabled_reason)), Some((false, Some("withdrawn".into()))));
    reject_unchanged(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: "q".into(), option_id: "yes".into(),
        inputs: BTreeMap::new() }, "withdrawn");
    exec(&mut s, agent(), Command::AskQuestion { attachments: vec![], interaction_id: "q2".into(), scope: Scope::Task { task_id: "t".into() },
        recipient: Recipient::User, body: "Again?".into(), blocking: false, options: vec![option], card: crate::CardSpec::derived(crate::CardKind::Provide, "Answer the question") }).unwrap();
    exec(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: "q2".into(), option_id: "yes".into(),
        inputs: BTreeMap::new() }).unwrap();
    reject_unchanged(&mut s, agent(), Command::Withdraw { interaction_id: "q2".into() }, "question_already_answered");
    exec(&mut s, orchestrator(), Command::AskQuestion { attachments: vec![], interaction_id: "oq".into(),
        scope: Scope::Orchestrator { request_id: Some("r".into()) }, recipient: Recipient::User, body: "Scope?".into(), blocking: false,
        options: vec![QuestionOption { id: "a".into(), label: "A".into(), description: None }], card: crate::CardSpec::derived(crate::CardKind::Provide, "Answer the question") }).unwrap();
    exec(&mut s, orchestrator(), Command::Withdraw { interaction_id: "oq".into() }).unwrap();
    assert!(s.interactions[&"oq".into()].withdrawn);
}
fn answered_card(s: &mut DomainState, id: &str, text: &str) {
    exec(s, agent(), Command::AskQuestion { attachments: vec![], interaction_id: id.into(), scope: Scope::Task { task_id: "t".into() },
        recipient: Recipient::User, body: "Which name?".into(), blocking: false, options: vec![],
        card: crate::CardSpec::derived(crate::CardKind::Provide, "Name the release") }).unwrap();
    exec(s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: id.into(), option_id: String::new(),
        inputs: BTreeMap::from([(ANSWER_TEXT.to_owned(), InputValue::Text(text.into()))]) }).unwrap();
}
#[test]
fn withdrawing_an_answered_card_gives_back_its_answer() {
    let mut s = fixture();
    answered_card(&mut s, "q", "Call it Atlas");
    let refusal = exec(&mut s, agent(), Command::Withdraw { interaction_id: "q".into() }).unwrap_err();
    assert_eq!((refusal.code.as_str(), refusal.subject.as_deref()), ("question_already_answered", Some("interaction_id")));
    assert!(refusal.message.contains("Card q is already answered: Call it Atlas"), "{}", refusal.message);
}
#[test]
fn replacing_an_answered_card_gives_back_its_answer() {
    let mut s = fixture();
    answered_card(&mut s, "q", "Call it Atlas");
    let mut card = crate::CardSpec::derived(crate::CardKind::Provide, "Name the release");
    card.replaces = Some("q".into());
    let refusal = exec(&mut s, agent(), Command::AskQuestion { attachments: vec![], interaction_id: "q-again".into(),
        scope: Scope::Task { task_id: "t".into() }, recipient: Recipient::User, body: "Which name?".into(), blocking: false,
        options: vec![], card }).unwrap_err();
    assert_eq!((refusal.code.as_str(), refusal.subject.as_deref()), ("already_answered", Some("card.replaces")));
    assert!(refusal.message.contains("Card q is already answered: Call it Atlas"), "{}", refusal.message);
}
#[test]
fn a_node_is_told_an_answer_only_of_its_own_answered_card() {
    let mut s = fixture();
    answered_card(&mut s, "answered", "Call it Atlas");
    exec(&mut s, agent(), Command::AskQuestion { attachments: vec![], interaction_id: "open".into(), scope: Scope::Task { task_id: "t".into() },
        recipient: Recipient::User, body: "Which color?".into(), blocking: false, options: vec![],
        card: crate::CardSpec::derived(crate::CardKind::Provide, "Pick a color") }).unwrap();
    exec(&mut s, orchestrator(), Command::AskQuestion { attachments: vec![], interaction_id: "theirs".into(),
        scope: Scope::Orchestrator { request_id: Some("r".into()) }, recipient: Recipient::User, body: "Scope?".into(), blocking: false,
        options: vec![], card: crate::CardSpec::derived(crate::CardKind::Provide, "Answer the question") }).unwrap();
    exec(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: "theirs".into(), option_id: String::new(),
        inputs: BTreeMap::from([(ANSWER_TEXT.to_owned(), InputValue::Text("All of it".into()))]) }).unwrap();
    let tell = |answers: &str| Command::TellNode { task_id: "t".into(), text: "Answer".into(), from_user: true, answers: Some(answers.into()) };
    for card in ["open", "theirs", "missing"] {
        let before = s.clone();
        let refusal = exec(&mut s, Actor::System, tell(card)).unwrap_err();
        assert_eq!((refusal.code.as_str(), refusal.subject.as_deref()), ("invalid_input", Some("answers")), "{card}");
        assert_eq!(s, before, "{card}");
    }
    assert_eq!(exec(&mut s, Actor::System, tell("answered")).unwrap_err().code, "conflict", "its own answered card passes, to the node it has");
}
#[test]
fn document_revision_invalidates_entire_joint_delivery() {
    let mut s = fixture();
    exec(
        &mut s,
        agent(),
        Command::CreateDocument {
            task_id: "t".into(),
            document_id: "doc".into(),
            title: "Design".into(),
            revision_id: "v1".into(),
            content_digest: "a".repeat(64),
            content_reference: "https://example.org/design".into(),
            role: "result".into(),
        },
    )
    .unwrap();
    let targets = vec![
        text()[0].clone(),
        DeliveryTarget::DocumentRevision {
            document_id: "doc".into(),
            revision_id: "v1".into(),
        },
    ];
    present(&mut s, "d", targets.clone());
    exec(
        &mut s,
        user(),
        Command::DecideDocumentReview {
            task_id: "t".into(),
            document_id: "doc".into(),
            revision_id: "v1".into(),
            accepted: true,
        },
    )
    .unwrap();
    reject_unchanged(
        &mut s,
        Actor::System,
        Command::CompleteTask {
            task_id: "t".into(),
            presentation_id: "d".into(),
        },
        "acceptance_missing",
    );
    exec(
        &mut s,
        agent(),
        Command::ReviseDocument {
            task_id: "t".into(),
            document_id: "doc".into(),
            revision_id: "v2".into(),
            content_digest: "b".repeat(64),
            content_reference: "https://example.org/design".into(),
        },
    )
    .unwrap();
    reject_unchanged(
        &mut s,
        user(),
        Command::AcceptDelivery {
            presentation_id: "d".into(),
            targets,
        },
        "acceptance_stale",
    );
    assert_eq!(s.document_revisions.len(), 2);
    assert_ne!(s.tasks[&"t".into()].state, TaskState::Done);
}
#[test]
fn only_a_manager_can_link_another_tasks_document() {
    let mut s = fixture();
    exec(
        &mut s,
        Actor::System,
        Command::RegisterAgent {
            agent_id: "b".into(),
            name: "Instance B".into(), at: 0
        },
    )
    .unwrap();
    exec(
        &mut s,
        orchestrator(),
        Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "t2".into(),
            request_id: "r".into(),
            title: "Second task".into(),
            agent_id: Some("b".into()),
            review_prs: false,
            dependencies: BTreeSet::new(),
            stack: None,
            launch: Some(crate::LaunchPlan::new("node", "/tmp")),
        },
    )
    .unwrap();
    exec(
        &mut s,
        agent(),
        Command::CreateDocument {
            task_id: "t".into(),
            document_id: "doc".into(),
            title: "Private draft".into(),
            revision_id: "v1".into(),
            content_digest: "a".repeat(64),
            content_reference: "files/draft".into(),
            role: "result".into(),
        },
    )
    .unwrap();
    reject_unchanged(
        &mut s,
        Actor::Agent {
            agent_id: "b".into(),
        },
        Command::LinkTaskDocument {
            task_id: "t2".into(),
            document_id: "doc".into(),
            role: "result".into(),
        },
        "forbidden",
    );
    assert!(!s.tasks[&"t2".into()].documents.contains_key(&"doc".into()));
    exec(
        &mut s,
        user(),
        Command::LinkTaskDocument {
            task_id: "t2".into(),
            document_id: "doc".into(),
            role: "shared".into(),
        },
    )
    .unwrap();
    assert!(s.tasks[&"t2".into()].documents.contains_key(&"doc".into()));
}
#[test]
fn sole_document_review_accepts_exact_final_delivery() {
    let mut s = fixture();
    exec(
        &mut s,
        agent(),
        Command::CreateDocument {
            task_id: "t".into(),
            document_id: "doc".into(),
            title: "Design".into(),
            revision_id: "v1".into(),
            content_digest: "a".repeat(64),
            content_reference: "files/design".into(),
            role: "result".into(),
        },
    )
    .unwrap();
    present(
        &mut s,
        "d",
        vec![DeliveryTarget::DocumentRevision {
            document_id: "doc".into(),
            revision_id: "v1".into(),
        }],
    );
    exec(
        &mut s,
        user(),
        Command::DecideDocumentReview {
            task_id: "t".into(),
            document_id: "doc".into(),
            revision_id: "v1".into(),
            accepted: true,
        },
    )
    .unwrap();
    end_node(&mut s, "t");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done);
}

#[test]
fn accepting_a_text_delivery_moves_the_task_to_closing_and_asks_its_node_to_clean_up() {
    let mut state = fixture();
    present(&mut state, "final", text());
    let accepted = exec(&mut state, user(), Command::AcceptDelivery {
        presentation_id: "final".into(), targets: text(),
    }).unwrap();
    assert_eq!(state.tasks[&"t".into()].state, TaskState::Closing);
    assert_eq!(state.tasks[&"t".into()].wrap_up.asked_at, Some(state.revision));
    assert_eq!(accepted.effects, vec![DomainEffect::NotifyAgent { agent_id: "a".into(), task_id: Some("t".into()),
        interaction_id: None, message: cleanup_request("Result", &"t".into(), &[]) }]);
    end_node(&mut state, "t");
    assert_eq!(state.tasks[&"t".into()].state, TaskState::Done);
}
#[test]
fn a_task_left_closing_by_an_older_daemon_completes_with_the_next_command() {
    let mut state = fixture();
    present(&mut state, "final", text());
    exec(&mut state, user(), Command::AcceptDelivery {
        presentation_id: "final".into(), targets: text(),
    }).unwrap();
    state.tasks.get_mut(&"t".into()).unwrap().state = TaskState::Closing;
    exec(&mut state, Actor::System, Command::ReviewWaits).unwrap();
    end_node(&mut state, "t");
    assert_eq!(state.tasks[&"t".into()].state, TaskState::Done);
}
/// The release of 0.2.51: the node asked whether to merge its PR, the PR merged, and the final
/// delivery the user accepted named only the published tag.
#[test]
fn an_accepted_text_delivery_whose_registered_pr_merged_closes_its_node() {
    let mut state = fixture();
    register(&mut state);
    merged_by_someone_else(&mut state);
    present(&mut state, "final", text());
    let accepted = exec(&mut state, user(), Command::AcceptDelivery { presentation_id: "final".into(), targets: text() }).unwrap();
    let task = &state.tasks[&"t".into()];
    assert!(state.finished(task), "the accepted delivery is settled");
    assert_eq!((task.state, task.wrap_up.asked_at), (TaskState::Closing, Some(state.revision)));
    assert_eq!(accepted.effects, vec![DomainEffect::NotifyAgent { agent_id: "a".into(), task_id: Some("t".into()),
        interaction_id: None, message: cleanup_request("Result", &"t".into(), &[]) }]);
    end_node(&mut state, "t");
    assert_eq!(state.tasks[&"t".into()].state, TaskState::Done);
}
#[test]
fn a_presented_pr_closed_after_the_user_accepted_it_closes_the_node() {
    let mut state = fixture();
    register(&mut state);
    present(&mut state, "d", pr_targets());
    exec(&mut state, user(), Command::AcceptDelivery { presentation_id: "d".into(), targets: pr_targets() }).unwrap();
    assert_eq!((state.tasks[&"t".into()].state, state.tasks[&"t".into()].wrap_up.asked_at), (TaskState::WaitingDependency, None), "Alondra merges it first");
    exec(&mut state, Actor::System, Command::ObservePrState { pr_id: "pr".into(), head: "head1".into(), base: "main".into(),
        state: PrState::Closed, merged_head: None }).unwrap();
    assert!(state.tasks[&"t".into()].wrap_up.asked_at.is_some(), "nothing will merge it, so the node is asked to clean up");
    end_node(&mut state, "t");
    assert_eq!(state.tasks[&"t".into()].state, TaskState::Done);
}
/// Every task in Closing either waits for its node to clean up and be closed, for Alondra to
/// close the node of a cancelled task, or for an open PR that Alondra merges or GitHub settles.
#[test]
fn no_task_stays_closing_without_a_way_out() {
    let closing_has_a_way_out = |s: &DomainState| {
        let t = &s.tasks[&"t".into()];
        t.state != TaskState::Closing
            || (s.in_cleanup(t) && s.wraps_up(t))
            || (t.ending == Some(TaskEnding::Cancelling) && t.wrap_up.close_cancelled)
            || t.pr_id.as_ref().is_some_and(|pr| s.pull_requests[pr].state == PrState::Open)
    };
    for presented in [false, true] {
        for end in [PrState::Open, PrState::Merged, PrState::Closed] {
            for accept in [false, true] {
                let mut s = fixture();
                register(&mut s);
                let observe = |s: &mut DomainState| {
                    exec(s, Actor::System, Command::ObservePrState { pr_id: "pr".into(), head: "head1".into(), base: "main".into(),
                        state: end, merged_head: (end == PrState::Merged).then(|| "head1".into()) }).unwrap();
                };
                let targets = if presented { pr_targets() } else { text() };
                if !presented && end != PrState::Open {
                    observe(&mut s);
                }
                let shown = exec(&mut s, agent(), Command::PresentResult {
                    checklist: Vec::new(),
                    attachments: vec![], task_id: "t".into(), interaction_id: "d".into(), body: "Result ready".into(),
                    targets: targets.clone(), is_final: true, nothing_to_review: false, card: crate::CardSpec::delivery("Review the result", &[], true),
                });
                if shown.is_err() {
                    assert!(!presented && end == PrState::Open, "only an open PR left out of the delivery is refused");
                    continue;
                }
                if accept {
                    exec(&mut s, user(), Command::AcceptDelivery { presentation_id: "d".into(), targets }).unwrap();
                }
                if presented && end != PrState::Open {
                    observe(&mut s);
                }
                exec(&mut s, Actor::System, Command::ReviewWaits).unwrap();
                assert!(closing_has_a_way_out(&s), "presented={presented} {end:?} accepted={accept}: {:?}", s.tasks[&"t".into()]);
            }
        }
    }
}
#[test]
fn cross_task_delivery_and_dependency_cycle_roll_back() {
    let mut s = fixture();
    present(&mut s, "d", text());
    register_b(&mut s);
    exec(
        &mut s,
        orchestrator(),
        Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "t2".into(),
            request_id: "r".into(),
            title: "Other".into(),
            agent_id: Some("b".into()),
            review_prs: false,
            dependencies: BTreeSet::from(["t".into()]),
            stack: None,
            launch: Some(crate::LaunchPlan::new("node", "/tmp")),
        },
    )
    .unwrap();
    reject_unchanged(
        &mut s,
        user(),
        Command::SetDependencies {
            task_id: "t".into(),
            dependencies: BTreeSet::from(["t2".into()]),
            stack: None, reason: None,},
        "dependency_cycle",
    );
    reject_unchanged(
        &mut s,
        agent_b(),
        Command::CompleteTask {
            task_id: "t2".into(),
            presentation_id: "d".into(),
        },
        "forbidden",
    );
    reject_unchanged(
        &mut s,
        agent_b(),
        Command::StartTask {
            task_id: "t2".into(),
        },
        "dependency_not_done",
    );
}
fn second(agent_id: Option<&str>) -> Command {
    Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: "t2".into(),
        request_id: "r".into(),
        title: "Second".into(),
        agent_id: agent_id.map(Into::into),
        review_prs: false,
        dependencies: BTreeSet::new(),
        stack: None,
        launch: Some(crate::LaunchPlan::new("node", "/tmp")),
    }
}
#[test]
fn an_agent_works_on_one_task_until_it_ends() {
    let mut s = fixture();
    reject_unchanged(&mut s, orchestrator(), second(Some("a")), "agent_busy");
    exec(&mut s, orchestrator(), second(None)).unwrap();
    let take = Command::AssignTask { task_id: "t2".into(), agent_id: "a".into(), model: None };
    reject_unchanged(&mut s, user(), take.clone(), "agent_busy");
    assert_eq!(exec(&mut s, user(), Command::AssignTask { task_id: "t".into(), agent_id: "a".into(), model: None }).unwrap_err().code, "no_effect",
        "the node already has its own task");
    exec(&mut s, user(), Command::CancelTask { task_id: "t".into(), reason: None }).unwrap();
    exec(&mut s, user(), take).unwrap();
    assert_eq!(s.tasks[&"t2".into()].agent_id, Some("a".into()), "a node whose task ended takes the next one");
    receipt(&mut s, "t");
    exec(&mut s, user(), Command::ReopenTask { task_id: "t".into() }).unwrap();
    assert_eq!(
        (s.tasks[&"t".into()].state, s.tasks[&"t".into()].agent_id.clone()),
        (TaskState::NotStarted, None),
        "a reopened task whose node moved on waits for another node"
    );
    assert_eq!(busy_with(&s, &"a".into(), &"t".into()).map(|t| t.id.0.as_str()), Some("t2"));
}
#[test]
fn an_assignment_records_the_model_and_who_chose_it_and_old_records_still_load() {
    let mut s = fixture();
    let launched = TaskModel { model: "opus".into(), chosen_by: ModelChooser::Orchestrator };
    exec(&mut s, user(), Command::AssignTask { task_id: "t".into(), agent_id: "a".into(), model: Some(launched.clone()) }).unwrap();
    assert_eq!(s.tasks[&"t".into()].model, Some(launched.clone()));
    assert_eq!(exec(&mut s, user(), Command::AssignTask { task_id: "t".into(), agent_id: "a".into(), model: None }).unwrap_err().code, "no_effect");
    assert_eq!(s.tasks[&"t".into()].model, Some(launched.clone()), "an assignment that names no model keeps the one recorded");

    let saved = serde_json::to_value(&s).unwrap();
    assert_eq!(saved["tasks"]["t"]["model"], serde_json::json!({"model": "opus", "chosen_by": "orchestrator"}));
    let mut old = saved.clone();
    old["tasks"]["t"].as_object_mut().unwrap().remove("model");
    let loaded: DomainState = serde_json::from_value(old).unwrap();
    assert_eq!(loaded.tasks[&"t".into()].model, None, "state saved before models were recorded loads without one");
    assert_eq!(serde_json::from_value::<DomainState>(saved).unwrap().tasks[&"t".into()].model, Some(launched));

    let old_event = serde_json::json!({"kind": "assign_task", "task_id": "t", "agent_id": "a"});
    let command: Command = serde_json::from_value(old_event).unwrap();
    assert_eq!(command, Command::AssignTask { task_id: "t".into(), agent_id: "a".into(), model: None });
}
#[test]
fn state_saved_with_several_open_tasks_on_one_agent_still_loads() {
    let mut s = fixture();
    exec(&mut s, orchestrator(), second(None)).unwrap();
    s.tasks.get_mut(&"t2".into()).unwrap().agent_id = Some("a".into());
    s.validate().unwrap();
    assert_eq!(exec(&mut s, agent(), Command::StartTask { task_id: "t2".into() }).unwrap_err().code, "no_effect");
    exec(&mut s, orchestrator(), Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "t3".into(), request_id: "r".into(), title: "Third".into(),
        agent_id: None, review_prs: false, dependencies: BTreeSet::new(), stack: None,
        launch: Some(crate::LaunchPlan::new("node", "/tmp")), }).unwrap();
    reject_unchanged(&mut s, user(), Command::AssignTask { task_id: "t3".into(), agent_id: "a".into(), model: None }, "agent_busy");
}
#[test]
fn old_epoch_revision_generation_and_actor_rejected() {
    let mut s = fixture();
    let before = s.clone();
    let mut e = CommandEnvelope {
        protocol_version: 1,
        data_epoch: s.data_epoch.clone(),
        command_id: "x".into(),
        expected_revision: s.revision,
        command: Command::StartTask {
            task_id: "t".into(),
        },
    };
    assert_eq!(
        s.execute(&agent(), &e).unwrap_err().code,
        "incompatible_protocol"
    );
    e.protocol_version = 2;
    e.data_epoch = "old".into();
    assert_eq!(s.execute(&agent(), &e).unwrap_err().code, "stale_epoch");
    assert_eq!(s, before);
    exec(
        &mut s,
        Actor::System,
        Command::AdvanceOrchestratorGeneration { generation: 2 },
    )
    .unwrap();
    reject_unchanged(
        &mut s,
        Actor::Orchestrator { generation: 1 },
        Command::StartTask {
            task_id: "t".into(),
        },
        "stale_generation",
    );
    reject_unchanged(
        &mut s,
        Actor::Agent {
            agent_id: "foreign".into(),
        },
        Command::CompleteTask {
            task_id: "t".into(),
            presentation_id: "d".into(),
        },
        "forbidden",
    );
}
#[test]
fn question_explicitly_linked_to_pr_keeps_identity_and_answer() {
    let mut s = fixture();
    exec(
        &mut s,
        agent(),
        Command::AskQuestion {
            attachments: vec![],
            interaction_id: "q".into(),
            scope: Scope::Task {
                task_id: "t".into(),
            },
            recipient: Recipient::User,
            body: "Choose".into(),
            blocking: true,
            options: vec![QuestionOption {
                id: "ok".into(),
                label: "Okay".into(),
                description: None,
            }], card: crate::CardSpec::derived(crate::CardKind::Provide, "Answer the question"),
        },
    )
    .unwrap();
    register(&mut s);
    exec(
        &mut s,
        agent(),
        Command::CreateDocument {
            task_id: "t".into(),
            document_id: "doc".into(),
            title: "Design".into(),
            revision_id: "v1".into(),
            content_digest: "a".repeat(64),
            content_reference: "files/design".into(),
            role: "result".into(),
        },
    )
    .unwrap();
    exec(
        &mut s,
        agent(),
        Command::LinkInteractionSubject {
            interaction_id: "q".into(),
            subject: InteractionSubject::PullRequest { pr_id: "pr".into() },
        },
    )
    .unwrap();
    reject_unchanged(
        &mut s,
        agent(),
        Command::LinkInteractionSubject {
            interaction_id: "q".into(),
            subject: InteractionSubject::DocumentReview {
                document_id: "doc".into(),
                revision_id: "v1".into(),
            },
        },
        "subject_already_linked",
    );
    exec(
        &mut s,
        user(),
        Command::AnswerQuestion {
            attachments: vec![],
            interaction_id: "q".into(),
            option_id: "ok".into(),
            inputs: BTreeMap::new(),
        },
    )
    .unwrap();
    assert_eq!(inbox_items(&s).iter().map(|item| item.id.as_str()).collect::<Vec<_>>(), ["interaction:q"],
        "a question about a PR is a card of its own, never a group under the PR");
    assert!(matches!(
        s.interactions[&"q".into()].payload,
        InteractionPayload::Question {
            answer: Some(_),
            ..
        }
    ));
}

#[test]
fn recipient_scope_and_generation_preserve_logical_coordination() {
    let mut s = fixture();
    exec(
        &mut s,
        Actor::System,
        Command::AdvanceOrchestratorGeneration { generation: 1 },
    )
    .unwrap();
    exec(
        &mut s,
        agent(),
        Command::AskQuestion {
            attachments: vec![],
            interaction_id: "to-orch".into(),
            scope: Scope::Task {
                task_id: "t".into(),
            },
            recipient: Recipient::Orchestrator,
            body: "Need coordination".into(),
            blocking: true,
            options: vec![QuestionOption {
                id: "ok".into(),
                label: "Proceed".into(),
                description: None,
            }], card: crate::CardSpec::derived(crate::CardKind::Provide, "Answer the question"),
        },
    )
    .unwrap();
    reject_unchanged(
        &mut s,
        user(),
        Command::AnswerQuestion {
            attachments: vec![],
            interaction_id: "to-orch".into(),
            option_id: "ok".into(),
            inputs: BTreeMap::new(),
        },
        "forbidden",
    );
    exec(
        &mut s,
        Actor::System,
        Command::AdvanceOrchestratorGeneration { generation: 2 },
    )
    .unwrap();
    exec(
        &mut s,
        Actor::Orchestrator { generation: 2 },
        Command::AnswerQuestion {
            attachments: vec![],
            interaction_id: "to-orch".into(),
            option_id: "ok".into(),
            inputs: BTreeMap::new(),
        },
    )
    .unwrap();
    assert_eq!(
        s.interactions[&"to-orch".into()].scope,
        Scope::Task {
            task_id: "t".into()
        }
    );
    exec(
        &mut s,
        Actor::Orchestrator { generation: 2 },
        Command::AskQuestion {
            attachments: vec![],
            interaction_id: "coord".into(),
            scope: Scope::Orchestrator {
                request_id: Some("r".into()),
            },
            recipient: Recipient::User,
            body: "Coordinate work".into(),
            blocking: true,
            options: vec![QuestionOption {
                id: "ok".into(),
                label: "Okay".into(),
                description: None,
            }], card: crate::CardSpec::derived(crate::CardKind::Provide, "Answer the question"),
        },
    )
    .unwrap();
    assert_eq!(s.tasks.len(), 1);
    exec(
        &mut s,
        user(),
        Command::AnswerQuestion {
            attachments: vec![],
            interaction_id: "coord".into(),
            option_id: "ok".into(),
            inputs: BTreeMap::new(),
        },
    )
    .unwrap();
}

#[test]
fn reassign_fences_old_agent_and_preserves_historical_author() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    authorize(&mut s);
    exec(
        &mut s,
        Actor::System,
        Command::RegisterAgent {
            agent_id: "b".into(),
            name: "Instance B".into(), at: 0
        },
    )
    .unwrap();
    exec(
        &mut s,
        user(),
        Command::AssignTask {
            task_id: "t".into(),
            agent_id: "b".into(), model: None
        },
    )
    .unwrap();
    reject_unchanged(
        &mut s,
        agent(),
        Command::RegisterPr {
            task_id: "t".into(),
            pr_id: "pr".into(),
            host: "github.com".into(),
            repository: "owner/repo".into(),
            number: 1,
            head: "head1".into(),
            base: "main".into(),
            allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
        },
        "not_assigned",
    );
    assert_eq!(
        s.interactions[&"d".into()].author,
        Author::Agent {
            agent_id: "a".into()
        }
    );
    reject_unchanged(
        &mut s,
        Actor::System,
        Command::CompleteTask {
            task_id: "t".into(),
            presentation_id: "d".into(),
        },
        "acceptance_missing",
    );
}

#[test]
fn review_off_records_no_pr_decision_and_an_external_merge_completes() {
    let mut s = fixture();
    s.tasks.get_mut(&"t".into()).unwrap().review_prs = false;
    register(&mut s);
    present(&mut s, "d", pr_targets());
    assert!(s.pull_requests[&"pr".into()].review.is_none());
    exec(
        &mut s,
        Actor::System,
        Command::ObservePrState {
            pr_id: "pr".into(),
            head: "head1".into(),
            base: "main".into(),
            state: PrState::Merged,
            merged_head: Some("head1".into()),
        },
    )
    .unwrap();
    assert!(s.pull_requests[&"pr".into()].review.is_none());
    end_node(&mut s, "t");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done);
}

#[test]
fn partial_delivery_and_unread_information_do_not_replace_final_or_block() {
    let mut s = fixture();
    present(&mut s, "d", text());
    exec(
        &mut s,
        agent(),
        Command::PresentResult {
            checklist: Vec::new(),
            attachments: vec![],
            task_id: "t".into(),
            interaction_id: "partial".into(),
            body: "Supplementary partial".into(),
            targets: text(),
            is_final: false, nothing_to_review: false, card: crate::CardSpec::delivery("Review the result", &[], true),
        },
    )
    .unwrap();
    exec(
        &mut s,
        Actor::System,
        Command::PublishInformation {
            attachments: vec![],
            interaction_id: "info".into(),
            scope: Scope::Task {
                task_id: "t".into(),
            },
            recipient: Recipient::User,
            body: "Unread news".into(), card: crate::CardSpec::derived(crate::CardKind::Know, "Read the update"),
        },
    )
    .unwrap();
    assert_eq!(s.tasks[&"t".into()].final_presentation, Some("d".into()));
    exec(
        &mut s,
        user(),
        Command::AcceptDelivery {
            presentation_id: "d".into(),
            targets: text(),
        },
    )
    .unwrap();
    end_node(&mut s, "t");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done);
}

#[test]
fn free_text_response_with_or_without_options_and_attachment_bounds() {
    let mut s = fixture();
    let attachment = AttachmentRef {
        id: "file-1".into(),
        name: "Review.pdf".into(),
        content_digest: "a".repeat(64),
        content_reference: "files/file-1".into(),
        bytes: 42,
    };
    exec(
        &mut s,
        agent(),
        Command::AskQuestion {
            attachments: vec![attachment.clone()],
            interaction_id: "q".into(),
            scope: Scope::Task {
                task_id: "t".into(),
            },
            recipient: Recipient::User,
            body: "Review attachment".into(),
            blocking: true,
            options: vec![], card: crate::CardSpec::derived(crate::CardKind::Provide, "Answer the question"),
        },
    )
    .unwrap();
    exec(
        &mut s,
        user(),
        Command::AnswerQuestion {
            attachments: vec![attachment.clone()],
            interaction_id: "q".into(),
            option_id: String::new(),
            inputs: BTreeMap::from([("text".into(), InputValue::Text("My free response".into()))]),
        },
    )
    .unwrap();
    assert_eq!(
        s.interactions[&"q".into()].attachments,
        vec![attachment.clone()]
    );
    let before = s.clone();
    let mut too_big = attachment;
    too_big.bytes = 64 * 1024 * 1024 + 1;
    assert_eq!(
        exec(
            &mut s,
            Actor::System,
            Command::PublishInformation {
                attachments: vec![too_big],
                interaction_id: "bad".into(),
                scope: Scope::Task {
                    task_id: "t".into()
                },
                recipient: Recipient::User,
                body: String::new(), card: crate::CardSpec::derived(crate::CardKind::Know, "Read the update"),
            }
        )
        .unwrap_err()
        .code,
        "payload_too_large"
    );
    assert_eq!(s, before);
    exec(
        &mut s,
        agent(),
        Command::AskQuestion {
            attachments: vec![],
            interaction_id: "options".into(),
            scope: Scope::Task {
                task_id: "t".into(),
            },
            recipient: Recipient::User,
            body: "Pick or explain".into(),
            blocking: false,
            options: vec![QuestionOption {
                id: "yes".into(),
                label: "Yes".into(),
                description: None,
            }], card: crate::CardSpec::derived(crate::CardKind::Provide, "Answer the question"),
        },
    )
    .unwrap();
    exec(
        &mut s,
        user(),
        Command::AnswerQuestion {
            attachments: vec![],
            interaction_id: "options".into(),
            option_id: String::new(),
            inputs: BTreeMap::from([(
                "text".into(),
                InputValue::Text("Something different".into()),
            )]),
        },
    )
    .unwrap();
}

#[test]
fn stack_readiness_is_explicit_and_merge_requires_upstream_merge_and_retarget() {
    let mut s = fixture();
    register(&mut s);
    register_b(&mut s);
    s.pull_requests.get_mut(&"pr".into()).unwrap().branch = Some("upstream-branch".into());
    present(&mut s, "d", pr_targets());
    let stack = StackDependency {
        upstream_task: "t".into(),
        presentation_id: "d".into(),
        pr_id: "pr".into(),
        head: "head1".into(),
    };
    exec(
        &mut s,
        orchestrator(),
        Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "down".into(),
            request_id: "r".into(),
            title: "Downstream".into(),
            agent_id: Some("b".into()),
            review_prs: true,
            dependencies: BTreeSet::new(),
            stack: Some(stack),
            launch: Some(crate::LaunchPlan::new("node", "/tmp")),
        },
    )
    .unwrap();
    reject_unchanged(
        &mut s,
        agent_b(),
        Command::StartTask {
            task_id: "down".into(),
        },
        "stack_not_ready",
    );
    exec(
        &mut s,
        agent(),
        Command::PublishStackReadiness {
            task_id: "t".into(),
            presentation_id: "d".into(),
            pr_id: "pr".into(),
            head: "head1".into(),
            ready: true,
        },
    )
    .unwrap();
    exec(
        &mut s,
        agent_b(),
        Command::StartTask {
            task_id: "down".into(),
        },
    )
    .unwrap();
    exec(
        &mut s,
        agent_b(),
        Command::RegisterPr {
            task_id: "down".into(),
            pr_id: "pr-down".into(),
            host: "github.com".into(),
            repository: "owner/repo".into(),
            number: 2,
            head: "head-down".into(),
            base: "upstream-branch".into(),
            allowed_methods: vec![MergeMethod::Squash],
            branch: None, worktree: None
        },
    )
    .unwrap();
    exec(
        &mut s,
        agent_b(),
        Command::PresentResult {
            checklist: Vec::new(),
            attachments: vec![],
            task_id: "down".into(),
            interaction_id: "d-down".into(),
            body: "Downstream ready".into(),
            targets: vec![DeliveryTarget::PullRequest {
                pr_id: "pr-down".into(),
                head: "head-down".into(),
            }],
            is_final: true, nothing_to_review: false, card: crate::CardSpec::delivery("Review the result", &[], true),
        },
    )
    .unwrap();
    exec(
        &mut s,
        user(),
        Command::AuthorizeMerge {
            authorization_id: "auth-down".into(),
            presentation_id: "d-down".into(),
            pr_id: "pr-down".into(),
            expected_head: "head-down".into(),
            method: MergeMethod::Squash, despite_pending_message: false,
        },
    )
    .unwrap();
    let claim = Command::ClaimMergeAuthorization {
        authorization_id: "auth-down".into(),
        remote_head: "head-down".into(),
        remote_base: "upstream-branch".into(),
        base_verified: true,
    };
    reject_unchanged(&mut s, Actor::System, claim.clone(), "stack_not_ready");
    authorize(&mut s);
    exec(
        &mut s,
        Actor::System,
        Command::ObservePrState {
            pr_id: "pr".into(),
            head: "head1".into(),
            base: "main".into(),
            state: PrState::Merged,
            merged_head: Some("head1".into()),
        },
    )
    .unwrap();
    reject_unchanged(&mut s, Actor::System, claim, "stack_not_ready");
    exec(
        &mut s,
        Actor::System,
        Command::ObservePrState {
            pr_id: "pr-down".into(),
            head: "head-down".into(),
            base: "main".into(),
            state: PrState::Open,
            merged_head: None,
        },
    )
    .unwrap();
    assert!(
        s.merge_authorizations[&"auth-down".into()].stands(),
        "retarget without content change preserves acceptance"
    );
    exec(
        &mut s,
        Actor::System,
        Command::ClaimMergeAuthorization {
            authorization_id: "auth-down".into(),
            remote_head: "head-down".into(),
            remote_base: "main".into(),
            base_verified: true,
        },
    )
    .unwrap();
    end_node(&mut s, "t");
    assert_eq!(
        s.tasks[&"t".into()].state,
        TaskState::Done,
        "the observed merge of its authorized delivery completes upstream"
    );
}

#[test]
fn cancellation_during_merge_preserves_observation_without_completion() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    authorize(&mut s);
    exec(
        &mut s,
        Actor::System,
        Command::ClaimMergeAuthorization {
            authorization_id: "auth".into(),
            remote_head: "head1".into(),
            remote_base: "main".into(),
            base_verified: true,
        },
    )
    .unwrap();
    exec(
        &mut s,
        user(),
        Command::CancelTask {
            task_id: "t".into(), reason: None,},
    )
    .unwrap();
    receipt(&mut s, "t");
    exec(
        &mut s,
        Actor::System,
        Command::ObservePrState {
            pr_id: "pr".into(),
            head: "head1".into(),
            base: "main".into(),
            state: PrState::Merged,
            merged_head: Some("head1".into()),
        },
    )
    .unwrap();
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Cancelled);
    assert_eq!(
        s.merge_authorizations[&"auth".into()].attempt,
        MergeAttemptState::Confirmed
    );
    assert!(!s.merge_authorizations[&"auth".into()].stands());
    reject_unchanged(
        &mut s,
        Actor::System,
        Command::CompleteTask {
            task_id: "t".into(),
            presentation_id: "d".into(),
        },
        "task_not_active",
    );
}

#[test]
fn protocol_rejects_client_actor_and_unsafe_revisions_without_mutation() {
    let request = serde_json::json!({"protocol_version":2,"data_epoch":"epoch","command_id":"c","expected_revision":0,"actor":{"kind":"system"},"command":{"kind":"mark_read","interaction_id":"i"}});
    assert!(serde_json::from_value::<CommandEnvelope>(request).is_err());
    let mut s = fixture();
    let before = s.clone();
    let envelope = CommandEnvelope {
        protocol_version: 2,
        data_epoch: s.data_epoch.clone(),
        command_id: "stale".into(),
        expected_revision: s.revision - 1,
        command: Command::StartTask {
            task_id: "t".into(),
        },
    };
    assert_eq!(
        s.execute(&agent(), &envelope).unwrap_err().code,
        "stale_revision"
    );
    assert_eq!(s, before);
    s.revision = MAX_REVISION;
    let before = s.clone();
    let envelope = CommandEnvelope {
        protocol_version: 2,
        data_epoch: s.data_epoch.clone(),
        command_id: "overflow".into(),
        expected_revision: MAX_REVISION,
        command: Command::StartTask {
            task_id: "t".into(),
        },
    };
    assert_eq!(
        s.execute(&agent(), &envelope).unwrap_err().code,
        "invalid_input"
    );
    assert_eq!(s, before);
}

#[test]
fn information_read_is_shared_across_authorized_devices() {
    let mut s = fixture();
    exec(
        &mut s,
        Actor::System,
        Command::PublishInformation {
            attachments: vec![],
            interaction_id: "i".into(),
            scope: Scope::Task {
                task_id: "t".into(),
            },
            recipient: Recipient::User,
            body: "Read once".into(), card: crate::CardSpec::derived(crate::CardKind::Know, "Read the update"),
        },
    )
    .unwrap();
    exec(
        &mut s,
        Actor::User {
            user_id: "device-1".into(),
        },
        Command::MarkRead {
            interaction_id: "i".into(),
        },
    )
    .unwrap();
    let revision = s.revision;
    let out = exec(
        &mut s,
        Actor::User {
            user_id: "device-2".into(),
        },
        Command::MarkRead {
            interaction_id: "i".into(),
        },
    )
    .unwrap_err();
    assert_eq!(out.code, "no_effect", "another device's read is already the user's read");
    assert_eq!(s.revision, revision);
    let item = &inbox_items(&s)[0];
    assert!(!item.pending);
    assert!(!item.available_actions[0].enabled);
}

#[test]
fn mixed_package_needs_merge_authorization_and_document_decision() {
    let mut s = fixture();
    register(&mut s);
    exec(
        &mut s,
        agent(),
        Command::CreateDocument {
            task_id: "t".into(),
            document_id: "doc".into(),
            title: "Design".into(),
            revision_id: "v1".into(),
            content_digest: "a".repeat(64),
            content_reference: "files/design".into(),
            role: "result".into(),
        },
    )
    .unwrap();
    let targets = vec![
        DeliveryTarget::Text {
            text: "Summary".into(),
        },
        DeliveryTarget::DocumentRevision {
            document_id: "doc".into(),
            revision_id: "v1".into(),
        },
        DeliveryTarget::PullRequest {
            pr_id: "pr".into(),
            head: "head1".into(),
        },
    ];
    present(&mut s, "d", targets.clone());
    let accepted = |s: &DomainState| {
        matches!(&s.interactions[&"d".into()].payload,InteractionPayload::Delivery{acceptance:Some(a),..} if a.valid)
    };
    let decide = |s: &mut DomainState, accepted: bool| {
        exec(
            s,
            user(),
            Command::DecideDocumentReview {
                task_id: "t".into(),
                document_id: "doc".into(),
                revision_id: "v1".into(),
                accepted,
            },
        )
        .unwrap()
    };
    let complete = |s: &mut DomainState| {
        exec(
            s,
            Actor::System,
            Command::CompleteTask {
                task_id: "t".into(),
                presentation_id: "d".into(),
            },
        )
    };
    // The merge authorization covers the PR and the text, never the document.
    authorize(&mut s);
    assert!(!accepted(&s));
    assert_eq!(s.tasks[&"t".into()].state, TaskState::ForYourReview);
    assert!(s.document_reviews[0].decisions.is_empty());
    assert_eq!(complete(&mut s).unwrap_err().code, "acceptance_missing");
    // A rejection invalidates the authorization; a later approval alone is not enough.
    decide(&mut s, false);
    assert!(!s.merge_authorizations[&"auth".into()].stands());
    decide(&mut s, true);
    assert!(!accepted(&s));
    assert_eq!(s.document_reviews[0].decisions.len(), 2);
    assert_eq!(
        s.document_reviews[0].decisions[1].presentation_id,
        Some("d".into())
    );
    exec(
        &mut s,
        user(),
        Command::AuthorizeMerge {
            authorization_id: "auth2".into(),
            presentation_id: "d".into(),
            pr_id: "pr".into(),
            expected_head: "head1".into(),
            method: MergeMethod::Squash, despite_pending_message: false,
        },
    )
    .unwrap();
    assert!(accepted(&s), "PR authorized and document approved: package accepted");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::WaitingDependency);
    assert_eq!(complete(&mut s).unwrap_err().code, "merge_not_confirmed");
    // Feedback dates the document approval; re-authorizing the PR is not enough.
    exec(
        &mut s,
        user(),
        Command::SubmitFeedback { merge_failure: None,
            attachments: vec![],
            presentation_id: "d".into(),
            targets: targets.clone(),
            body: "Tighten the summary".into(),
            instruction: Instruction::Changes,
        },
    )
    .unwrap();
    assert!(!accepted(&s));
    exec(
        &mut s,
        user(),
        Command::AuthorizeMerge {
            authorization_id: "auth3".into(),
            presentation_id: "d".into(),
            pr_id: "pr".into(),
            expected_head: "head1".into(),
            method: MergeMethod::Squash, despite_pending_message: false,
        },
    )
    .unwrap();
    assert!(!accepted(&s));
    decide(&mut s, true);
    assert!(accepted(&s));
    exec(
        &mut s,
        Actor::System,
        Command::ObservePrState {
            pr_id: "pr".into(),
            head: "head1".into(),
            base: "main".into(),
            state: PrState::Merged,
            merged_head: Some("head1".into()),
        },
    )
    .unwrap();
    end_node(&mut s, "t");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done);
    assert_eq!(complete(&mut s).unwrap_err().code, "task_not_active");
}
#[test]
fn authorization_covers_pr_and_text_but_not_a_document_only_package() {
    let mut s = fixture();
    register(&mut s);
    present(
        &mut s,
        "d",
        vec![
            DeliveryTarget::Text {
                text: "Summary".into(),
            },
            DeliveryTarget::PullRequest {
                pr_id: "pr".into(),
                head: "head1".into(),
            },
        ],
    );
    authorize(&mut s);
    assert!(
        matches!(&s.interactions[&"d".into()].payload,InteractionPayload::Delivery{acceptance:Some(a),..} if a.valid)
    );
    let mut s = fixture();
    exec(
        &mut s,
        agent(),
        Command::CreateDocument {
            task_id: "t".into(),
            document_id: "doc".into(),
            title: "Design".into(),
            revision_id: "v1".into(),
            content_digest: "a".repeat(64),
            content_reference: "files/design".into(),
            role: "result".into(),
        },
    )
    .unwrap();
    present(
        &mut s,
        "d",
        vec![
            DeliveryTarget::Text {
                text: "Summary".into(),
            },
            DeliveryTarget::DocumentRevision {
                document_id: "doc".into(),
                revision_id: "v1".into(),
            },
        ],
    );
    exec(
        &mut s,
        user(),
        Command::DecideDocumentReview {
            task_id: "t".into(),
            document_id: "doc".into(),
            revision_id: "v1".into(),
            accepted: true,
        },
    )
    .unwrap();
    assert!(
        matches!(&s.interactions[&"d".into()].payload,InteractionPayload::Delivery{acceptance:None,..}),
        "a document approval does not accept the text piece"
    );
}
#[test]
fn a_registered_pr_is_presented_while_open_and_an_accepted_task_settles_once_it_is_merged_or_closed() {
    let mut open = fixture();
    register(&mut open);
    let before = open.clone();
    let error = exec(&mut open, agent(), Command::PresentResult {
        checklist: Vec::new(),
        attachments: vec![], task_id: "t".into(), interaction_id: "d".into(), body: "Result ready".into(),
        targets: text(), is_final: true, nothing_to_review: false, card: crate::CardSpec::delivery("Review the result", &[], true),
    }).unwrap_err();
    assert_eq!((error.code.as_str(), error.subject.as_deref()), ("pr_missing", Some("targets")));
    assert!(error.message.contains("owner/repo#1") && error.message.contains(r#"{"kind":"pull_request"}"#), "{}", error.message);
    assert_eq!(open, before, "a refused delivery changes nothing");

    for end in [PrState::Merged, PrState::Closed] {
        let mut s = fixture();
        register(&mut s);
        exec(&mut s, Actor::System, Command::ObservePrState { pr_id: "pr".into(), head: "head1".into(), base: "main".into(),
            state: end, merged_head: (end == PrState::Merged).then(|| "head1".into()) }).unwrap();
        present(&mut s, "d", text());
        exec(&mut s, user(), Command::AcceptDelivery { presentation_id: "d".into(), targets: text() }).unwrap();
        assert!(s.tasks[&"t".into()].wrap_up.asked_at.is_some(), "{end:?}: the node is asked to clean up");
        exec(&mut s, Actor::System, complete()).unwrap();
        end_node(&mut s, "t");
        assert_eq!(s.tasks[&"t".into()].state, TaskState::Done, "{end:?}");
    }
}
/// The 0.3.6 release presented its version PR as a progress notice: its card had no merge, the task
/// stayed running and its node waited for a merge nobody could give from Alondra.
#[test]
fn an_open_pr_is_only_presented_as_a_final_result_the_user_can_accept_into_a_merge() {
    let mut s = fixture();
    register(&mut s);
    let progress = |s: &mut DomainState| exec(s, agent(), Command::PresentResult {
        checklist: Vec::new(), attachments: vec![], task_id: "t".into(), interaction_id: "progress".into(),
        body: "Version bump".into(), targets: pr_targets(), is_final: false, nothing_to_review: false,
        card: crate::CardSpec::delivery("Review the version bump", &[], true),
    });
    let before = s.clone();
    let error = progress(&mut s).unwrap_err();
    assert_eq!((error.code.as_str(), error.subject.as_deref()), ("pr_needs_final", Some("is_final")));
    assert!(error.message.contains("PR #1 is open") && error.message.contains("post_merge_work"), "{}", error.message);
    assert_eq!(s, before, "a refused delivery changes nothing");

    present(&mut s, "d", pr_targets());
    exec(&mut s, user(), Command::AcceptDelivery { presentation_id: "d".into(), targets: pr_targets() }).unwrap();
    assert!(s.merge_authorizations.values().any(|a| a.pr_id == "pr".into()), "accepting the final result merges the PR");

    exec(&mut s, Actor::System, Command::ObservePrState { pr_id: "pr".into(), head: "head1".into(), base: "main".into(),
        state: PrState::Merged, merged_head: Some("head1".into()) }).unwrap();
    progress(&mut s).expect("a merged PR can still be cited in a progress notice");
}
#[test]
fn answer_reaches_the_current_assignee_after_reassignment() {
    let mut s = fixture();
    exec(
        &mut s,
        agent(),
        Command::AskQuestion {
            attachments: vec![],
            interaction_id: "q".into(),
            scope: Scope::Task { task_id: "t".into() },
            recipient: Recipient::User,
            body: "Which colour?".into(),
            blocking: true,
            options: vec![], card: crate::CardSpec::derived(crate::CardKind::Provide, "Answer the question"),
        },
    )
    .unwrap();
    exec(
        &mut s,
        Actor::System,
        Command::RegisterAgent {
            agent_id: "b".into(),
            name: "Instance B".into(), at: 0
        },
    )
    .unwrap();
    exec(
        &mut s,
        user(),
        Command::AssignTask {
            task_id: "t".into(),
            agent_id: "b".into(), model: None
        },
    )
    .unwrap();
    let outcome = exec(
        &mut s,
        user(),
        Command::AnswerQuestion {
            attachments: vec![],
            interaction_id: "q".into(),
            option_id: String::new(),
            inputs: BTreeMap::from([("text".into(), InputValue::Text("Blue".into()))]),
        },
    )
    .unwrap();
    assert_eq!(
        outcome.effects,
        vec![DomainEffect::NotifyAgent {
            agent_id: "b".into(),
            task_id: Some("t".into()),
            interaction_id: Some("q".into()),
            message: "Question answered".into(),
        }]
    );
    assert_eq!(
        s.interactions[&"q".into()].author,
        Author::Agent { agent_id: "a".into() }
    );
}

#[test]
fn unread_count_ignores_archived_tasks_like_the_inbox_does() {
    let mut s = fixture();
    exec(
        &mut s,
        Actor::System,
        Command::PublishInformation {
            attachments: vec![],
            interaction_id: "info".into(),
            scope: Scope::Task { task_id: "t".into() },
            recipient: Recipient::User,
            body: "Progress".into(), card: crate::CardSpec::derived(crate::CardKind::Know, "Read the update"),
        },
    )
    .unwrap();
    present(&mut s, "d", text());
    exec(&mut s, user(), Command::AcceptDelivery { presentation_id: "d".into(), targets: text() }).unwrap();
    assert_eq!(ReadIndex::build(&s).counts().unread_information, 1);
    end_node(&mut s, "t");
    exec(&mut s, user(), Command::ArchiveTask { task_id: "t".into(), archived: true }).unwrap();
    assert_eq!(ReadIndex::build(&s).counts().unread_information, 0);
    assert!(inbox_items(&s).iter().all(|item| item.id != "info"));
    exec(&mut s, user(), Command::ArchiveTask { task_id: "t".into(), archived: false }).unwrap();
    assert_eq!(ReadIndex::build(&s).counts().unread_information, 1);
}

/// Task "t" done, "c" cancelled and "w" not started in Request "r"; "q" answered without Tasks and
/// "m", a message to the orchestrator, closed without Tasks.
fn completed_work() -> DomainState {
    let mut s = fixture();
    present(&mut s, "d", text());
    exec(&mut s, user(), Command::AcceptDelivery { presentation_id: "d".into(), targets: text() }).unwrap();
    end_node(&mut s, "t");
    for task in ["c", "w"] {
        exec(&mut s, orchestrator(), Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: task.into(), request_id: "r".into(),
            title: task.into(), agent_id: None, review_prs: false, dependencies: BTreeSet::new(), stack: None,
            launch: Some(crate::LaunchPlan::new("node", "/tmp")) }).unwrap();
    }
    exec(&mut s, user(), Command::CancelTask { task_id: "c".into(), reason: None }).unwrap();
    receipt(&mut s, "c");
    for (request, message) in [("q", false), ("m", true)] {
        exec(&mut s, user(), Command::CreateRequest { request_id: request.into(), body: "Is main green?".into(),
            auto_merge: false, maintenance: false, message }).unwrap();
        exec(&mut s, orchestrator(), Command::CloseRequest { covered_by: vec![], outcome: Some(CloseOutcome::Answered), request_id: request.into(), answer: Some("Yes".into()),
            withdrawn: false, title: None, headline: None, folded_into: None }).unwrap();
    }
    s
}

#[test]
fn clearing_takes_every_ended_task_and_every_request_closed_without_tasks() {
    let mut s = completed_work();
    assert_eq!(s.tasks[&"c".into()].state, TaskState::Cancelled);
    assert!(s.clear_completed_action().enabled);
    let seen = s.revision;
    exec(&mut s, user(), Command::ClearCompleted { seen }).unwrap();
    let archived: BTreeSet<&str> = s.tasks.values().filter(|t| t.archived).map(|t| t.id.0.as_str()).collect();
    assert_eq!(archived, BTreeSet::from(["t", "c"]), "the done and the cancelled task, never the one not started");
    let cleared: BTreeSet<&str> = s.requests.values().filter(|r| r.cleared).map(|r| r.id.0.as_str()).collect();
    assert!(cleared.is_empty(), "a request with tasks goes with them, and neither an answered request nor a message is listed: {cleared:?}");
    assert!(!s.clear_completed_action().enabled);
    let revision = s.revision;
    reject_unchanged(&mut s, user(), Command::ClearCompleted { seen: revision }, "nothing_to_clear");
    assert_eq!(s.revision, revision);
}

#[test]
fn clearing_leaves_what_ended_after_the_list_was_seen() {
    let mut s = completed_work();
    let seen = s.revision;
    exec(&mut s, user(), Command::CancelTask { task_id: "w".into(), reason: None }).unwrap();
    receipt(&mut s, "w");
    exec(&mut s, user(), Command::CreateRequest { request_id: "later".into(), body: "Later".into(),
        auto_merge: false, maintenance: false, message: false }).unwrap();
    exec(&mut s, user(), Command::ClearCompleted { seen }).unwrap();
    assert!(s.tasks[&"t".into()].archived && s.tasks[&"c".into()].archived);
    assert!(!s.tasks[&"w".into()].archived, "it was cancelled after the list was seen");
    assert!(!s.requests[&"later".into()].cleared, "an open request is never cleared");
    let ahead = s.revision + 1;
    reject_unchanged(&mut s, user(), Command::ClearCompleted { seen: ahead }, "invalid_input");
    let seen = s.revision;
    reject_unchanged(&mut s, orchestrator(), Command::ClearCompleted { seen }, "forbidden");
    exec(&mut s, user(), Command::ReopenTask { task_id: "c".into() }).unwrap();
    assert!(!s.tasks[&"c".into()].archived, "a reopened task is listed again");
}

#[test]
fn revision_checks_are_per_subject_and_invalidation_dates_decisions() {
    let mut s = fixture();
    let run = |s: &mut DomainState, actor: Actor, id: &str, expected: Revision, command: Command| {
        s.execute(
            &actor,
            &CommandEnvelope {
                protocol_version: 2,
                data_epoch: s.data_epoch.clone(),
                command_id: id.into(),
                expected_revision: expected,
                command,
            },
        )
    };
    let info = |id: &str| Command::PublishInformation {
        attachments: vec![],
        interaction_id: id.into(),
        scope: Scope::Task { task_id: "t".into() },
        recipient: Recipient::User,
        body: "Progress".into(), card: crate::CardSpec::derived(crate::CardKind::Know, "Read the update"),
    };
    let answer = |text: &str| Command::AnswerQuestion {
        attachments: vec![],
        interaction_id: "q".into(),
        option_id: String::new(),
        inputs: BTreeMap::from([("text".into(), InputValue::Text(text.into()))]),
    };
    exec(
        &mut s,
        agent(),
        Command::AskQuestion {
            attachments: vec![],
            interaction_id: "q".into(),
            scope: Scope::Task { task_id: "t".into() },
            recipient: Recipient::User,
            body: "Which colour?".into(),
            blocking: false,
            options: vec![], card: crate::CardSpec::derived(crate::CardKind::Provide, "Answer the question"),
        },
    )
    .unwrap();
    let seen = s.revision;
    exec(&mut s, Actor::System, info("i1")).unwrap();
    assert!(s.revision > seen);
    // A snapshot older than unrelated information still decides this question once.
    run(&mut s, user(), "a1", seen, answer("Blue")).unwrap();
    let lost = run(&mut s, user(), "a2", seen, answer("Red")).unwrap_err();
    assert_eq!(lost.code, "stale_revision");
    assert_eq!(lost.current_revision, Some(s.revision));
    let future = s.revision + 1;
    assert_eq!(
        run(&mut s, orchestrator(), "future", future, info("i2")).unwrap_err().code,
        "stale_revision"
    );
    // Information neither blocks nor dates a Task decision.
    let seen = s.revision;
    exec(&mut s, Actor::System, info("i3")).unwrap();
    run(&mut s, agent(), "start", seen, Command::StartTask { task_id: "t".into() }).unwrap();
    // Invalidating a delivery dates every decision taken on it.
    register(&mut s);
    present(&mut s, "d", pr_targets());
    authorize(&mut s);
    let seen = s.revision;
    exec(
        &mut s,
        Actor::System,
        Command::ObservePrState {
            pr_id: "pr".into(),
            head: "head2".into(),
            base: "main".into(),
            state: PrState::Open,
            merged_head: None,
        },
    )
    .unwrap();
    assert_eq!(
        run(&mut s, user(), "late-accept", seen, Command::AcceptDelivery {
            presentation_id: "d".into(),
            targets: pr_targets(),
        })
        .unwrap_err()
        .code,
        "stale_revision"
    );
    // Two managers deciding the same Task from one snapshot: one winner.
    for id in ["b", "c"] {
        exec(&mut s, Actor::System, Command::RegisterAgent { agent_id: id.into(), name: id.into(), at: 0 }).unwrap();
    }
    let seen = s.revision;
    run(&mut s, user(), "assign-b", seen, Command::AssignTask { task_id: "t".into(), agent_id: "b".into(), model: None }).unwrap();
    assert_eq!(
        run(&mut s, user(), "assign-c", seen, Command::AssignTask { task_id: "t".into(), agent_id: "c".into(), model: None })
            .unwrap_err()
            .code,
        "stale_revision"
    );
    assert_eq!(s.tasks[&"t".into()].agent_id, Some("b".into()));
    // Commands without a narrower subject still need the current revision.
    assert_eq!(
        run(&mut s, user(), "r2", seen, Command::CreateRequest { request_id: "r2".into(), body: "More".into(), auto_merge: false, maintenance: false, message: false })
            .unwrap_err()
            .code,
        "stale_revision"
    );
}

#[test]
fn a_button_drawn_earlier_works_until_its_own_subject_changes() {
    let mut s = fixture();
    let press = |s: &DomainState, at: Revision, command: Command| {
        s.clone().execute(&user(), &CommandEnvelope {
            protocol_version: 2, data_epoch: s.data_epoch.clone(), command_id: "press".into(), expected_revision: at, command,
        }).map_err(|error| error.code)
    };
    let request = |id: &str| Command::CreateRequest { request_id: id.into(), body: "More".into(), auto_merge: false, maintenance: false, message: false };
    let task = |id: &str, request: &str| Command::CreateTask {
        priority: Default::default(), plan_items: None, continues: None, task_id: id.into(), request_id: request.into(), title: "More".into(),
        agent_id: None, review_prs: false, dependencies: Default::default(), stack: None, launch: Some(LaunchPlan::new("node", "/tmp")),
    };
    let raise = Command::SetPriority { task_id: "t".into(), priority: TaskPriority::High };
    let withdraw = Command::CloseRequest { covered_by: vec![], outcome: None, request_id: "later".into(), answer: None,
        withdrawn: true, title: None, headline: None, folded_into: None };
    exec(&mut s, user(), request("later")).unwrap();
    let (task_drawn, request_drawn) = (s.tasks[&"t".into()].revision, s.request_revision(&"later".into()));

    exec(&mut s, user(), request("elsewhere")).unwrap();
    press(&s, task_drawn, raise.clone()).unwrap();
    press(&s, request_drawn, withdraw.clone()).unwrap();

    exec(&mut s, orchestrator(), task("t-later", "later")).unwrap();
    assert_eq!(press(&s, request_drawn, withdraw).unwrap_err(), "stale_revision");
    exec(&mut s, user(), Command::SetPriority { task_id: "t".into(), priority: TaskPriority::Low }).unwrap();
    assert_eq!(press(&s, task_drawn, raise).unwrap_err(), "stale_revision");
}

#[test]
fn clearing_takes_the_ended_work_the_list_showed_and_leaves_what_ended_later() {
    let mut s = fixture();
    let owner = s.tasks[&"t".into()].request_id.clone();
    for id in ["shown", "later"] {
        exec(&mut s, orchestrator(), Command::CreateTask {
            priority: Default::default(), plan_items: None, continues: None, task_id: id.into(), request_id: owner.clone(),
            title: id.into(), agent_id: None, review_prs: false, dependencies: Default::default(), stack: None,
            launch: Some(LaunchPlan::new("node", "/tmp")),
        }).unwrap();
    }
    let cancel = |s: &mut DomainState, id: &str| {
        exec(s, user(), Command::CancelTask { task_id: id.into(), reason: None }).unwrap();
        receipt(s, id);
    };
    cancel(&mut s, "shown");
    let drawn = s.ended_revision();
    exec(&mut s, user(), Command::SetPriority { task_id: "t".into(), priority: TaskPriority::High }).unwrap();
    assert_eq!(s.ended_revision(), drawn, "what happens to open work leaves the button as it was");
    cancel(&mut s, "later");
    exec(&mut s, user(), Command::ClearCompleted { seen: drawn }).unwrap();
    assert!(s.tasks[&"shown".into()].archived);
    assert!(!s.tasks[&"later".into()].archived);
}

struct Ids {
    task: &'static str,
    agent: &'static str,
    interaction: &'static str,
    document: &'static str,
    revision: &'static str,
    pr: &'static str,
    request: &'static str,
    authorization: &'static str,
    schedule: &'static str,
    run: &'static str,
}
fn variant_index(c: &Command) -> usize {
    match c {
        Command::CreateSchedule { .. } => 0,
        Command::UpdateSchedule { .. } => 1,
        Command::DeleteSchedule { .. } => 2,
        Command::ClaimScheduleRun { .. } => 3,
        Command::RecordScheduleRunSent { .. } => 4,
        Command::ClaimScheduleLaunch { .. } => 5,
        Command::RecordScheduleLaunchHanded { .. } => 6,
        Command::RecordScheduleRunFailed { .. } => 7,
        Command::InterruptScheduleRunsOnRestart => 8,
        Command::CreateRequest { .. } => 9,
        Command::CreateCardReply { .. } => 133,
        Command::CloseRequest { .. } => 10,
        Command::RegisterAgent { .. } => 11,
        Command::MoveNode { .. } => 12,
        Command::AdvanceOrchestratorGeneration { .. } => 13,
        Command::CreateTask { .. } => 14,
        Command::AssignTask { .. } => 15,
        Command::SetDependencies { .. } => 16,
        Command::StartTask { .. } => 17,
        Command::PublishInformation { .. } => 18,
        Command::AskQuestion { .. } => 19,
        Command::RequestAction { .. } => 20,
        Command::MarkRead { .. } => 21,
        Command::AnswerQuestion { .. } => 22,
        Command::CreateDocument { .. } => 23,
        Command::ReviseDocument { .. } => 24,
        Command::LinkTaskDocument { .. } => 25,
        Command::DecideDocumentReview { .. } => 26,
        Command::RegisterPr { .. } => 27,
        Command::LinkInteractionSubject { .. } => 28,
        Command::PresentResult { .. } => 29,
        Command::SubmitFeedback { .. } => 30,
        Command::AcceptDelivery { .. } => 31,
        Command::AuthorizeMerge { .. } => 32,
        Command::ClaimMergeAuthorization { .. } => 33,
        Command::ObserveMergeAttempt { .. } => 34,
        Command::ObservePrState { .. } => 35,
        Command::PublishStackReadiness { .. } => 36,
        Command::CompleteTask { .. } => 37,
        Command::AbsorbTask { .. } => 163,
        Command::CancelTask { .. } => 38,
        Command::ReopenTask { .. } => 39,
        Command::ArchiveTask { .. } => 40,
        Command::RetitleTask { .. } => 41,
        Command::Withdraw { .. } => 42,
        Command::HoldHook { .. } => 43,
        Command::RequestClarification { .. } => 44,
        Command::RaiseProblem { .. } => 45,
        Command::TitleRequest { .. } => 46,
        Command::AskQuestions { .. } => 47,
        Command::HoldQuestions { .. } => 48,
        Command::ReopenAnswer { .. } => 49,
        Command::ReleaseTask { .. } => 50,
        Command::ConfirmCleanup { .. } => 51,
        Command::RecordNodeEnd { .. } => 52,
        Command::SetRelations { .. } => 53,
        Command::RecordVerdict { .. } => 54,
        Command::ObservePrMergeMethods { .. } => 55,
        Command::SetPriority { .. } => 56,
        Command::DeclarePostMergeWork { .. } => 57,
        Command::BindOrchestratorSession { .. } => 58,
        Command::RaiseStartProblem { .. } => 59,
        Command::RecordLastWords { .. } => 60,
        Command::DecideProposedPlan { .. } => 61,
        Command::SettleSuggestion { .. } => 62,
        Command::RecordTaskCleanup { .. } => 64,
        Command::SettlePlanReview { .. } => 63,
        Command::AdmitExecution { .. } => 65,
        Command::RecordRuntimeFacts { .. } => 66,
        Command::RecordTurnBoundary { .. } => 67,
        Command::ProbeClaudeAccess { .. } => 68,
        Command::RecordHostEnded { .. } => 69,
        Command::RecordDoubtfulHandoff { .. } => 70,
        Command::ResendUntakenInput { .. } => 71,
        Command::InterruptTurn { .. } => 72,
        Command::SetModel { .. } => 73,
        Command::SetPermissionMode { .. } => 74,
        Command::ReadMcpStatus { .. } => 75,
        Command::RecordDecisionRequest { .. } => 76,
        Command::RecordDecisionSettled { .. } => 77,
        Command::RecordDecisionAborted { .. } => 78,
        Command::RecordTaskWorktree { .. } => 79,
        Command::ReleaseTaskWorktree { .. } => 80,
        Command::TellNode { .. } => 81,
        Command::ReconnectMcp { .. } => 82,
        Command::StartMcpSignIn { .. } => 83,
        Command::RecordMcpServers { .. } => 84,
        Command::RecordMcpSignIn { .. } => 85,
        Command::CompleteMcpSignIn { .. } => 86,
        Command::WaitForMcp { .. } => 87,
        Command::WaitForTasks { .. } => 131,
        Command::ForceStopTurn { .. } => 88,
        Command::RecordInterruptAccepted { .. } => 89,
        Command::ReconcileRecoveryCards { .. } => 135,
        Command::RecordHostLost { .. } => 90,
        Command::RecordDroppedInput { .. } => 91,
        Command::RecordAccounts { .. } => 92,
        Command::RefuseDecisionRequest { .. } => 93,
        Command::ClearMcpSignIn { .. } => 94,
        Command::RecordAccountUsage { .. } => 95,
        Command::CompactEndedTasks { .. } => 96,
        Command::ClearCompleted { .. } => 97,
        Command::SetMergeMethod { .. } => 98,
        Command::RecordDistribution { .. } => 99,
        Command::ChangeAccounts { .. } => 100,
        Command::RevokeTaskGrant { .. } => 101,
        Command::SetAccountOrder { .. } => 103,
        Command::RecordAccountConfiguration { .. } => 104,
        Command::RecordAccountCredential { .. } => 141,
        Command::RecordModelCatalog { .. } => 105,
        Command::RecordTaskSelection { .. } => 106,
        Command::RecordModelProfiles { .. } => 107,
        Command::SetModelProfile { .. } => 108,
        Command::ReplaceAccountConfiguration { .. } => 109,
        Command::RequestTaskSelection { .. } => 110,
        Command::ReviewWaits => 111,
        Command::ReportFailure { .. } => 112,
        Command::SettleStall { .. } => 113,
        Command::SetBranchUpdate { .. } => 114,
        Command::BeginAccountLogin { .. } => 115,
        Command::CancelAccountLogin { .. } => 116,
        Command::RecordAccountLogin { .. } => 117,
        Command::SnoozeCard { .. } => 118,
        Command::UnsnoozeCard { .. } => 119,
        Command::ResurfaceDueCards { .. } => 120,
        Command::AnnounceRequestTasks => 121,
        Command::AcknowledgeRequestTasks => 122,
        Command::MoveTask { .. } => 123,
        Command::DeferTaskMove { .. } => 125,
        Command::AbortTaskSelection { .. } => 102,
        Command::SettleOpenPr { .. } => 124,
        Command::NotePrOpened { .. } => 126,
        Command::RecordOpenedPr { .. } => 127,
        Command::AskToRegisterPr { .. } => 128,
        Command::AdoptOpenPr { .. } => 129,
        Command::ClosePrOfCancelledTask { .. } => 132,
        Command::RecordClaudeHold { .. } => 134,
        Command::NotePrChanges { .. } => 135,
        Command::RecordHostReleased { .. } => 136,
        Command::ObservePrAddress { .. } => 137,
        Command::DetachPr { .. } => 138,
        Command::RecordHostRetaken { .. } => 130,
        Command::PauseQueuedTask { .. } => 139,
        Command::ResumeQueuedTask { .. } => 140,
        Command::ObserveMergeVerdict { .. } => 141,
        Command::RecordAccountPolicyRefused { .. } => 142,
        Command::RecordTaskStages { .. } => 143,
        Command::BeginStageHandover { .. } => 144,
        Command::StageHandoverFailed { .. } => 145,
        Command::ProposeSpecs { .. } => 146,
        Command::ReviseSpecs { .. } => 147,
        Command::RecordSpecSettings { .. } => 148,
        Command::RecordSpecsWritten { .. } => 149,
        Command::RequestSpecChange { .. } => 150,
        Command::ProposeAmendment { .. } => 151,
        Command::ProposeDecision { .. } => 152,
        Command::ReadyForValidation { .. } => 153,
        Command::RecordValidation { .. } => 154,
        Command::EndValidation { .. } => 155,
        Command::RecordDeliveredValidation { .. } => 156,
        Command::RecordCommitReading { .. } => 157,
        Command::RecordImplementerTrial { .. } => 158,
        Command::RecordDiskRoom { .. } => 159,
        Command::RecordBranchRefresh { .. } => 160,
        Command::SettleBranchRefresh { .. } => 161,
        Command::DropBranchRefresh { .. } => 162,
        Command::RecordUnappliedEvidence { .. } => 163,
        Command::RecordFreshSession { .. } => 164,
        Command::RecordHostState { .. } => 165,
        Command::RecordOwnerEnded { .. } => 166,
        Command::RecordForceUnapplied { .. } => 167,
        Command::RecordProviderIdle { .. } => 168,
        Command::RecordCommandsStopped { .. } => 169,
        Command::RecordValidations { .. } => 170,
        Command::RunCommands { .. } => 171,
        Command::RecordCommandStarted { .. } => 172,
        Command::RecordCommandEnded { .. } => 173,
        Command::RecordCancelledNewSession { .. } => 174,
        Command::RecordTurnHolds { .. } => 175,
        Command::AskJudgment { .. } => 176,
        Command::ReturnSlots { .. } => 177,
        Command::RecordRunModel { .. } => 178,
        Command::MoveTaskWorktree { .. } => 179,
        Command::RecordHostStarted { .. } => 180,
        Command::RecordHostExited { .. } => 181,
        Command::GrantSlot { .. } => 182,
        Command::StampQueued { .. } => 183,
        Command::ReconcileHosts { .. } => 184,
        Command::ImportQueueTimes { .. } => 185,
        Command::RecoverStoppedTasks { .. } => 186,
        Command::ObservePrChecks { .. } => 187,
        Command::RecordSpecsUnwritten { .. } => 188,
        Command::AskRequestedChange { .. } => 189,
        Command::EditRequestedChange { .. } => 190,
        Command::RemoveRequestedChange { .. } => 191,
        Command::SendRequestedChanges { .. } => 192,
        Command::DroppingRequestedChanges { .. } => 193,
        Command::RecordNativeCut { .. } => 194,
        Command::RetryNativeTurns { .. } => 195,
        Command::RecordGithubWait { .. } => 196,
        Command::EndGithubWait { .. } => 197,
        Command::RecordToolsStarted { .. } => 198,
        Command::RunSpecs { .. } => 199,
        Command::RecordJudgmentLedger { .. } => 200,
        Command::SaveSpecEdit { .. } => 201,
        Command::ApplySpecEdit { .. } => 202,
        Command::DiscardSpecEdit { .. } => 203,
        Command::DiscardingSpecEdit { .. } => 204,
        Command::RecordSessionWorked { .. } => 205,
    }
}
const COMMAND_KINDS: usize = 206;
/// Every command kind naming the given ids. The flag marks commands that only
/// create a fresh entity and therefore may succeed with an unknown id.
fn commands_naming(ids: &Ids) -> Vec<(Command, bool)> {
    let scope = Scope::Task {
        task_id: ids.task.into(),
    };
    let (request, task) = scheduled_request_task(ids.request, ids.task);
    let mut schedule = schedule();
    schedule.id = ids.schedule.into();
    let mut updated = schedule.clone();
    updated.revision = 2;
    let option = QuestionOption {
        id: "yes".into(),
        label: "Yes".into(),
        description: None,
    };
    let list = vec![
        (Command::SnoozeCard { interaction_id: ids.interaction.into(), until: 200, now: 100 }, false),
        (Command::UnsnoozeCard { interaction_id: ids.interaction.into() }, false),
        (Command::ResurfaceDueCards { now: 200 }, true),
        (Command::CreateSchedule { schedule }, true),
        (Command::UpdateSchedule { schedule: updated }, false),
        (Command::DeleteSchedule { schedule_id: ids.schedule.into(), deleted_at: 1,
            expected_schedule_revision: None }, false),
        (Command::ClaimScheduleRun { schedule_id: ids.schedule.into(), run_id: ids.run.into(),
            origin: ScheduleRunOrigin::Manual, now: 1, next_after_now: None,
            expected_schedule_revision: None }, false),
        (Command::RecordScheduleRunSent { run_id: ids.run.into(), request, task,
            launch: scheduled_launch(), finished_at: 1 }, false),
        (Command::ClaimScheduleLaunch { run_id: ids.run.into(), now: 1 }, false),
        (Command::RecordScheduleLaunchHanded { run_id: ids.run.into(), session_id: None, agent_id: None, finished_at: 1 }, false),
        (Command::RecordScheduleRunFailed { run_id: ids.run.into(), reason: "boom".into(), finished_at: 1 }, false),
        (Command::RaiseStartProblem { task_id: ids.task.into(), problem: StartProblem::NodeClosed }, false),
        (Command::InterruptScheduleRunsOnRestart, true),
        (Command::ReviewWaits, true),
        (Command::AnnounceRequestTasks, true),
        (Command::AcknowledgeRequestTasks, true),
        (Command::CreateRequest { request_id: ids.request.into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false }, true),
        (Command::CreateCardReply { request_id: "fresh-reply".into(), interaction_id: ids.interaction.into(), body: "Explain".into(), auto_merge: false }, false),
        (Command::CloseRequest { covered_by: vec![], outcome: None, request_id: ids.request.into(), answer: None, withdrawn: false, title: None, headline: None, folded_into: None }, false),
        (Command::RegisterAgent { agent_id: ids.agent.into(), name: "Ghost".into(), at: 0 }, true),
        (Command::MoveNode { agent_id: ids.agent.into(), event: NodeEvent::Resumed}, false),
        (Command::RecordLastWords { agent_id: ids.agent.into(), text: "Done for now".into() }, false),
        (Command::RecordDiskRoom { short: true }, true),
        (Command::ReturnSlots { task_ids: [ids.task.into()].into() }, true),
        (Command::RecordTurnHolds { holds: [(ids.task.into(), crate::TurnHold::Memory)].into() }, true),
        (Command::AdvanceOrchestratorGeneration { generation: 1 }, true),
        (Command::BindOrchestratorSession { session_id: ids.agent.into() }, true),
        (Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "fresh-task".into(), request_id: ids.request.into(),
            title: "Fresh".into(), agent_id: Some(ids.agent.into()), review_prs: false,
            dependencies: BTreeSet::new(), stack: None,
            launch: Some(crate::LaunchPlan::new("node", "/tmp")), }, false),
        (Command::TitleRequest { request_id: ids.request.into(), title: "Named".into() }, false),
        (Command::AssignTask { task_id: ids.task.into(), agent_id: ids.agent.into(), model: None }, false),
        (Command::RetitleTask { task_id: ids.task.into(), title: "Renamed".into() }, false),
        (Command::SetDependencies { task_id: ids.task.into(), dependencies: BTreeSet::new(), stack: None, reason: None }, false),
        (Command::StartTask { task_id: ids.task.into() }, false),
        (Command::PublishInformation { attachments: vec![], interaction_id: "fresh-info".into(),
            scope: scope.clone(), recipient: Recipient::User, body: "Info".into(), card: crate::CardSpec::derived(crate::CardKind::Know, "Read the update") }, false),
        (Command::AskQuestion { attachments: vec![], interaction_id: "fresh-question".into(),
            scope: scope.clone(), recipient: Recipient::User, body: "Q?".into(), blocking: true,
            options: vec![option.clone()], card: crate::CardSpec::derived(crate::CardKind::Provide, "Answer the question") }, false),
        (Command::RequestAction { attachments: vec![], interaction_id: "fresh-action".into(),
            scope, recipient: Recipient::User, body: "Do".into(), blocking: true,
            options: vec![option], card: crate::CardSpec::derived(crate::CardKind::Do, "Do the action") }, false),
        (Command::MarkRead { interaction_id: ids.interaction.into() }, false),
        (Command::Withdraw { interaction_id: ids.interaction.into() }, false),
        (Command::AnswerQuestion { attachments: vec![], interaction_id: ids.interaction.into(),
            option_id: "yes".into(), inputs: BTreeMap::new() }, false),
        (Command::CreateDocument { task_id: ids.task.into(), document_id: "fresh-doc".into(),
            title: "Doc".into(), revision_id: "fresh-rev".into(), content_digest: "a".repeat(64),
            content_reference: "files/a".into(), role: "spec".into() }, false),
        (Command::ReviseDocument { task_id: ids.task.into(), document_id: ids.document.into(),
            revision_id: "fresh-rev".into(), content_digest: "b".repeat(64),
            content_reference: "files/b".into() }, false),
        (Command::LinkTaskDocument { task_id: ids.task.into(), document_id: ids.document.into(),
            role: "spec".into() }, false),
        (Command::DecideDocumentReview { task_id: ids.task.into(), document_id: ids.document.into(),
            revision_id: ids.revision.into(), accepted: true }, false),
        (Command::RegisterPr { task_id: ids.task.into(), pr_id: "fresh-pr".into(),
            host: "github.com".into(), repository: "owner/repo".into(), number: 9,
            head: "head9".into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None }, false),
        (Command::LinkInteractionSubject { interaction_id: ids.interaction.into(),
            subject: InteractionSubject::PullRequest { pr_id: ids.pr.into() } }, false),
        (Command::PresentResult { checklist: Vec::new(), attachments: vec![], task_id: ids.task.into(),
            interaction_id: "fresh-delivery".into(), body: "Done".into(), targets: text(),
            is_final: true, nothing_to_review: false, card: crate::CardSpec::delivery("Review the result", &[], true) }, false),
        (Command::SubmitFeedback { merge_failure: None, attachments: vec![], presentation_id: ids.interaction.into(),
            targets: text(), body: "Change".into(), instruction: Instruction::Changes }, false),
        (Command::AcceptDelivery { presentation_id: ids.interaction.into(), targets: text() }, false),
        (Command::DecideProposedPlan { presentation_id: ids.interaction.into(), targets: text(), choice: PlanChoice::Implement }, false),
        (Command::AuthorizeMerge { authorization_id: "fresh-auth".into(),
            presentation_id: ids.interaction.into(), pr_id: ids.pr.into(),
            expected_head: "head1".into(), method: MergeMethod::Squash, despite_pending_message: false }, false),
        (Command::ClaimMergeAuthorization { authorization_id: ids.authorization.into(),
            remote_head: "head1".into(), remote_base: "main".into(), base_verified: true }, false),
        (Command::ObserveMergeAttempt { authorization_id: ids.authorization.into(),
            state: MergeAttemptState::Failed }, false),
        (Command::ObservePrState { pr_id: ids.pr.into(), head: "head1".into(), base: "main".into(),
            state: PrState::Closed, merged_head: None }, false),
        (Command::PublishStackReadiness { task_id: ids.task.into(),
            presentation_id: ids.interaction.into(), pr_id: ids.pr.into(), head: "head1".into(),
            ready: true }, false),
        (Command::CompleteTask { task_id: ids.task.into(), presentation_id: ids.interaction.into() }, false),
        (Command::AbsorbTask { task_id: ids.task.into(), into_task: ids.task.into() }, false),
        (Command::CancelTask { task_id: ids.task.into(), reason: None }, false),
        (Command::ReopenTask { task_id: ids.task.into() }, false),
        (Command::ArchiveTask { task_id: ids.task.into(), archived: false }, false),
        (Command::RevokeTaskGrant { task_id: ids.task.into(), card: ids.interaction.into() }, false),
        (Command::ReportFailure { task_id: ids.task.into() }, false),
        (Command::HoldHook { interaction_id: "fresh-hold".into(), task_id: ids.task.into(),
            agent_id: ids.agent.into(), hold: Hold::Permission, body: "Bash: ls".into(),
            options: Hold::Permission.options(), card: crate::CardSpec::derived(crate::CardKind::Authorize, "Allow the call") }, false),
        (Command::RequestClarification { interaction_id: ids.interaction.into(),
            reason: ClarificationReason::Unclear, text: None }, false),
        (Command::RaiseProblem { attachments: vec![], interaction_id: "fresh-problem".into(),
            scope: Scope::Task { task_id: ids.task.into() }, body: "Stuck".into(), options: vec![],
            card: CardSpec::derived(CardKind::Problem, "Unblock the node") }, true),
        (Command::AskQuestions { interaction_id: "fresh-group".into(), scope: Scope::Task { task_id: ids.task.into() },
            recipient: Recipient::User, blocking: false, why: "Why".into(), questions: vec![], language: None }, true),
        (Command::AskJudgment { interaction_id: "fresh-judgment".into(), scope: Scope::Task { task_id: ids.task.into() }, judges: "billing/refund-screen [capture]".into(),
            blocking: false, why: "Why".into(), language: None, replaces: None, asked: None, head: None }, true),
        (Command::HoldQuestions { interaction_id: "fresh-hold-group".into(), task_id: ids.task.into(),
            agent_id: "a".into(), questions: vec![] }, true),
        (Command::ReopenAnswer { interaction_id: ids.interaction.into() }, false),
        (Command::SettleSuggestion { interaction_id: ids.interaction.into(), decision: SuggestionDecision::Discard { reason: "Covered".into() } }, false),
        (Command::SettlePlanReview { review_id: ids.interaction.into(), task_id: ids.task.into(), outcome: PlanReviewOutcome::Unchanged { reason: "Same plan".into() } }, false),
        (Command::SettleStall { case_id: ids.interaction.into(), task_id: ids.task.into(), outcome: StallOutcome::Instruct { text: "Present it".into() } }, false),
        (Command::ReleaseTask { task_id: ids.task.into(), reason: "node closed by the user".into(), relaunch: Relaunch::AskUser, cwd: None }, false),
        (Command::ConfirmCleanup { task_id: ids.task.into(), discard: Vec::new(), not_done: vec![] }, false),
        (Command::RecordNodeEnd { task_id: ids.task.into(), end: NodeEnd::Closed, agent_id: None }, false),
        (Command::WaitForTasks { task_id: ids.task.into(), tasks: BTreeSet::from([ids.task.into()]) }, false),
        (Command::SetRelations { task_id: ids.task.into(), delivered_dependencies: BTreeSet::new(), blocks: BTreeSet::new() }, false),
        (Command::RecordVerdict { task_id: ids.task.into(), presentation_id: ids.interaction.into(), verdict: Verdict::Approved { summary: "ok".into(), open_issues: false, serious_findings: 0 } }, false),
        (Command::ObservePrMergeMethods { pr_id: ids.pr.into(), allowed_methods: vec![MergeMethod::Squash] }, false),
        (Command::RecordBranchRefresh { pr_id: ids.pr.into(), from_head: "a".repeat(40), to_head: "b".repeat(40) }, false),
        (Command::SettleBranchRefresh { pr_id: ids.pr.into() }, false),
        (Command::DropBranchRefresh { pr_id: ids.pr.into() }, false),
        (Command::ObserveMergeVerdict { pr_id: ids.pr.into(), head: "a".repeat(40), verdict: crate::MergeVerdict::mergeable() }, false),
        (Command::ObservePrAddress { pr_id: ids.pr.into(), read: PrRead::Locator, read_started_at: 1, verdict: PrAddressVerdict::NotFound }, false),
        (Command::DetachPr { pr_id: ids.pr.into(), at: 1 }, false),
        (Command::SetPriority { task_id: ids.task.into(), priority: TaskPriority::High }, false),
        (Command::PauseQueuedTask { task_id: ids.task.into(), at: 1 }, false),
        (Command::ResumeQueuedTask { task_id: ids.task.into() }, false),
        (Command::RecordHostStarted { task_id: ids.task.into(), incarnation: alondra_domain_model::slot::HostIncarnation { generation: 1, owner: 1 } }, false),
        (Command::RecordHostExited { task_id: ids.task.into(), incarnation: alondra_domain_model::slot::HostIncarnation { generation: 1, owner: 1 } }, false),
        (Command::GrantSlot { task_id: ids.task.into() }, false),
        (Command::StampQueued { task_ids: BTreeSet::from([ids.task.into()]), at: 1 }, false),
        (Command::ReconcileHosts { alive: BTreeMap::from([(ids.task.into(), alondra_domain_model::slot::HostIncarnation { generation: 1, owner: 1 })]), unknown: Default::default() }, false),
        (Command::ImportQueueTimes { since: BTreeMap::from([(ids.task.into(), 1)]) }, false),
        (Command::RecoverStoppedTasks { release: "0.0.0".into() }, true),
        (Command::RecordTaskStages { task_id: ids.task.into(), staged: false, reason: "Small".into(), selections: Default::default() }, false),
        (Command::RecordRunModel { task_id: ids.task.into(), agent: "agent".into(), model: "claude-opus-5-6".into() }, false),
        (Command::ProposeSpecs { task_id: ids.task.into(), level: crate::SpecLevel::Light, files: vec![], check: Default::default(), summary: None }, false),
        (Command::ReviseSpecs { task_id: ids.task.into(), expected: 1, level: crate::SpecLevel::Light, files: vec![], check: Default::default() }, false),
        (Command::RecordSpecSettings { task_id: ids.task.into(), problem: None }, false),
        (Command::RecordSpecsWritten { task_id: ids.task.into(), written: Default::default() }, false),
        (Command::RecordSpecsUnwritten { task_id: ids.task.into(), reason: "No space left on device".into() }, false),
        (Command::ObservePrChecks { pr_id: ids.pr.into(), head: "a".repeat(40), run: ChecksRun::Running }, false),
        (Command::RequestSpecChange { task_id: ids.task.into(), reason: "Missing case".into() }, false),
        (Command::ProposeAmendment { task_id: ids.task.into(), amendment_id: "a1".into(), files: vec![], check: Default::default(), summary: None }, false),
        (Command::ProposeDecision { task_id: ids.task.into(), decision: Default::default(), files: Default::default(), check: Default::default(), summary: None }, false),
        (Command::ReadyForValidation { pull_request: None, task_id: ids.task.into(), head: "a".repeat(40), items: vec![], scope: vec![], unpassed: vec![], own_decisions: None, language: None }, false),
        (Command::RecordValidation { task_id: ids.task.into(), subject: "billing/unit".into(), check: crate::ValidationKind::Suite, verdict: crate::ValidationVerdict::Met,
            reasoning: None, nearest_wrong: None, output: None, evidence: vec![], inputs: "sha256:0".into(), listed: None, head: None }, false),
        (Command::RecordValidations { task_id: ids.task.into(), results: vec![crate::ValidationResult { subject: "billing/unit".into(), kind: crate::ValidationKind::Suite, verdict: crate::ValidationVerdict::Met,
            reasoning: None, nearest_wrong: None, output: None, evidence: vec![], inputs: "sha256:0".into() }], listed: None, head: None }, false),
        (Command::EndValidation { task_id: ids.task.into(), findings: "It fails".into() }, false),
        (Command::RecordDeliveredValidation { task_id: ids.task.into(), validation: Default::default() }, false),
        (Command::RecordCommitReading { task_id: ids.task.into(), reading: crate::CommitReading { commit: "a".repeat(40), worktree: false, specs: true, owed: vec![], problems: vec![],
            since: None, changed: vec![], base: Some("b".repeat(40)), tip: Some("b".repeat(40)), pr_base: Some("main".into()), default_branch: Some("main".into()), spec_changes: vec![], uncovered: vec![], uncovered_count: 0, rejected: vec![], repository: None, merged: None, shared_ledger: None } }, false),
        (Command::BeginStageHandover { task_id: ids.task.into(), expected_selection: "fixture".into(), transition: "stage".into(), pending: alondra_core::model_selection::PendingTaskSelection {
            account: alondra_core::accounts::AccountKey::native(alondra_core::accounts::Provider::Claude),
            model: alondra_core::model_selection::ModelSelection { model: alondra_core::model_selection::ModelKey { provider: alondra_core::accounts::Provider::Claude, model: "fixture".into() }, reasoning_effort: None, catalog_revision: "fixture".into() }, reason: "The implementer takes it over".into(),
        }, trial_arm: None }, false),
        (Command::StageHandoverFailed { task_id: ids.task.into(), transition: Some("stage".into()), refused: false }, false),
        (Command::DeclarePostMergeWork { task_id: ids.task.into(), reason: Some("release.sh".into()), waits_for: vec![] }, false),
        (Command::RecordTaskCleanup { task_id: ids.task.into() }, false),
        (Command::AdmitExecution { provider: Default::default(), task_id: ids.task.into(), agent_id: "a".into(), conversation: "conversation".into(),
            instance: "instance".into(), host: "sdk-host".into(), model: None, account: None, leaves_limit: None }, false),
        (Command::RecordRuntimeFacts { task_id: ids.task.into(), generation: 1, facts: vec![RuntimeObservation::ResourceAvailable] }, false),
        (Command::RecordTurnBoundary { task_id: ids.task.into(), generation: 1, turn: "turn".into(), failure: None, failed: None }, false),
        (Command::ProbeClaudeAccess { provider: alondra_core::accounts::Provider::Claude, hold: ProviderHold::Outage, account: None, pool: None }, false),
        (Command::BeginAccountLogin { account: alondra_core::accounts::AccountKey::native(alondra_core::accounts::Provider::Codex), attempt: "attempt".into(), started_at: 0 }, true),
        (Command::CancelAccountLogin { account: alondra_core::accounts::AccountKey::native(alondra_core::accounts::Provider::Codex), attempt: "attempt".into() }, false),
        (Command::RecordAccountLogin { login: AccountLogin { account: alondra_core::accounts::AccountKey::native(alondra_core::accounts::Provider::Codex), attempt: "attempt".into(), started_at: 0, phase: AccountLoginPhase::Failed, challenge: None, error: None } }, false),
        (Command::RecordAccounts { accounts: vec![], reserve: alondra_core::usage::default_reserve() }, true),
        (Command::RecordAccountUsage { provider: alondra_core::accounts::Provider::Claude, account: alondra_core::accounts::AccountId::default_account(),
            reading: alondra_core::usage::UsageReading::default(), at: 1, day: "2026-10-21".into() }, true),
        (Command::RecordAccountPolicyRefused { provider: alondra_core::accounts::Provider::Codex, account: alondra_core::accounts::AccountId::default_account() }, false),
        (Command::RecordSessionWorked { account: alondra_core::accounts::AccountKey::native(alondra_core::accounts::Provider::Codex), cards: vec![ids.interaction.into()] }, true),
        (Command::RecordHostEnded { task_id: ids.task.into(), generation: 1, resumes: false, ended_work: vec![], by_alondra: false, end: None }, false),
        (Command::RecordClaudeHold { task_id: ids.task.into(), generation: 1, failure: SdkApiFailure { error: "rate_limit".into(), status: Some(429), resets_at: None, ..Default::default() } }, false),
        (Command::RecordNativeCut { task_id: ids.task.into(), generation: 1, turn: "turn".into(), cut: NativeCut::Unexplained, at: 0 }, false),
        (Command::RetryNativeTurns { now: 0 }, true),
        (Command::RecordHostReleased { task_id: ids.task.into(), generation: 1 }, false),
        (Command::RecordHostRetaken { task_id: ids.task.into(), generation: 1, end: None }, false),
        (Command::RecordCommandsStopped { task_id: ids.task.into(), at: StoppedAtRecord::Close, commands: vec![] }, false),
        (Command::RunCommands { task_id: ids.task.into(), interaction_id: "fresh-run".into(), commands: vec![] }, false),
        (Command::RecordCommandStarted { task_id: ids.task.into(), run: "run".into(), index: 0, boot: "boot".into(), at_ms: 1 }, false),
        (Command::RecordCommandEnded { task_id: ids.task.into(), run: "run".into(), index: 0, end: alondra_domain_model::command_runs::CommandEnd::Cut }, false),
        (Command::RecordGithubWait { task_id: ids.task.into(), agent_id: ids.agent.into(), delivery: "delivery".into() }, false),
        (Command::EndGithubWait { task_id: ids.task.into() }, false),
        (Command::RecordUnappliedEvidence { task_id: ids.task.into(), generation: 1, evidence: UnappliedEvidence::TurnEnd }, false),
        (Command::RecordHostState { task_id: ids.task.into(), generation: 1, state: HostReport::default(), handed: None }, false),
        (Command::RecordOwnerEnded { task_id: ids.task.into(), generation: 1, cause: OwnerEndCause::Panicked }, false),
        (Command::RecordForceUnapplied { task_id: ids.task.into(), generation: 1 }, false),
        (Command::RecordProviderIdle { task_id: ids.task.into(), generation: 1 }, false),
        (Command::RecordDoubtfulHandoff { task_id: ids.task.into(), generation: 1, input: "input".into(), text: "text".into(), resumes: false, by_alondra: false }, false),
        (Command::ReconcileRecoveryCards { task_id: ids.task.into() }, false),
        (Command::RecordHostLost { task_id: ids.task.into(), reason: "its host did not stop".into(), quiet: false, signed_out: false, node: None, cause: None, release: String::new() }, false),
        (Command::ResendUntakenInput { task_id: ids.task.into(), generation: 1, input: "input".into(), text: "text".into() }, false),
        (Command::RecordDroppedInput { task_id: ids.task.into(), generation: 1, input: "input".into(), text: "text".into() }, false),
        (Command::InterruptTurn { agent_id: ids.agent.into() }, false),
        (Command::ForceStopTurn { agent_id: ids.agent.into() }, false),
        (Command::RecordInterruptAccepted { task_id: ids.task.into(), generation: 1, turn: "turn".into() }, false),
        (Command::SetModel { task_id: ids.task.into(), model: "claude-opus".into() }, false),
        (Command::SetPermissionMode { task_id: ids.task.into(), mode: PermissionModeRecord::Plan }, false),
        (Command::ReadMcpStatus { task_id: ids.task.into() }, false),
        (Command::ReconnectMcp { task_id: ids.task.into(), server: "linear".into() }, false),
        (Command::StartMcpSignIn { task_id: ids.task.into(), server: "linear".into() }, false),
        (Command::ClearMcpSignIn { task_id: ids.task.into(), server: "linear".into() }, false),
        (Command::RecordMcpServers { task_id: ids.task.into(), generation: 1, servers: vec![] }, false),
        (Command::RecordToolsStarted { task_id: ids.task.into(), generation: 1 }, false),
        (Command::RunSpecs { task_id: ids.task.into(), interaction_id: "specs".into(), component: None, worktree: None }, false),
        (Command::RecordJudgmentLedger { task_id: ids.task.into(), card: ids.interaction.into(), unwritten: None }, false),
        (Command::RecordMcpSignIn { task_id: ids.task.into(), generation: 1, server: "linear".into(), sign_in: McpSignIn::Connected }, false),
        (Command::CompleteMcpSignIn { task_id: ids.task.into(), server: "linear".into(), state: "s".into() }, false),
        (Command::WaitForMcp { task_id: ids.task.into(), server: "linear".into() }, false),
        (Command::CompactEndedTasks { task_ids: vec![ids.task.into()] }, false),
        (Command::ClearCompleted { seen: 0 }, false),
        (Command::SetMergeMethod { method: MergeMethod::Rebase }, true),
        (Command::SetBranchUpdate { update: BranchUpdate::Merge }, true),
        (Command::RecordDecisionRequest { task_id: ids.task.into(), generation: 1, epoch: 1, hold: Hold::Permission, tool: Some("Bash".into()),
            input: serde_json::json!({"command": "make"}), mcp_server: None,
            prompt: DecisionPrompt::Card { body: "Run make".into(), options: Hold::Permission.options(), card: CardSpec::new(CardKind::Authorize, "Run make") } }, false),
        (Command::RefuseDecisionRequest { task_id: ids.task.into(), generation: 1, epoch: 1, reason: "It cannot be a card".into() }, false),
        (Command::RecordDecisionSettled { task_id: ids.task.into(), generation: 1, epoch: 1 }, false),
        (Command::RecordDecisionAborted { task_id: ids.task.into(), generation: 1, epoch: 1 }, false),
        (Command::RecordTaskWorktree { task_id: ids.task.into(), path: "/repo/.claude/worktrees/agent-a1".into(), origin: WorktreeOrigin::Subagent, branch: None }, false),
        (Command::ReleaseTaskWorktree { task_id: ids.task.into(), path: "/repo/.claude/worktrees/agent-a1".into(), end: WorktreeEnd::Removed }, false),
        (Command::MoveTaskWorktree { task_id: ids.task.into(), path: "/repo/.claude/worktrees/agent-a1".into(), to: "/volume/repo/agent-a1".into() }, false),
        (Command::TellNode { task_id: ids.task.into(), text: "Rebase on main".into(), from_user: false, answers: None }, false),
        (Command::NotePrOpened { task_id: ids.task.into(), host: "github.com".into(), repository: "me/app".into(), number: 1 }, false),
        (Command::RecordOpenedPr { task_id: ids.task.into(), host: "github.com".into(), repository: "me/app".into(), number: 1, head: "abc".into(),
            base: "main".into(), state: PrState::Open, merged_head: None, allowed_methods: vec![MergeMethod::Squash] }, false),
        (Command::AskToRegisterPr { task_id: ids.task.into() }, false),
        (Command::NotePrChanges { task_id: ids.task.into() }, false),
        (Command::RecordDistribution { policy: alondra_core::accounts::Policy::Chain, move_when_exhausted: true }, true),
        (Command::ChangeAccounts { provider: alondra_core::accounts::Provider::Claude,
            change: alondra_core::accounts::AccountChange::Remove { account: alondra_core::accounts::AccountId::default_account() } }, false),
        (Command::SetAccountOrder { order: vec![], expected_config_version: "fixture".into() }, false),
        (Command::RecordAccountConfiguration { order: vec![], version: "fixture".into() }, true),
        (Command::RecordAccountCredential { account: alondra_core::accounts::AccountKey::new(alondra_core::accounts::Provider::Antigravity, alondra_core::accounts::AccountId::parse("studio").unwrap()), set: true }, false),
        (Command::RecordModelCatalog { catalog: alondra_core::model_selection::AccountModelCatalog {
            account: alondra_core::accounts::AccountKey::native(alondra_core::accounts::Provider::Codex), revision: "fixture".into(),
            models: vec![], native_default: None, measured_at: 1,
        } }, false),
        (Command::RecordTaskSelection { task_id: ids.task.into(), selection: alondra_core::model_selection::TaskSelection::automatic(alondra_core::model_selection::ModelProfile::Implementation), pending: None }, false),
        (Command::RecordModelProfiles { profiles: Default::default(), version: "fixture".into() }, true),
        (Command::RecordImplementerTrial { trial: None }, true),
        (Command::AskRequestedChange { task_id: ids.task.into(), change_id: "c1".into(), element: "summary".into(), title: "Summary".into(), text: "Change it".into(), at: 1 }, false),
        (Command::EditRequestedChange { task_id: ids.task.into(), change_id: "c1".into(), text: "Change it again".into() }, false),
        (Command::RemoveRequestedChange { task_id: ids.task.into(), change_id: "c1".into() }, false),
        (Command::SendRequestedChanges { task_id: ids.task.into(), change_ids: vec!["c1".into()] }, false),
        (Command::DroppingRequestedChanges { take: Box::new(Command::AcceptDelivery { presentation_id: ids.interaction.into(), targets: vec![] }) }, false),
        (Command::SaveSpecEdit { task_id: ids.task.into(), expected: None, files: vec![], at: 1, reading: Default::default() }, false),
        (Command::ApplySpecEdit { task_id: ids.task.into(), expected: 1, reading: Default::default() }, false),
        (Command::DiscardSpecEdit { task_id: ids.task.into() }, false),
        (Command::DiscardingSpecEdit { take: Box::new(Command::AcceptDelivery { presentation_id: ids.interaction.into(), targets: vec![] }) }, false),
        (Command::SetModelProfile { provider: alondra_core::accounts::Provider::Codex, profile: alondra_core::model_selection::ModelProfile::Orchestrator,
            policy: alondra_core::model_selection::RoleModelPolicy::NativeDefault, expected_config_version: "fixture".into() }, false),
        (Command::ReplaceAccountConfiguration { accounts: alondra_core::accounts::AccountsConfig::fresh().to_toml(), expected_config_version: "fixture".into() }, false),
        (Command::RequestTaskSelection { task_id: ids.task.into(), expected_selection: "fixture".into(), selection: alondra_core::model_selection::TaskSelection::automatic(alondra_core::model_selection::ModelProfile::Implementation), pending: alondra_core::model_selection::PendingTaskSelection {
            account: alondra_core::accounts::AccountKey::native(alondra_core::accounts::Provider::Codex),
            model: alondra_core::model_selection::ModelSelection { model: alondra_core::model_selection::ModelKey { provider: alondra_core::accounts::Provider::Codex, model: "fixture".into() }, reasoning_effort: None, catalog_revision: "fixture".into() }, reason: "A user choice".into(),
        } }, false),
        (Command::MoveTask { task_id: ids.task.into(), expected_selection: "fixture".into(), account: alondra_core::accounts::AccountKey::native(alondra_core::accounts::Provider::Codex) }, false),
        (Command::DeferTaskMove { task_id: ids.task.into(), account: alondra_core::accounts::AccountKey::native(alondra_core::accounts::Provider::Codex) }, false),
        (Command::RecordFreshSession { task_id: ids.task.into(), cause: alondra_core::claude_account::MissingHistory::TranscriptDeleted.into() }, false),
        (Command::RecordCancelledNewSession { task_id: ids.task.into(), conversation: "c".into() }, false),
        (Command::AbortTaskSelection { task_id: ids.task.into(), selection: None, refused: None }, false),
        (Command::AdoptOpenPr { task_id: ids.task.into(), pr_id: ids.pr.into(), branch: "feature".into(), status: crate::OpenPrStatus { state: PrState::Open, head: "a".repeat(40),
            base: "main".into(), mergeable: crate::PrMergeable::Clean, checks: crate::PrChecks::Passed } }, true),
        (Command::ClosePrOfCancelledTask { task_id: ids.task.into(), pr_id: ids.pr.into(), branch: "feature".into(), status: crate::OpenPrStatus { state: PrState::Open, head: "a".repeat(40),
            base: "main".into(), mergeable: crate::PrMergeable::Clean, checks: crate::PrChecks::Passed } }, false),
        (Command::SettleOpenPr { task_id: ids.task.into(), status: crate::OpenPrStatus { state: PrState::Open, head: "a".repeat(40),
            base: "main".into(), mergeable: crate::PrMergeable::Clean, checks: crate::PrChecks::Passed } }, false),
    ];
    let mut covered = vec![false; COMMAND_KINDS];
    for (command, _) in &list {
        covered[variant_index(command)] = true;
    }
    assert!(covered.iter().all(|c| *c), "every command kind must be exercised");
    list
}
fn assert_all_rejected(base: &DomainState, actors: &[Actor], ids: &Ids) {
    for (command, creates) in commands_naming(ids) {
        if creates {
            continue;
        }
        for actor in actors {
            let mut s = base.clone();
            let error = exec(&mut s, actor.clone(), command.clone())
                .expect_err(&format!("{actor:?} with {command:?} must be rejected"));
            assert!(!error.code.is_empty(), "rejection needs a typed code");
            assert_eq!(s, *base, "rejected {command:?} changed state");
        }
    }
}
#[test]
fn unknown_and_foreign_ids_are_typed_rejections_never_panics() {
    let actors = [
        user(),
        agent(),
        Actor::Agent {
            agent_id: "ghost".into(),
        },
        Actor::Orchestrator { generation: 0 },
        Actor::System,
    ];
    let unknown = Ids {
        task: "missing-task",
        agent: "missing-agent",
        interaction: "missing-interaction",
        document: "missing-document",
        revision: "missing-revision",
        pr: "missing-pr",
        request: "missing-request",
        authorization: "missing-authorization",
        schedule: "missing-schedule",
        run: "missing-run",
    };
    assert_all_rejected(&DomainState::new("epoch"), &actors, &unknown);
    let mut s = fixture();
    assert_all_rejected(&s, &actors, &unknown);

    exec(&mut s, Actor::System, Command::RegisterAgent { agent_id: "b".into(), name: "Instance B".into(), at: 0 }).unwrap();
    exec(&mut s, orchestrator(), Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "t2".into(), request_id: "r".into(),
        title: "Other".into(), agent_id: Some("b".into()), review_prs: true,
        dependencies: BTreeSet::new(), stack: None,
        launch: Some(crate::LaunchPlan::new("node", "/tmp")), }).unwrap();
    let b = Actor::Agent { agent_id: "b".into() };
    exec(&mut s, b.clone(), Command::StartTask { task_id: "t2".into() }).unwrap();
    exec(&mut s, b.clone(), Command::RegisterPr { task_id: "t2".into(), pr_id: "pr2".into(),
        host: "github.com".into(), repository: "owner/repo".into(), number: 2,
        head: "head1".into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None }).unwrap();
    exec(&mut s, b.clone(), Command::CreateDocument { task_id: "t2".into(), document_id: "doc2".into(),
        title: "Doc".into(), revision_id: "rev2".into(), content_digest: "c".repeat(64),
        content_reference: "files/c".into(), role: "spec".into() }).unwrap();
    exec(&mut s, b.clone(), Command::PresentResult { checklist: Vec::new(), attachments: vec![], task_id: "t2".into(),
        interaction_id: "pres2".into(), body: "Done".into(),
        targets: vec![DeliveryTarget::PullRequest { pr_id: "pr2".into(), head: "head1".into() }],
        is_final: true, nothing_to_review: false, card: crate::CardSpec::delivery("Review the result", &[], true) }).unwrap();
    exec(&mut s, user(), Command::AuthorizeMerge { authorization_id: "auth2".into(),
        presentation_id: "pres2".into(), pr_id: "pr2".into(), expected_head: "head1".into(),
        method: MergeMethod::Squash, despite_pending_message: false }).unwrap();
    exec(&mut s, b.clone(), Command::AskQuestion { attachments: vec![], interaction_id: "q2".into(),
        scope: Scope::Task { task_id: "t2".into() }, recipient: Recipient::User, body: "Q?".into(),
        blocking: false, options: vec![QuestionOption { id: "yes".into(), label: "Yes".into(), description: None }], card: crate::CardSpec::derived(crate::CardKind::Provide, "Answer the question") }).unwrap();
    let foreign = Ids {
        task: "t2",
        agent: "b",
        interaction: "pres2",
        document: "doc2",
        revision: "rev2",
        pr: "pr2",
        request: "r",
        authorization: "auth2",
        schedule: "missing-schedule",
        run: "missing-run",
    };
    let outsiders = [agent(), Actor::Agent { agent_id: "ghost".into() }];
    for (command, creates) in commands_naming(&foreign) {
        if creates || !matches!(command, Command::StartTask { .. } | Command::PublishInformation { .. }
            | Command::AskQuestion { .. } | Command::RequestAction { .. } | Command::AnswerQuestion { .. }
            | Command::CreateDocument { .. } | Command::ReviseDocument { .. } | Command::RegisterPr { .. }
            | Command::LinkInteractionSubject { .. } | Command::PresentResult { .. }
            | Command::ClaimMergeAuthorization { .. } | Command::PublishStackReadiness { .. }
            | Command::CompleteTask { .. }) {
            continue;
        }
        for actor in &outsiders {
            let mut next = s.clone();
            let error = exec(&mut next, actor.clone(), command.clone())
                .expect_err(&format!("{actor:?} must not act on another Agent's Task with {command:?}"));
            assert!(matches!(error.code.as_str(), "not_assigned" | "no_task" | "forbidden"), "{command:?}: {}", error.code);
            assert_eq!(next, s);
        }
    }
    for (command, _) in commands_naming(&foreign) {
        for actor in &actors {
            let _ = exec(&mut s.clone(), actor.clone(), command.clone());
        }
    }
}
#[test]
fn an_external_merge_settles_the_delivery_without_authorization_or_acceptance() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    merged_by_someone_else(&mut s);
    assert!(s.merge_authorizations.is_empty());
    end_node(&mut s, "t");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done);
    reject_unchanged(&mut s, user(), Command::AcceptDelivery { presentation_id: "d".into(), targets: pr_targets() },
        "task_not_active");
}

#[test]
fn a_handed_schedule_launch_assigns_its_task_to_the_registered_session_once() {
    let mut state = fixture();
    let mut schedule = schedule();
    schedule.title = "Updated review".into();
    exec(&mut state, Actor::System, Command::CreateSchedule { schedule }).unwrap();
    exec(&mut state, Actor::System, Command::ClaimScheduleRun {
        schedule_id: "schedule-1".into(), run_id: "run-1".into(), origin: ScheduleRunOrigin::Due,
        now: 100, next_after_now: Some(200), expected_schedule_revision: None,
    }).unwrap();
    let (request, task) = scheduled_request_task("scheduled-request", "scheduled-task");
    exec(&mut state, Actor::System, Command::RecordScheduleRunSent {
        run_id: "run-1".into(), request, task, launch: scheduled_launch(), finished_at: 101,
    }).unwrap();
    exec(&mut state, Actor::System, Command::ClaimScheduleLaunch { run_id: "run-1".into(), now: 102 }).unwrap();
    reject_unchanged(&mut state, Actor::System, Command::RecordScheduleLaunchHanded {
        run_id: "run-1".into(), session_id: Some("ab1234".into()),
        agent_id: Some("never-registered".into()), finished_at: 103,
    }, "not_found");
    reject_unchanged(&mut state, agent(), Command::RecordScheduleLaunchHanded {
        run_id: "run-1".into(), session_id: Some("ab1234".into()), agent_id: Some("a".into()), finished_at: 103,
    }, "forbidden");
    let before = state.tasks[&TaskId::from("scheduled-task")].revision;
    exec(&mut state, Actor::System, Command::RecordScheduleLaunchHanded {
        run_id: "run-1".into(), session_id: Some("ab1234".into()), agent_id: Some("a".into()), finished_at: 103,
    }).unwrap();
    let task = &state.tasks[&TaskId::from("scheduled-task")];
    assert_eq!(task.agent_id, Some("a".into()));
    assert!(task.revision > before, "assignment moves the Task revision");
    let launch = state.schedule.runs[&ScheduleRunId::from("run-1")].launch.as_ref().unwrap();
    assert_eq!(launch.agent_id, Some("a".into()));
    assert_eq!(launch.session_id.as_deref(), Some("ab1234"));
    reject_unchanged(&mut state, Actor::System, Command::RecordScheduleLaunchHanded {
        run_id: "run-1".into(), session_id: Some("ab1234".into()), agent_id: Some("a".into()), finished_at: 104,
    }, "conflict");
    exec(&mut state, Actor::System, Command::PublishInformation {
        attachments: vec![], interaction_id: "i".into(),
        scope: Scope::Task { task_id: "scheduled-task".into() }, recipient: Recipient::User, body: "Started".into(), card: crate::CardSpec::derived(crate::CardKind::Know, "Read the update"),
    }).unwrap();
    state.validate().unwrap();
}

#[test]
fn a_held_hook_question_reaches_the_user_and_its_answer_never_enters_the_outbox() {
    let mut s = fixture();
    let held = |id: &str, hold: Hold| Command::HoldHook { interaction_id: id.into(), task_id: "t".into(),
        agent_id: "a".into(), hold, body: if hold == Hold::Plan { "- [ ] Clean the build" } else { "Bash: rm -rf build" }.into(), options: hold.options(), card: crate::CardSpec::derived(crate::CardKind::Authorize, "Allow the call") };
    reject_unchanged(&mut s, agent(), held("h", Hold::Permission), "forbidden");
    let outcome = exec(&mut s, Actor::System, held("h", Hold::Permission)).unwrap();
    assert_eq!(outcome.effects, [DomainEffect::NotifyUser { task_id: Some("t".into()), interaction_id: "h".into() }]);
    let interaction = &s.interactions[&"h".into()];
    assert_eq!((&interaction.author, &interaction.recipient, interaction.blocking),
        (&Author::Agent { agent_id: "a".into() }, &Recipient::User, true));
    assert_eq!(s.holds[&"h".into()], Hold::Permission);
    let kinds = |s: &DomainState| inbox_items(&s).iter().map(|item| item.kind.clone()).collect::<Vec<_>>();
    assert_eq!(kinds(&s), ["permission"]);
    exec(&mut s, Actor::System, held("p", Hold::Plan)).unwrap();
    assert_eq!(kinds(&s), ["permission", "plan"]);
    let mut inputs = BTreeMap::new();
    inputs.insert(Hold::NOTE.to_owned(), InputValue::Text("Branch first".into()));
    let answered = exec(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: "h".into(),
        option_id: Hold::DENY.into(), inputs }).unwrap();
    assert!(answered.effects.is_empty(), "the hook hands the answer: {:?}", answered.effects);
    exec(&mut s, Actor::System, Command::Withdraw { interaction_id: "p".into() }).unwrap();
    assert!(s.interactions[&"p".into()].withdrawn);
    exec(&mut s, agent(), Command::AskQuestion { attachments: vec![], interaction_id: "q".into(),
        scope: Scope::Task { task_id: "t".into() }, recipient: Recipient::User, body: "Which?".into(),
        blocking: true, options: Hold::Permission.options(), card: crate::CardSpec::derived(crate::CardKind::Provide, "Answer the question") }).unwrap();
    reject_unchanged(&mut s, Actor::System, Command::Withdraw { interaction_id: "q".into() }, "forbidden");
    let ordinary = exec(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: "q".into(),
        option_id: Hold::ALLOW.into(), inputs: BTreeMap::new() }).unwrap();
    assert!(matches!(ordinary.effects[..], [DomainEffect::NotifyAgent { .. }]));
}

fn hand_back(s: &mut DomainState, actor: Actor, instruction: Instruction) -> Result<CommandOutcome, DomainError> {
    exec(s, actor, Command::SubmitFeedback { merge_failure: None, attachments: vec![], presentation_id: "d".into(), targets: pr_targets(),
        body: "Back to you".into(), instruction })
}

fn waiting(s: &DomainState, id: &str) -> bool {
    s.item(&s.interactions[&id.into()]).pending
}

#[test]
fn a_delivery_sent_back_with_an_instruction_waits_on_its_agent_until_it_presents_again() {
    for instruction in [Instruction::Changes, Instruction::Question, Instruction::Reply, Instruction::Conflicts] {
        let mut s = fixture();
        register(&mut s);
        present(&mut s, "d", pr_targets());
        assert!(waiting(&s, "d"));
        let actor = if instruction == Instruction::Conflicts { Actor::System } else { user() };
        let outcome = hand_back(&mut s, actor, instruction).unwrap();
        assert!(matches!(&outcome.effects[..], [DomainEffect::NotifyAgent { message, .. }]
            if message == &instruction.message("Back to you")));
        assert!(!waiting(&s, "d"), "{instruction:?}");
        assert_eq!((s.tasks[&"t".into()].state, s.task_handed_back(&"t".into())), (TaskState::Running, Some(instruction)));
        exec(&mut s, Actor::System, Command::PublishInformation { attachments: vec![], interaction_id: "note".into(),
            scope: Scope::Task { task_id: "t".into() }, recipient: Recipient::User, body: "It uses the new API".into(), card: crate::CardSpec::derived(crate::CardKind::Know, "Read the update") }).unwrap();
        assert!(!waiting(&s, "d"), "{instruction:?}: another word from the Agent never brings the delivery back");
        assert_eq!(s.task_handed_back(&"t".into()), Some(instruction));
        present(&mut s, "d2", pr_targets());
        assert!(waiting(&s, "d2"));
        assert_eq!((s.tasks[&"t".into()].state, s.task_handed_back(&"t".into())), (TaskState::ForYourReview, None));
    }
}

fn node(s: &mut DomainState, event: NodeEvent) {
    exec(s, Actor::System, Command::MoveNode { agent_id: "a".into(), event}).unwrap();
}

fn pending_ids(s: &DomainState) -> Vec<String> {
    inbox_items(&s).into_iter().filter(|item| item.pending)
        .map(|item| item.id.trim_start_matches("interaction:").to_owned()).collect()
}

/// t-redraft-blurry-mode, 14 October: the user replied on result-3 twice and on result-4, the node
/// got each reply, but the result kept waiting for the user until the node presented again.
#[test]
fn a_reply_to_a_delivery_takes_it_out_of_the_queue_and_nothing_later_brings_it_back() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    assert_eq!(pending_ids(&s), ["d"]);
    let outcome = hand_back(&mut s, user(), Instruction::Reply).unwrap();
    assert!(matches!(&outcome.effects[..], [DomainEffect::NotifyAgent { message, .. }]
        if message == &Instruction::Reply.message("Back to you")));
    assert!(pending_ids(&s).is_empty(), "the user already answered: nothing waits for them");
    assert_eq!((s.tasks[&"t".into()].state, s.task_handed_back(&"t".into())), (TaskState::Running, Some(Instruction::Reply)));
    assert!(!matches!(s.attention(&s.tasks[&"t".into()]), Attention::Act(_)));

    exec(&mut s, Actor::System, Command::PublishInformation { attachments: vec![], interaction_id: "note".into(),
        scope: Scope::Task { task_id: "t".into() }, recipient: Recipient::User, body: "It uses the new API".into(),
        card: crate::CardSpec::derived(crate::CardKind::Know, "Read the update") }).unwrap();
    exec(&mut s, user(), Command::MarkRead { interaction_id: "note".into() }).unwrap();
    let mut reloaded: DomainState = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
    reloaded.derive_states();
    for (when, state) in [("after a read", &s), ("after reloading the state", &reloaded)] {
        assert!(!pending_ids(state).contains(&"d".to_owned()), "{when}: {:?}", pending_ids(state));
        assert_eq!(state.tasks[&"t".into()].state, TaskState::Running, "{when}");
    }

    present(&mut s, "d2", pr_targets());
    assert!(pending_ids(&s).contains(&"d2".to_owned()) && !pending_ids(&s).contains(&"d".to_owned()), "the next presentation is a new card");
    assert_eq!((s.tasks[&"t".into()].state, s.task_handed_back(&"t".into())), (TaskState::ForYourReview, None));
}

#[test]
fn a_replied_delivery_comes_back_once_its_node_cannot_act_on_the_reply() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    hand_back(&mut s, user(), Instruction::Reply).unwrap();
    assert!(!waiting(&s, "d"));
    node(&mut s, NodeEvent::SessionClosed);
    assert!(waiting(&s, "d"), "the user can accept it while the node is away");
}

#[test]
fn a_reply_to_a_node_that_cannot_act_keeps_the_delivery_in_front_of_the_user() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    node(&mut s, NodeEvent::Paused { pause: Pause { reason: PauseReason::Memory, since: 0, cut: None, turn_since: None,
        cleanup: PauseCleanup::Pending, released: false } });
    hand_back(&mut s, user(), Instruction::Reply).unwrap();
    assert!(waiting(&s, "d"), "nobody acts on the reply now, so the delivery stays");
    assert_eq!(s.task_handed_back(&"t".into()), None);
}

#[test]
fn every_instruction_but_conflicts_ends_by_asking_the_agent_to_present_again() {
    for instruction in [Instruction::Changes, Instruction::Question, Instruction::Reply] {
        let message = instruction.message("Use the new API");
        assert!(message.contains("Use the new API") && message.contains("present the result again with present_result"), "{message}");
    }
    assert_eq!(Instruction::Conflicts.message("Alondra's own words"), "Alondra's own words");
}

#[test]
fn alondra_alone_sends_only_conflicts_and_an_agent_never_sends_back() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    for (actor, instruction) in [(Actor::System, Instruction::Changes), (Actor::System, Instruction::Question),
        (agent(), Instruction::Conflicts)] {
        let before = s.clone();
        assert_eq!(hand_back(&mut s, actor, instruction).unwrap_err().code, "forbidden");
        assert_eq!(s, before);
    }
    hand_back(&mut s, Actor::System, Instruction::Conflicts).unwrap();
    let InteractionPayload::Delivery { feedback, .. } = &s.interactions[&"d".into()].payload else { unreachable!() };
    assert_eq!((feedback[0].user_id.as_str(), feedback[0].instruction), (Feedback::ALONDRA, Instruction::Conflicts));
}

#[test]
fn a_permission_offers_always_between_allow_and_deny_only_when_asked() {
    let ids = |always| Hold::Permission.options_offering(always).into_iter().map(|o| o.id).collect::<Vec<_>>();
    assert_eq!(ids(true), ["allow", "always", "deny"]);
    assert_eq!(ids(false), ["allow", "deny"]);
    assert_eq!(Hold::Permission.options(), Hold::Permission.options_offering(false));
    assert!(!Hold::Permission.approves(Hold::ALWAYS), "always is its own answer, not the plain yes");
}

#[test]
fn a_node_cannot_send_the_user_a_notice_and_the_orchestrator_none_about_the_users_request() {
    let mut s = fixture();
    let notice = |id: &str, recipient: Recipient| Command::PublishInformation {
        attachments: vec![], interaction_id: id.into(), scope: Scope::Task { task_id: "t".into() }, recipient,
        body: "Update".into(), card: crate::CardSpec::derived(crate::CardKind::Know, "Read the update"),
    };
    let error = exec(&mut s, agent(), notice("n", Recipient::User)).unwrap_err();
    assert_eq!(error.code, "forbidden");
    assert!(error.to_string().contains("send notices"), "{error}");
    reject_unchanged(&mut s, agent(), notice("n", Recipient::User), "forbidden");
    exec(&mut s, Actor::System, notice("system", Recipient::User)).unwrap();
    reject_unchanged(&mut s, orchestrator(), notice("orchestrator", Recipient::User), "outcome_card");
}
#[test]
fn releasing_a_task_whose_node_the_user_closed_puts_it_back_to_not_started_with_no_agent() {
    let mut s = fixture();
    exec(&mut s, agent(), Command::StartTask { task_id: "t".into() }).unwrap();
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Running);
    let release = Command::ReleaseTask { task_id: "t".into(), reason: "node closed by the user".into(), relaunch: Relaunch::AskUser, cwd: None };
    reject_unchanged(&mut s, user(), release.clone(), "forbidden");
    reject_unchanged(&mut s, agent(), release.clone(), "forbidden");
    exec(&mut s, Actor::System, release.clone()).unwrap();
    let task = &s.tasks[&"t".into()];
    assert_eq!((task.state, task.agent_id.clone(), task.started), (TaskState::NotStarted, None, false));
    assert!(s.agents.contains_key(&"a".into()), "the closed agent stays on record");
    reject_unchanged(&mut s, Actor::System, release, "conflict");
    register_b(&mut s);
    exec(&mut s, user(), Command::AssignTask { task_id: "t".into(), agent_id: "b".into(), model: None }).unwrap();
    exec(&mut s, agent_b(), Command::StartTask { task_id: "t".into() }).unwrap();
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Running, "a new node takes the freed task up again");
}

/// F-STORE-4: who starts a released task's next node, and where, is written by the commit that
/// releases it, never by a later write a crash or a full disk can lose. A node that takes the task
/// again, or its end, clears it.
#[test]
fn a_released_task_keeps_who_starts_its_next_node_in_the_commit_that_releases_it() {
    let mut s = fixture();
    exec(&mut s, agent(), Command::StartTask { task_id: "t".into() }).unwrap();
    let out = exec(&mut s, Actor::System, Command::ReleaseTask { task_id: "t".into(), reason: "node closed by the user".into(),
        relaunch: Relaunch::AskUser, cwd: Some("/work/app".into()) }).unwrap();
    assert!(out.changed);
    assert_eq!(s.tasks[&"t".into()].released, Some(ClosedNode { name: "Instance A".into(), cwd: Some("/work/app".into()), relaunch: Relaunch::AskUser }));
    register_b(&mut s);
    exec(&mut s, user(), Command::AssignTask { task_id: "t".into(), agent_id: "b".into(), model: None }).unwrap();
    assert_eq!(s.tasks[&"t".into()].released, None, "a new node took it");

    exec(&mut s, agent_b(), Command::StartTask { task_id: "t".into() }).unwrap();
    exec(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Gone, agent_id: Some("b".into()) }).unwrap();
    assert_eq!(s.tasks[&"t".into()].released, Some(ClosedNode { name: "Instance B".into(), cwd: None, relaunch: Relaunch::ByItself }),
        "a node that ends while its task still has work releases it for Alondra to relaunch");
    exec(&mut s, user(), Command::CancelTask { task_id: "t".into(), reason: None }).unwrap();
    assert_eq!(s.tasks[&"t".into()].released, None, "an ended task waits for no node");
}

#[test]
fn a_finished_task_is_not_released() {
    let mut s = fixture();
    exec(&mut s, user(), Command::CancelTask { task_id: "t".into(), reason: None }).unwrap();
    reject_unchanged(&mut s, Actor::System, Command::ReleaseTask { task_id: "t".into(), reason: "node closed by the user".into(), relaunch: Relaunch::AskUser, cwd: None }, "task_not_active");
}

fn merge_observed(s: &mut DomainState) -> CommandOutcome {
    exec(s, Actor::System, Command::ObservePrState { pr_id: "pr".into(), head: "head1".into(),
        base: "main".into(), state: PrState::Merged, merged_head: Some("head1".into()) }).unwrap()
}
fn sent_to_node(out: &CommandOutcome) -> Vec<String> {
    out.effects.iter().filter_map(|e| match e {
        DomainEffect::NotifyAgent { message, .. } => Some(message.clone()),
        _ => None,
    }).collect()
}
fn accept_text(s: &mut DomainState) -> CommandOutcome {
    present(s, "final", text());
    exec(s, user(), Command::AcceptDelivery { presentation_id: "final".into(), targets: text() }).unwrap()
}
fn second_task(s: &mut DomainState, id: &str, agent_id: Option<&str>) {
    exec(s, orchestrator(), Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: id.into(), request_id: "r".into(), title: "Second".into(),
        agent_id: agent_id.map(Into::into), review_prs: false, dependencies: BTreeSet::new(), stack: None,
        launch: Some(crate::LaunchPlan::new("node", "/tmp")), }).unwrap();
}
#[test]
fn accepting_and_merging_a_pr_wakes_the_node_only_to_clean_up() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    let accepted = exec(&mut s, user(), Command::AcceptDelivery { presentation_id: "d".into(), targets: pr_targets() }).unwrap();
    assert_eq!(s.tasks[&"t".into()].state, TaskState::WaitingDependency);
    assert!(s.tasks[&"t".into()].wrap_up.asked_at.is_none(), "merge pending: no cleanup yet");
    assert!(sent_to_node(&accepted).is_empty(), "nothing for the node to do while Alondra merges");
    let merged = merge_observed(&mut s);
    assert_eq!(sent_to_node(&merged), vec![cleanup_request("Result", &"t".into(), &[])]);
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Closing);
}
#[test]
fn a_pr_merged_on_the_remote_during_review_moves_the_task_to_closing_without_acceptance() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    merge_observed(&mut s);
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Closing);
    assert!(s.tasks[&"t".into()].wrap_up.asked_at.is_some());
}
#[test]
fn recording_the_node_end_makes_a_closing_task_done() {
    let mut s = fixture();
    accept_text(&mut s);
    end_node(&mut s, "t");
    let t = &s.tasks[&"t".into()];
    assert_eq!(t.state, TaskState::Done);
    assert_eq!(t.wrap_up.node, Some(NodeEnd::Closed));
}
#[test]
fn only_alondra_records_a_node_end() {
    let mut s = fixture();
    accept_text(&mut s);
    for actor in [agent(), orchestrator(), user()] {
        reject_unchanged(&mut s, actor, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: None }, "forbidden");
    }
}
#[test]
fn a_node_end_needs_a_closing_or_terminal_task() {
    let mut s = fixture();
    reject_unchanged(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::KeptByUser, agent_id: None }, "not_closing");
    present(&mut s, "final", text());
    reject_unchanged(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::UsersOwn, agent_id: None }, "not_closing");
}
#[test]
fn a_node_removed_while_its_task_went_back_to_work_leaves_the_task_without_a_node() {
    let mut s = fixture();
    accept_text(&mut s);
    exec(&mut s, user(), Command::SubmitFeedback { merge_failure: None, attachments: vec![], presentation_id: "final".into(),
        targets: text(), body: "One more thing".into(), instruction: Instruction::Changes }).unwrap();
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Running);
    exec(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: None }).unwrap();
    let t = &s.tasks[&"t".into()];
    assert_eq!((t.state, t.agent_id.clone(), t.started), (TaskState::NotStarted, None, false), "ready to be relaunched, never working without a node");
    assert!(t.wrap_up.is_default(), "a new node closes with its own cleanup");
}
#[test]
fn the_same_node_end_twice_changes_nothing_and_another_is_a_conflict() {
    let mut s = fixture();
    accept_text(&mut s);
    end_node(&mut s, "t");
    let again = exec(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: None }).unwrap();
    assert!(!again.changed);
    reject_unchanged(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Gone, agent_id: None }, "conflict");
}
#[test]
fn only_the_tasks_node_confirms_its_cleanup_and_only_while_it_closes() {
    let mut s = fixture();
    register_b(&mut s);
    reject_unchanged(&mut s, agent(), Command::ConfirmCleanup { task_id: "t".into(), discard: Vec::new(), not_done: vec![] }, "not_closing");
    accept_text(&mut s);
    reject_unchanged(&mut s, agent_b(), Command::ConfirmCleanup { task_id: "t".into(), discard: Vec::new(), not_done: vec![] }, "not_assigned");
    exec(&mut s, agent(), Command::ConfirmCleanup { task_id: "t".into(), discard: Vec::new(), not_done: vec![] }).unwrap();
    assert_eq!(s.tasks[&"t".into()].wrap_up.cleaned_at, Some(s.revision));
    end_node(&mut s, "t");
    reject_unchanged(&mut s, agent(), Command::ConfirmCleanup { task_id: "t".into(), discard: Vec::new(), not_done: vec![] }, "task_not_active");
}
fn post_merge_work(reason: Option<&str>) -> Command {
    Command::DeclarePostMergeWork { task_id: "t".into(), reason: reason.map(str::to_owned), waits_for: vec![] }
}
#[test]
fn only_the_tasks_node_declares_work_after_the_merge_and_cleanup_done_ends_it() {
    let mut s = fixture();
    register_b(&mut s);
    accept_text(&mut s);
    reject_unchanged(&mut s, agent_b(), post_merge_work(Some("release.sh")), "not_assigned");
    reject_unchanged(&mut s, user(), post_merge_work(Some("release.sh")), "not_assigned");
    exec(&mut s, agent(), post_merge_work(Some("  release.sh publishes 0.2.54  "))).unwrap();
    assert_eq!(s.tasks[&"t".into()].wrap_up.post_merge_work, Some(PostMergeWork { reason: "release.sh publishes 0.2.54".into(), declared_at: s.revision, turn_since: false }));
    exec(&mut s, agent(), post_merge_work(Some(" "))).unwrap();
    assert_eq!(s.tasks[&"t".into()].wrap_up.post_merge_work, None, "a blank reason ends it");
    exec(&mut s, agent(), post_merge_work(Some(&"x".repeat(500)))).unwrap();
    assert!(s.tasks[&"t".into()].wrap_up.post_merge_work.as_ref().unwrap().reason.chars().count() <= alondra_domain_model::checks::POST_MERGE_WORK_MAX);
    exec(&mut s, agent(), Command::ConfirmCleanup { task_id: "t".into(), discard: Vec::new(), not_done: vec![] }).unwrap();
    assert_eq!(s.tasks[&"t".into()].wrap_up.post_merge_work, None);
    end_node(&mut s, "t");
    reject_unchanged(&mut s, agent(), post_merge_work(Some("release.sh")), "task_not_active");
}
#[test]
fn work_declared_before_delivering_keeps_the_merged_task_in_progress_until_it_ends() {
    let mut s = fixture();
    register(&mut s);
    exec(&mut s, agent(), post_merge_work(Some("publish the release"))).unwrap();
    present(&mut s, "d", pr_targets());
    exec(&mut s, user(), Command::AcceptDelivery { presentation_id: "d".into(), targets: pr_targets() }).unwrap();
    let merged = merge_observed(&mut s);
    assert_eq!(sent_to_node(&merged), vec![post_merge_reminder("Result", &"t".into(), "publish the release")]);
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Running, "accepting the PR does not close a task with work left");
    exec(&mut s, agent(), post_merge_work(None)).unwrap();
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Closing);
    exec(&mut s, agent(), Command::ConfirmCleanup { task_id: "t".into(), discard: Vec::new(), not_done: vec![] }).unwrap();
    end_node(&mut s, "t");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done);
}
#[test]
fn work_declared_while_closing_takes_the_task_back_to_in_progress() {
    let mut s = fixture();
    accept_text(&mut s);
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Closing);
    exec(&mut s, agent(), post_merge_work(Some("release.sh"))).unwrap();
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Running);
    exec(&mut s, agent(), Command::ConfirmCleanup { task_id: "t".into(), discard: Vec::new(), not_done: vec![] }).unwrap();
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Closing);
}
#[test]
fn alondra_closing_the_node_never_ends_its_work_after_the_merge_but_the_session_ending_does() {
    let mut s = fixture();
    accept_text(&mut s);
    exec(&mut s, agent(), post_merge_work(Some("release.sh"))).unwrap();
    reject_unchanged(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: None }, "post_merge_running");
    assert!(s.post_merge_owed(&s.tasks[&"t".into()]));
    exec(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Gone, agent_id: None }).unwrap();
    assert_eq!(s.tasks[&"t".into()].wrap_up.post_merge_work, None);
    assert!(!s.post_merge_owed(&s.tasks[&"t".into()]));
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done);
}
#[test]
fn a_second_cleanup_confirmation_moves_its_revision() {
    let mut s = fixture();
    accept_text(&mut s);
    exec(&mut s, agent(), Command::ConfirmCleanup { task_id: "t".into(), discard: Vec::new(), not_done: vec![] }).unwrap();
    let first = s.tasks[&"t".into()].wrap_up.cleaned_at.unwrap();
    exec(&mut s, agent(), Command::ConfirmCleanup { task_id: "t".into(), discard: Vec::new(), not_done: vec![] }).unwrap();
    assert!(s.tasks[&"t".into()].wrap_up.cleaned_at.unwrap() > first);
}
#[test]
fn the_cleanup_request_is_sent_once_even_when_a_blocking_question_interrupts_it() {
    let mut s = fixture();
    let accepted = accept_text(&mut s);
    assert_eq!(sent_to_node(&accepted).len(), 1);
    let asked_at = s.tasks[&"t".into()].wrap_up.asked_at;
    let question = exec(&mut s, agent(), Command::AskQuestion {
        attachments: vec![], interaction_id: "q".into(), scope: Scope::Task { task_id: "t".into() },
        recipient: Recipient::User, body: "Delete the cache?".into(), blocking: true,
        options: vec![QuestionOption { id: "yes".into(), label: "Yes".into(), description: None }],
        card: crate::CardSpec::derived(crate::CardKind::Provide, "Answer the question"),
    }).unwrap();
    assert_eq!(s.tasks[&"t".into()].state, TaskState::NeedsYou);
    assert!(!sent_to_node(&question).iter().any(|m| m.contains("cleanup_done")));
    let answered = exec(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: "q".into(),
        option_id: "yes".into(), inputs: BTreeMap::new() }).unwrap();
    assert!(!sent_to_node(&answered).iter().any(|m| m.contains("cleanup_done")), "{:?}", sent_to_node(&answered));
    assert_eq!(s.tasks[&"t".into()].wrap_up.asked_at, asked_at);
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Closing);
}
#[test]
fn feedback_on_an_accepted_text_delivery_during_cleanup_takes_the_task_back_and_forgets_the_cleanup() {
    let mut s = fixture();
    accept_text(&mut s);
    exec(&mut s, agent(), Command::ConfirmCleanup { task_id: "t".into(), discard: Vec::new(), not_done: vec![] }).unwrap();
    exec(&mut s, user(), Command::SubmitFeedback { merge_failure: None, attachments: vec![], presentation_id: "final".into(),
        targets: text(), body: "One more thing".into(), instruction: Instruction::Changes }).unwrap();
    let t = &s.tasks[&"t".into()];
    assert_eq!(t.state, TaskState::Running);
    assert!(t.wrap_up.asked_at.is_none() && t.wrap_up.cleaned_at.is_none());
    present(&mut s, "final2", text());
    let again = exec(&mut s, user(), Command::AcceptDelivery { presentation_id: "final2".into(), targets: text() }).unwrap();
    assert_eq!(sent_to_node(&again), vec![cleanup_request("Result", &"t".into(), &[])]);
}
#[test]
fn feedback_on_a_merged_delivery_during_cleanup_is_refused() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    merge_observed(&mut s);
    reject_unchanged(&mut s, user(), Command::SubmitFeedback { merge_failure: None, attachments: vec![], presentation_id: "d".into(),
        targets: pr_targets(), body: "More".into(), instruction: Instruction::Changes }, "task_closing");
}
#[test]
fn cancelling_a_task_tells_its_node_to_stop_and_marks_it_for_closing() {
    let mut s = fixture();
    let out = exec(&mut s, user(), Command::CancelTask { task_id: "t".into(), reason: None }).unwrap();
    assert_eq!(sent_to_node(&out), vec![cancelled_notice("Result")]);
    assert!(s.tasks[&"t".into()].wrap_up.close_cancelled);
    second_task(&mut s, "u", None);
    let out = exec(&mut s, user(), Command::CancelTask { task_id: "u".into(), reason: None }).unwrap();
    assert!(sent_to_node(&out).is_empty());
    assert!(!s.tasks[&"u".into()].wrap_up.close_cancelled);
}
#[test]
fn a_settled_task_without_a_node_is_done_at_once() {
    let mut s = fixture();
    present(&mut s, "final", text());
    exec(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Gone, agent_id: Some("a".into()) }).unwrap();
    assert_eq!(s.tasks[&"t".into()].agent_id, None);
    let out = exec(&mut s, user(), Command::AcceptDelivery { presentation_id: "final".into(), targets: text() }).unwrap();
    assert!(sent_to_node(&out).is_empty());
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done);
}
#[test]
fn complete_task_leaves_a_task_with_a_node_closing() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    exec(&mut s, user(), Command::AcceptDelivery { presentation_id: "d".into(), targets: pr_targets() }).unwrap();
    merge_observed(&mut s);
    let _ = exec(&mut s, Actor::System, Command::CompleteTask { task_id: "t".into(), presentation_id: "d".into() });
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Closing);
    end_node(&mut s, "t");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done);
}
#[test]
fn reopening_a_task_whose_node_was_closed_leaves_it_without_a_node() {
    let mut s = fixture();
    accept_text(&mut s);
    end_node(&mut s, "t");
    exec(&mut s, user(), Command::ReopenTask { task_id: "t".into() }).unwrap();
    let t = &s.tasks[&"t".into()];
    assert!(!t.state.terminal());
    assert!(t.agent_id.is_none());
    assert!(t.wrap_up.is_default());
}
/// 15 October: t-fastconn-5-remove-mailbox was cancelled, its node closed, and it was reopened.
/// It was left in progress with no node, which could never be assigned ("Task already has a
/// node"). Reopened without a node, it is not started, and the next assignment takes it.
#[test]
fn a_task_reopened_after_its_node_closed_is_not_started_and_can_be_assigned() {
    let mut s = fixture();
    exec(&mut s, agent(), Command::StartTask { task_id: "t".into() }).unwrap();
    exec(&mut s, orchestrator(), Command::CancelTask { task_id: "t".into(), reason: None }).unwrap();
    exec(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: Some("a".into()) }).unwrap();
    exec(&mut s, orchestrator(), Command::ReopenTask { task_id: "t".into() }).unwrap();
    let t = &s.tasks[&"t".into()];
    assert_eq!((t.state, t.started, t.agent_id.clone()), (TaskState::NotStarted, false, None));
    exec(&mut s, Actor::System, Command::RegisterAgent { agent_id: "b".into(), name: "b".into(), at: 0 }).unwrap();
    exec(&mut s, Actor::System, Command::AssignTask { task_id: "t".into(), agent_id: "b".into(), model: None }).unwrap();
    assert_eq!(s.tasks[&"t".into()].agent_id, Some("b".into()));
}
/// Cancelled, with its node's session already closed but its end not yet recorded: the task is
/// still cancelling, so it cannot be reopened until Alondra records that end; then it has no node
/// and waits for a node.
#[test]
fn a_task_whose_node_session_closed_is_reopened_only_once_the_node_end_is_recorded() {
    let mut s = fixture();
    exec(&mut s, agent(), Command::StartTask { task_id: "t".into() }).unwrap();
    exec(&mut s, orchestrator(), Command::CancelTask { task_id: "t".into(), reason: None }).unwrap();
    exec(&mut s, Actor::System, Command::MoveNode { agent_id: "a".into(), event: NodeEvent::SessionClosed}).unwrap();
    reject_unchanged(&mut s, orchestrator(), Command::ReopenTask { task_id: "t".into() }, "task_not_active");
    exec(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Gone, agent_id: Some("a".into()) }).unwrap();
    exec(&mut s, orchestrator(), Command::ReopenTask { task_id: "t".into() }).unwrap();
    let t = &s.tasks[&"t".into()];
    assert_eq!((t.state, t.started, t.agent_id.clone()), (TaskState::NotStarted, false, None));
}
/// The user kept the node open when Alondra came to close it: reopened, the task waits for a new
/// node like one whose node closed.
#[test]
fn a_task_reopened_with_its_node_kept_by_the_user_waits_for_a_new_node() {
    let mut s = fixture();
    exec(&mut s, agent(), Command::StartTask { task_id: "t".into() }).unwrap();
    exec(&mut s, orchestrator(), Command::CancelTask { task_id: "t".into(), reason: None }).unwrap();
    exec(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::KeptByUser, agent_id: Some("a".into()) }).unwrap();
    exec(&mut s, orchestrator(), Command::ReopenTask { task_id: "t".into() }).unwrap();
    let t = &s.tasks[&"t".into()];
    assert_eq!((t.state, t.started, t.agent_id.clone()), (TaskState::NotStarted, false, None));
}
#[test]
fn the_orchestrator_cannot_give_a_node_a_second_task() {
    let mut s = fixture();
    accept_text(&mut s);
    end_node(&mut s, "t");
    second_task(&mut s, "u", None);
    reject_unchanged(&mut s, orchestrator(), Command::AssignTask { task_id: "u".into(), agent_id: "a".into(), model: None }, "agent_used");
    reject_unchanged(&mut s, orchestrator(), Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "v".into(), request_id: "r".into(), title: "Third".into(),
        agent_id: Some("a".into()), review_prs: false, dependencies: BTreeSet::new(), stack: None,
        launch: Some(crate::LaunchPlan::new("node", "/tmp")), }, "agent_used");
}
#[test]
fn the_user_may_still_assign_a_node_whose_task_ended() {
    let mut s = fixture();
    accept_text(&mut s);
    end_node(&mut s, "t");
    second_task(&mut s, "u", None);
    exec(&mut s, user(), Command::AssignTask { task_id: "u".into(), agent_id: "a".into(), model: None }).unwrap();
    assert_eq!(s.tasks[&"u".into()].agent_id, Some("a".into()));
}
#[test]
fn alondra_assigns_a_node_only_to_an_unstarted_task_without_one() {
    let mut s = fixture();
    register_b(&mut s);
    second_task(&mut s, "u", None);
    exec(&mut s, Actor::System, Command::AssignTask { task_id: "u".into(), agent_id: "b".into(), model: None }).unwrap();
    assert_eq!(s.tasks[&"u".into()].agent_id, Some("b".into()));
    reject_unchanged(&mut s, Actor::System, Command::AssignTask { task_id: "u".into(), agent_id: "b".into(), model: None }, "conflict");
    reject_unchanged(&mut s, Actor::System, Command::AssignTask { task_id: "t".into(), agent_id: "b".into(), model: None }, "conflict");
}
#[test]
fn a_task_from_before_wrap_ups_decodes_with_none() {
    let mut s = fixture();
    accept_text(&mut s);
    let mut json = serde_json::to_value(&s.tasks[&"t".into()]).unwrap();
    json.as_object_mut().unwrap().remove("wrap_up");
    let task: Task = serde_json::from_value(json).unwrap();
    assert!(task.wrap_up.is_default());
}

#[test]
fn a_task_waiting_on_another_starts_in_the_step_that_finishes_it() {
    let mut s = fixture();
    second_task(&mut s, "u", None);
    exec(&mut s, user(), Command::SetDependencies { task_id: "u".into(), dependencies: ["t".into()].into(), stack: None, reason: None }).unwrap();
    assert_eq!(s.tasks[&"u".into()].state, TaskState::WaitingDependency);
    accept_text(&mut s);
    end_node(&mut s, "t");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done);
    assert_eq!(s.tasks[&"u".into()].state, TaskState::NotStarted, "no later command is needed to release it");
}

#[test]
fn recording_the_end_of_a_node_the_task_no_longer_has_changes_nothing() {
    let mut s = fixture();
    register_b(&mut s);
    accept_text(&mut s);
    exec(&mut s, user(), Command::SubmitFeedback { merge_failure: None, attachments: vec![], presentation_id: "final".into(),
        targets: text(), body: "One more thing".into(), instruction: Instruction::Changes }).unwrap();
    exec(&mut s, orchestrator(), Command::AssignTask { task_id: "t".into(), agent_id: "b".into(), model: None }).unwrap();
    reject_unchanged(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: Some("a".into()) }, "conflict");
    assert_eq!(s.tasks[&"t".into()].agent_id, Some("b".into()), "the new node was not unassigned");
}

// spec: delivered-prs/stacked-delivery/stacked-task-card-at-once
#[test]
fn a_delivery_stacked_on_an_open_pr_is_a_card_and_a_push_at_once_and_never_a_second_push() {
    let mut s = fixture();
    register(&mut s);
    register_b(&mut s);
    present(&mut s, "d", pr_targets());
    let stack = StackDependency { upstream_task: "t".into(), presentation_id: "d".into(), pr_id: "pr".into(), head: "head1".into() };
    exec(&mut s, orchestrator(), Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: "down".into(), request_id: "r".into(), title: "Downstream".into(), agent_id: Some("b".into()),
        review_prs: true, dependencies: BTreeSet::new(), stack: Some(stack),
        launch: Some(crate::LaunchPlan::new("node", "/tmp")),
    }).unwrap();
    exec(&mut s, agent(), Command::PublishStackReadiness {
        task_id: "t".into(), presentation_id: "d".into(), pr_id: "pr".into(), head: "head1".into(), ready: true,
    }).unwrap();
    exec(&mut s, agent_b(), Command::StartTask { task_id: "down".into() }).unwrap();
    exec(&mut s, agent_b(), Command::RegisterPr {
        task_id: "down".into(), pr_id: "pr-down".into(), host: "github.com".into(), repository: "owner/repo".into(),
        number: 2, head: "head-down".into(), base: "upstream-branch".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
    }).unwrap();
    let delivered = exec(&mut s, agent_b(), Command::PresentResult {
        checklist: Vec::new(),
        attachments: vec![], task_id: "down".into(), interaction_id: "d-down".into(), body: "Downstream ready".into(),
        targets: vec![DeliveryTarget::PullRequest { pr_id: "pr-down".into(), head: "head-down".into() }],
        is_final: true, nothing_to_review: false, card: crate::CardSpec::delivery("Review the result", &[], true),
    }).unwrap();
    let notified = |outcome: &CommandOutcome| outcome.effects.iter().filter(|e| matches!(e, DomainEffect::NotifyUser { interaction_id, .. } if interaction_id.0 == "d-down")).count();
    assert_eq!(notified(&delivered), 1, "one push when it is delivered, though the PR below is open");
    assert!(matches!(s.attention(&s.tasks[&"down".into()]), Attention::Act(card) if card.interaction.0 == "d-down"));
    assert!(waiting(&s, "d-down"));
    assert!(s.item(&s.interactions[&"d-down".into()]).blocked_by.is_empty(), "nothing holds it back: it waits in line only once accepted");
    let observe = || Command::ObservePrState {
        pr_id: "pr".into(), head: "head1".into(), base: "main".into(), state: PrState::Merged, merged_head: Some("head1".into()),
    };
    let merged = exec(&mut s, Actor::System, observe()).unwrap();
    assert_eq!(notified(&merged), 0, "no push when the PR below merges: its card was already there");
    assert!(waiting(&s, "d-down"));
    let again = exec(&mut s, Actor::System, observe()).unwrap();
    assert_eq!(notified(&again), 0, "and never a second time");
}

#[test]
fn pr_observations_on_a_pending_delivery_never_notify_again() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    let observed = exec(&mut s, Actor::System, Command::ObservePrState {
        pr_id: "pr".into(), head: "head1".into(), base: "main".into(), state: PrState::Open, merged_head: None,
    }).unwrap();
    assert!(!observed.effects.iter().any(|e| matches!(e, DomainEffect::NotifyUser { .. })), "the card already went out when it was delivered");
    assert!(waiting(&s, "d"));
}
/// A question the node asks without blocking, the way BlurCamera's keywords task asked whether to
/// cover card numbers that fail Luhn.
fn ask_aside(s: &mut DomainState, id: &str) -> CommandOutcome {
    exec(s, agent(), Command::AskQuestion {
        attachments: vec![], interaction_id: id.into(), scope: Scope::Task { task_id: "t".into() },
        recipient: Recipient::User, body: "Cover card numbers that fail Luhn too?".into(), blocking: false,
        options: vec![QuestionOption { id: "keep".into(), label: "Keep it".into(), description: None },
            QuestionOption { id: "cover".into(), label: "Cover them".into(), description: None }],
        card: crate::CardSpec::derived(crate::CardKind::Decide, "Decide whether to cover invalid card numbers"),
    }).unwrap()
}
fn answer_aside(s: &mut DomainState, id: &str) {
    exec(s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: id.into(),
        option_id: "keep".into(), inputs: BTreeMap::new() }).unwrap();
}
fn pending(s: &DomainState, id: &str) -> bool {
    inbox_items(&s).iter().any(|item| item.id == format!("interaction:{id}") && item.pending)
}
#[test]
fn a_final_delivery_is_refused_while_a_question_of_its_task_waits() {
    let mut s = fixture();
    register(&mut s);
    ask_aside(&mut s, "q");
    let before = s.clone();
    let refused = exec(&mut s, agent(), Command::PresentResult {
        checklist: Vec::new(),
        attachments: vec![], task_id: "t".into(), interaction_id: "d".into(), body: "Result ready".into(),
        targets: pr_targets(), is_final: true, nothing_to_review: false, card: crate::CardSpec::delivery("Review the result", &[], true),
    }).unwrap_err();
    assert_eq!(refused.code, "unanswered_questions");
    assert!(refused.message.contains("You have unanswered questions (“Decide whether to cover invalid card numbers”)"), "{}", refused.message);
    assert_eq!(s, before);
    answer_aside(&mut s, "q");
    present(&mut s, "d", pr_targets());
    assert!(pending(&s, "d"), "once answered, the delivery reaches the user");
}
/// 9 Oct: PR #845's node pushed after its final delivery and kept working; the user got its card
/// with no way to accept it, only a note that the PR had commits the result did not include.
#[test]
fn a_push_after_the_final_delivery_withdraws_it_until_the_node_presents_the_new_head() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    assert!(pending(&s, "d"));
    let pushed = exec(&mut s, Actor::System, Command::ObservePrState { pr_id: "pr".into(), head: "head2".into(),
        base: "main".into(), state: PrState::Open, merged_head: None }).unwrap();
    let t = &s.tasks[&"t".into()];
    assert_eq!((t.state, t.final_presentation.as_ref()), (TaskState::Running, None), "the task is in progress again");
    assert!(s.interactions[&"d".into()].withdrawn);
    assert!(!pending(&s, "d"), "no card the user cannot accept");
    assert_eq!(sent_to_node(&pushed), vec![delivery_withdrawn_behind_pr(1)], "the node hears why");
    let merge = |presentation: &str, head: &str| Command::AuthorizeMerge { authorization_id: format!("auth-{presentation}").into(),
        presentation_id: presentation.into(), pr_id: "pr".into(), expected_head: head.into(), method: MergeMethod::Squash, despite_pending_message: false };
    let before = s.clone();
    assert!(exec(&mut s, user(), merge("d", "head1")).is_err(), "the withdrawn delivery cannot be merged");
    assert_eq!(s, before);
    present(&mut s, "d2", vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: "head2".into() }]);
    assert!(pending(&s, "d2"), "presenting the new head brings the card back");
    exec(&mut s, user(), merge("d2", "head2")).unwrap();
}
/// A node sent back for conflicts or changes already knows its delivery is stale: the push that
/// moves the PR's head retires the delivery and tells it nothing more, or it presents twice.
#[test]
fn a_push_after_conflicts_were_handed_back_withdraws_the_delivery_without_a_second_notice() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    hand_back(&mut s, Actor::System, Instruction::Conflicts).unwrap();
    let pushed = exec(&mut s, Actor::System, Command::ObservePrState { pr_id: "pr".into(), head: "head2".into(),
        base: "main".into(), state: PrState::Open, merged_head: None }).unwrap();
    assert_eq!(s.tasks[&"t".into()].final_presentation, None, "the stale delivery is retired");
    assert!(s.interactions[&"d".into()].withdrawn);
    assert_eq!(sent_to_node(&pushed), Vec::<String>::new(), "the node was already told to fix it");
}
#[test]
fn observing_the_head_a_delivery_presented_keeps_it() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    let out = exec(&mut s, Actor::System, Command::ObservePrState { pr_id: "pr".into(), head: "head1".into(),
        base: "main".into(), state: PrState::Open, merged_head: None }).unwrap();
    assert!(pending(&s, "d") && sent_to_node(&out).is_empty());
    assert_eq!(s.tasks[&"t".into()].state, TaskState::ForYourReview);
}
/// Revisions 1522-1570: BlurCamera's keywords task asked a question after its final delivery, the
/// PR was merged and the task closed, and the question left the inbox unanswered.
#[test]
fn a_question_asked_after_the_final_delivery_withdraws_it_until_the_node_delivers_again() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    assert!(pending(&s, "d"));
    let asked = ask_aside(&mut s, "q");
    let t = &s.tasks[&"t".into()];
    assert_eq!((t.state, t.final_presentation.as_ref()), (TaskState::Running, None), "the task is in progress again");
    assert!(s.interactions[&"d".into()].withdrawn);
    assert!(!pending(&s, "d") && pending(&s, "q"), "the PR card leaves the queue; the question stays");
    assert!(sent_to_node(&asked).contains(&delivery_withdrawn_for_questions()), "the node hears why");
    let merge = |presentation: &str| Command::AuthorizeMerge { authorization_id: "auth".into(), presentation_id: presentation.into(),
        pr_id: "pr".into(), expected_head: "head1".into(), method: MergeMethod::Squash, despite_pending_message: false };
    s.seed_mergeable_for(&merge("d"));
    let before = s.clone();
    assert!(exec(&mut s, user(), merge("d")).is_err(), "the withdrawn delivery cannot be merged");
    assert_eq!(s, before);
    answer_aside(&mut s, "q");
    present(&mut s, "d2", pr_targets());
    assert!(pending(&s, "d2"), "delivering again brings the PR card back");
    exec(&mut s, user(), merge("d2")).unwrap();
    merge_observed(&mut s);
    end_node(&mut s, "t");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done);
}
/// A PR merged on GitHub is not taken back: the task waits for the answer instead of closing.
#[test]
fn a_task_whose_pr_merged_does_not_close_while_a_question_asked_afterwards_waits() {
    let mut s = fixture();
    register(&mut s);
    present(&mut s, "d", pr_targets());
    merge_observed(&mut s);
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Closing);
    ask_aside(&mut s, "q");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::NeedsYou);
    assert!(!s.interactions[&"d".into()].withdrawn, "a merged delivery stays");
    assert!(pending(&s, "q"));
    answer_aside(&mut s, "q");
    end_node(&mut s, "t");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done);
}
#[test]
fn an_accepted_text_delivery_waits_for_a_question_asked_during_cleanup() {
    let mut s = fixture();
    accept_text(&mut s);
    ask_aside(&mut s, "q");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::NeedsYou);
    let ended = exec(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: None });
    assert!(ended.is_ok());
    assert_eq!(s.tasks[&"t".into()].state, TaskState::NeedsYou, "the task is not done while its question waits");
    assert!(pending(&s, "q"));
    answer_aside(&mut s, "q");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done);
}
fn hold_plan(s: &mut DomainState, id: &str) {
    exec(s, Actor::System, Command::HoldHook { interaction_id: id.into(), task_id: "t".into(), agent_id: "a".into(), hold: Hold::Plan,
        body: "# Tests without stray temp folders\n\n- [ ] Point TMPDIR at Bazel's".into(), options: Hold::Plan.options(),
        card: crate::CardSpec::derived(crate::CardKind::Review, "Tests without stray temp folders")
            .content(crate::ContentKind::Plan, "- [ ] Point TMPDIR at Bazel's") }).unwrap();
}
fn notices(s: &DomainState) -> Vec<&Interaction> {
    s.interactions.values().filter(|i| i.id.0.starts_with(ENDED_UNANSWERED_PREFIX)).collect()
}
/// Cancelling “Tests usan TEST_TMPDIR de Bazel” with its plan open told the user the task “ended
/// before you answered”: the user stopped that work, so its cards just leave.
#[test]
fn cancelling_a_task_with_its_plan_open_takes_its_cards_away_in_silence() {
    let mut s = fixture();
    hold_plan(&mut s, "plan");
    ask_aside(&mut s, "q");
    let cancelled = exec(&mut s, user(), Command::CancelTask { task_id: "t".into(), reason: None }).unwrap();
    assert!(s.interactions[&"plan".into()].withdrawn && s.interactions[&"q".into()].withdrawn);
    assert!(!pending(&s, "plan") && !pending(&s, "q"));
    assert!(notices(&s).is_empty(), "no notice about cards of a cancelled task");
    assert!(!cancelled.effects.iter().any(|e| matches!(e, DomainEffect::NotifyUser { interaction_id, .. }
        if interaction_id.0.starts_with(ENDED_UNANSWERED_PREFIX))));
}
/// The node of a cancelled task asked what to do because a hook kept it from committing its
/// half-done work: the question was withdrawn in silence and the node sat blocked, unseen. What a
/// node asks while it winds down stays with the user until Alondra has closed it.
#[test]
fn a_question_the_node_of_a_cancelled_task_asks_while_it_winds_down_reaches_the_user() {
    let mut s = fixture();
    ask_aside(&mut s, "before");
    exec(&mut s, user(), Command::CancelTask { task_id: "t".into(), reason: None }).unwrap();
    assert!(s.interactions[&"before".into()].withdrawn, "what it asked about the work the user stopped leaves");
    ask_aside(&mut s, "stuck");
    exec(&mut s, Actor::System, Command::ReviewWaits).unwrap();
    assert!(!s.interactions[&"stuck".into()].withdrawn);
    assert!(pending(&s, "stuck"), "the user sees what the node asks while it winds down");
    let item = inbox_items(&s).into_iter().find(|item| item.id == "interaction:stuck").unwrap();
    assert!(item.available_actions.iter().any(|action| action.kind == "answer_question" && action.enabled), "{:?}", item.available_actions);
    exec(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: "stuck".into(),
        option_id: "keep".into(), inputs: BTreeMap::new() }).unwrap();

    ask_aside(&mut s, "late");
    exec(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: Some("a".into()) }).unwrap();
    assert!(s.interactions[&"late".into()].withdrawn, "once the node is gone, nothing waits for the answer");
    assert!(!pending(&s, "late"));
}
/// A notice an older daemon left for a cancelled task leaves the inbox on the next change.
#[test]
fn a_notice_left_for_a_cancelled_task_is_taken_away() {
    let mut s = fixture();
    present(&mut s, "final", text());
    ask_aside(&mut s, "q");
    s.tasks.get_mut(&"t".into()).unwrap().final_presentation = Some("final".into());
    left_by_an_older_daemon(&mut s, "t", TaskState::Done);
    exec(&mut s, Actor::System, Command::ReviewWaits).unwrap();
    let notice = format!("{ENDED_UNANSWERED_PREFIX}q");
    assert!(pending(&s, &notice));
    s.tasks.get_mut(&"t".into()).unwrap().final_presentation = None;
    left_by_an_older_daemon(&mut s, "t", TaskState::Cancelled);
    exec(&mut s, Actor::System, Command::ReviewWaits).unwrap();
    assert!(!pending(&s, &notice));
}
/// A plan nobody approved for work that is already done changes nothing for the user.
#[test]
fn a_task_done_with_its_plan_open_says_nothing_about_the_plan() {
    let mut s = fixture();
    present(&mut s, "final", text());
    hold_plan(&mut s, "plan");
    s.tasks.get_mut(&"t".into()).unwrap().final_presentation = Some("final".into());
    left_by_an_older_daemon(&mut s, "t", TaskState::Done);
    exec(&mut s, Actor::System, Command::ReviewWaits).unwrap();
    assert!(s.interactions[&"plan".into()].withdrawn);
    assert!(notices(&s).is_empty());
}
/// The state an older daemon left: a done task with a question nobody answered.
#[test]
fn a_task_left_done_with_an_open_question_tells_the_user_once() {
    let mut s = fixture();
    present(&mut s, "final", text());
    ask_aside(&mut s, "q");
    s.tasks.get_mut(&"t".into()).unwrap().final_presentation = Some("final".into());
    left_by_an_older_daemon(&mut s, "t", TaskState::Done);
    exec(&mut s, Actor::System, Command::ReviewWaits).unwrap();
    let notice = format!("{ENDED_UNANSWERED_PREFIX}q");
    assert!(pending(&s, &notice) && !pending(&s, "q"));
    let card = &s.interactions[&InteractionId(notice.clone())].card;
    assert_eq!(card.effective_title(), "No longer waits for your answer: Decide whether to cover invalid card numbers");
    assert_eq!(card.why, "The work was finished before you answered");
    assert_eq!(card.content.as_ref().unwrap().body, "Cover card numbers that fail Luhn too?");
    let again = exec(&mut s, Actor::System, Command::ReviewWaits).unwrap();
    assert!(!again.effects.iter().any(|e| matches!(e, DomainEffect::NotifyUser { .. })));
    assert_eq!(s.interactions.keys().filter(|id| id.0.starts_with(ENDED_UNANSWERED_PREFIX)).count(), 1);
}
fn ask_orchestrator_aside(s: &mut DomainState, id: &str) {
    exec(s, agent(), Command::AskQuestion {
        attachments: vec![], interaction_id: id.into(), scope: Scope::Task { task_id: "t".into() },
        recipient: Recipient::Orchestrator, body: "Split the follow-up into two tasks?".into(), blocking: true,
        options: vec![QuestionOption { id: "split".into(), label: "Split it".into(), description: None },
            QuestionOption { id: "keep".into(), label: "Keep one task".into(), description: None }],
        card: crate::CardSpec::derived(crate::CardKind::Decide, "Decide whether to split the follow-up"),
    }).unwrap();
}
fn answer_to_orchestrator(s: &mut DomainState, id: &str) -> Result<CommandOutcome, DomainError> {
    exec(s, orchestrator(), Command::AnswerQuestion { attachments: vec![], interaction_id: id.into(),
        option_id: "keep".into(), inputs: BTreeMap::new() })
}
fn orchestrator_question_is_settled(s: &DomainState, id: &str) {
    let q = &s.interactions[&id.into()];
    assert!(q.withdrawn && !s.open(q), "{id} leaves with its task");
    assert!(!pending(s, id) && notices(s).is_empty(), "nothing waits on the user, and no notice is made for the orchestrator's question");
    assert!(s.open_cards(&agent(), Some(&"t".into())).iter().all(|card| card.id.0 != id), "{id} is not an open card of its author");
    assert!(matches!(&q.payload, InteractionPayload::Question { answer: None, options } if options.len() == 2), "the question and its options stay");
    assert_eq!(q.body, "Split the follow-up into two tasks?");
}
/// Four questions nodes had asked the orchestrator stayed open after their tasks ended: the sweep
/// only took away what waited on the user, so they kept showing as open and answering one failed
/// with task_not_active.
#[test]
fn a_task_that_ends_done_takes_a_question_to_the_orchestrator_with_it() {
    let mut s = fixture();
    accept_text(&mut s);
    ask_orchestrator_aside(&mut s, "orch");
    exec(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: None }).unwrap();
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done);
    orchestrator_question_is_settled(&s, "orch");
}
#[test]
fn a_cancelled_task_takes_a_question_to_the_orchestrator_once_its_node_is_gone() {
    let mut s = fixture();
    ask_orchestrator_aside(&mut s, "orch");
    exec(&mut s, user(), Command::CancelTask { task_id: "t".into(), reason: None }).unwrap();
    exec(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: Some("a".into()) }).unwrap();
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Cancelled);
    orchestrator_question_is_settled(&s, "orch");
}
/// The state an older daemon left, as the real database holds it: done and cancelled tasks with a
/// question to the orchestrator nobody answered. The next command takes them away.
#[test]
fn questions_to_the_orchestrator_left_on_ended_tasks_by_an_older_daemon_are_taken_away() {
    for ended in [TaskState::Done, TaskState::Cancelled] {
        let mut s = fixture();
        present(&mut s, "final", text());
        ask_orchestrator_aside(&mut s, "orch");
        s.tasks.get_mut(&"t".into()).unwrap().final_presentation = Some("final".into());
        left_by_an_older_daemon(&mut s, "t", ended);
        assert!(s.open(&s.interactions[&"orch".into()]), "{ended:?}: the old state has it open");
        exec(&mut s, Actor::System, Command::ReviewWaits).unwrap();
        orchestrator_question_is_settled(&s, "orch");
    }
}
/// Answering a question that left with its task says it was withdrawn, and changes nothing.
#[test]
fn answering_a_question_of_an_ended_task_says_it_was_withdrawn() {
    let mut s = fixture();
    accept_text(&mut s);
    ask_orchestrator_aside(&mut s, "orch");
    exec(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: None }).unwrap();
    let before = s.clone();
    let refused = answer_to_orchestrator(&mut s, "orch").unwrap_err();
    assert_eq!(refused.code, "withdrawn", "{refused:?}");
    assert_eq!(s, before);
}
/// What the user already answered stays answered when its task ends.
#[test]
fn a_question_answered_before_its_task_ended_keeps_its_answer() {
    let mut s = fixture();
    accept_text(&mut s);
    ask_orchestrator_aside(&mut s, "orch");
    answer_to_orchestrator(&mut s, "orch").unwrap();
    exec(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: None }).unwrap();
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done);
    let q = &s.interactions[&"orch".into()];
    assert!(!q.withdrawn && matches!(&q.payload, InteractionPayload::Question { answer: Some(a), .. } if a.option_id == "keep"));
}
/// PR #765: “Diseño: instalación guiada” depended on the snapshot fix only to wait before
/// committing; its PR was accepted and the merge was refused with dependency_not_done.
#[test]
fn a_dependency_holds_back_the_start_but_never_the_merge_of_an_accepted_pr() {
    let mut s = fixture();
    second_task(&mut s, "fix", None);
    exec(&mut s, orchestrator(), Command::SetDependencies {
        task_id: "t".into(), dependencies: BTreeSet::from(["fix".into()]), stack: None, reason: None}).unwrap();
    assert_eq!(s.tasks[&"t".into()].state, TaskState::WaitingDependency);
    register(&mut s);
    present(&mut s, "d", pr_targets());
    authorize(&mut s);
    exec(&mut s, Actor::System, Command::ClaimMergeAuthorization {
        authorization_id: "auth".into(), remote_head: "head1".into(), remote_base: "main".into(), base_verified: true }).unwrap();
    merged_by_someone_else(&mut s);
    end_node(&mut s, "t");
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Done);
    assert_ne!(s.tasks[&"fix".into()].state, TaskState::Done);
}
#[test]
fn a_dependency_still_holds_back_the_start() {
    let mut s = fixture();
    register_b(&mut s);
    second_task(&mut s, "fix", None);
    second_task(&mut s, "after", Some("b"));
    exec(&mut s, orchestrator(), Command::SetDependencies {
        task_id: "after".into(), dependencies: BTreeSet::from(["fix".into()]), stack: None, reason: None}).unwrap();
    reject_unchanged(&mut s, agent_b(), Command::StartTask { task_id: "after".into() }, "dependency_not_done");
}
fn finish_fix(s: &mut DomainState) {
    exec(s, agent_b(), Command::StartTask { task_id: "fix".into() }).unwrap();
    exec(s, agent_b(), Command::PresentResult { checklist: Vec::new(), attachments: vec![], task_id: "fix".into(),
        interaction_id: "fixed".into(), body: "Fixed".into(), targets: text(), is_final: true, nothing_to_review: false,
        card: crate::CardSpec::delivery("Review the fix", &[], true) }).unwrap();
    exec(s, user(), Command::AcceptDelivery { presentation_id: "fixed".into(), targets: text() }).unwrap();
    exec(s, Actor::System, Command::RecordNodeEnd { task_id: "fix".into(), end: NodeEnd::Closed, agent_id: None }).unwrap();
    assert_eq!(s.tasks[&"fix".into()].state, TaskState::Done);
}
/// t-revival-skip-waiting-nodes showed `running` with a dependency still at work because its
/// PR had been sent back with changes: the stop hook sent its node back to work.
#[test]
fn a_delivery_sent_back_waits_for_its_dependencies_and_goes_on_when_they_are_done() {
    let mut s = fixture();
    register_b(&mut s);
    second_task(&mut s, "fix", Some("b"));
    register(&mut s);
    present(&mut s, "d", pr_targets());
    hand_back(&mut s, user(), Instruction::Changes).unwrap();
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Running);
    exec(&mut s, orchestrator(), Command::SetDependencies {
        task_id: "t".into(), dependencies: BTreeSet::from(["fix".into()]), stack: None, reason: None}).unwrap();
    assert_eq!(s.tasks[&"t".into()].state, TaskState::WaitingDependency);
    assert_eq!(s.task_handed_back(&"t".into()), Some(Instruction::Changes));
    finish_fix(&mut s);
    assert_eq!(s.tasks[&"t".into()].state, TaskState::Running);
    assert_eq!(s.task_handed_back(&"t".into()), Some(Instruction::Changes), "the changes are still asked for");
}
#[test]
fn a_delivery_waiting_for_review_does_not_wait_for_a_dependency_set_after_it() {
    let mut s = fixture();
    register_b(&mut s);
    second_task(&mut s, "fix", Some("b"));
    register(&mut s);
    present(&mut s, "d", pr_targets());
    exec(&mut s, orchestrator(), Command::SetDependencies {
        task_id: "t".into(), dependencies: BTreeSet::from(["fix".into()]), stack: None, reason: None}).unwrap();
    assert_eq!(s.tasks[&"t".into()].state, TaskState::ForYourReview);
}
/// The node of “Permisos seguros” asked the user to tell it when main passed the snapshot tests:
/// waiting is a dependency the orchestrator sets, and Alondra resumes the node when it is done.
#[test]
fn a_node_waiting_on_a_task_is_resumed_once_when_that_task_is_done() {
    let mut s = fixture();
    register_b(&mut s);
    second_task(&mut s, "waits", Some("b"));
    exec(&mut s, agent_b(), Command::StartTask { task_id: "waits".into() }).unwrap();
    exec(&mut s, orchestrator(), Command::SetDependencies {
        task_id: "waits".into(), dependencies: BTreeSet::from(["t".into()]), stack: None, reason: None}).unwrap();
    assert_eq!(s.tasks[&"waits".into()].state, TaskState::WaitingDependency);
    let accepted = accept_text(&mut s);
    assert!(!accepted.effects.iter().any(|e| matches!(e, DomainEffect::NotifyAgent { agent_id, .. } if agent_id.0 == "b")));
    let done = exec(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: None }).unwrap();
    assert_eq!(s.tasks[&"waits".into()].state, TaskState::Running);
    let resumed: Vec<_> = done.effects.iter().filter_map(|e| match e {
        DomainEffect::NotifyAgent { agent_id, task_id, message, .. } if agent_id.0 == "b" => Some((task_id.clone(), message.clone())),
        _ => None,
    }).collect();
    let result = s.interactions[s.tasks[&"t".into()].final_presentation.as_ref().unwrap()].body.clone();
    let landed = Landed { title: "Result".into(), cancelled: false, result: Some(result_excerpt(&result).text), merged_pr: None, reason: None, told: false };
    assert_eq!(resumed, vec![(Some("waits".into()), dependencies_done_notice(&[landed], BranchUpdate::Rebase))]);
    let later = exec(&mut s, Actor::System, Command::ReviewWaits).unwrap();
    assert!(!later.effects.iter().any(|e| matches!(e, DomainEffect::NotifyAgent { .. })));
}
#[test]
fn only_the_system_binds_the_orchestrators_session_and_a_new_one_replaces_it() {
    let mut s = fixture();
    for actor in [user(), agent(), Actor::Orchestrator { generation: 0 }] {
        assert_eq!(exec(&mut s.clone(), actor, Command::BindOrchestratorSession { session_id: "s1".into() }).unwrap_err().code, "forbidden");
    }
    assert_eq!(exec(&mut s.clone(), Actor::System, Command::BindOrchestratorSession { session_id: " ".into() }).unwrap_err().code, "invalid_input");
    exec(&mut s, Actor::System, Command::BindOrchestratorSession { session_id: "s1".into() }).unwrap();
    exec(&mut s, Actor::System, Command::BindOrchestratorSession { session_id: "s2".into() }).unwrap();
    assert_eq!(s.orchestrator_session, Some("s2".into()));
}
#[test]
fn a_typed_name_resolves_to_the_orchestrators_current_session_a_node_or_nobody() {
    let mut s = fixture();
    let node = s.agents.keys().next().unwrap().clone();
    assert_eq!(s.resolve_target("orchestrator"), Target::Orchestrator(None));
    exec(&mut s, Actor::System, Command::BindOrchestratorSession { session_id: "6f1c2b9e-1111-4a2b-9c3d-0123456789ab".into() }).unwrap();
    let session = Target::Orchestrator(Some("6f1c2b9e-1111-4a2b-9c3d-0123456789ab".into()));
    for name in ["orchestrator", "6f1c2b9e-1111-4a2b-9c3d-0123456789ab", "0123456789ab"] {
        assert_eq!(s.resolve_target(name), session, "{name}");
    }
    assert_eq!(s.resolve_target(&node.0), Target::Agent(node));
    for name in ["orquestador", "Orquestador", "Orchestrator", " orchestrator", "orchestrador", "orq", "", "ghost", "view"] {
        assert_eq!(s.resolve_target(name), Target::Unknown, "{name}");
    }
}

#[test]
fn preview_matches_execution_without_changing_the_input() {
    let state = fixture();
    let commands = [Command::CancelTask { task_id: "t".into(), reason: None },
        Command::ReopenTask { task_id: "t".into() },
        Command::ArchiveTask { task_id: "t".into(), archived: true },
        Command::CancelTask { task_id: "missing".into(), reason: None }];
    for actor in [user(), agent(), Actor::System, Actor::Orchestrator { generation: 0 }] {
        for command in &commands {
            for (protocol, epoch, revision) in [(PROTOCOL_VERSION, state.data_epoch.clone(), state.revision),
                (0, state.data_epoch.clone(), state.revision),
                (PROTOCOL_VERSION, "other-epoch".into(), state.revision),
                (PROTOCOL_VERSION, state.data_epoch.clone(), state.revision + 1)] {
                let envelope = CommandEnvelope { protocol_version: protocol, data_epoch: epoch,
                    command_id: "preview-check".into(), expected_revision: revision, command: command.clone() };
                let untouched = state.clone();
                let mut applied = state.clone();
                assert_eq!(state.preview(&actor, &envelope), applied.execute(&actor, &envelope));
                assert_eq!(state, untouched);
            }
        }
    }
}

/// A button's guard refuses exactly what running its command refuses, with the same reason, for
/// every actor and envelope, in each state a PR delivery goes through.
#[test]
fn guards_refuse_what_the_commands_refuse() {
    let mut presented = fixture();
    register(&mut presented);
    present(&mut presented, "d", pr_targets());
    let mut authorized = presented.clone();
    authorize(&mut authorized);
    let mut merged = presented.clone();
    merged_by_someone_else(&mut merged);
    let mut cancelled = presented.clone();
    exec(&mut cancelled, user(), Command::CancelTask { task_id: "t".into(), reason: None }).unwrap();
    let feedback = |body: &str, instruction| Command::SubmitFeedback { merge_failure: None,
        attachments: vec![], presentation_id: "d".into(), targets: pr_targets(), body: body.into(), instruction,
    };
    let merge = |authorization: &str, head: &str, method| Command::AuthorizeMerge {
        authorization_id: authorization.into(), presentation_id: "d".into(), pr_id: "pr".into(),
        expected_head: head.into(), method, despite_pending_message: false,
    };
    let mut commands = vec![
        Command::SnoozeCard { interaction_id: "d".into(), until: 200, now: 100 },
        Command::SnoozeCard { interaction_id: "d".into(), until: 100, now: 100 },
        Command::SnoozeCard { interaction_id: "missing".into(), until: 200, now: 100 },
        Command::UnsnoozeCard { interaction_id: "d".into() },
        Command::UnsnoozeCard { interaction_id: "missing".into() },
        Command::ResurfaceDueCards { now: 200 },
        Command::AcceptDelivery { presentation_id: "d".into(), targets: pr_targets() },
        Command::AcceptDelivery { presentation_id: "d".into(), targets: text() },
        Command::AcceptDelivery { presentation_id: "missing".into(), targets: pr_targets() },
        Command::DecideProposedPlan { presentation_id: "d".into(), targets: pr_targets(), choice: PlanChoice::Implement },
        Command::DecideProposedPlan { presentation_id: "d".into(), targets: pr_targets(), choice: PlanChoice::Archive },
        feedback("Fix the parser", Instruction::Changes),
        feedback("", Instruction::Changes),
        feedback("Conflicts with main", Instruction::Conflicts),
        merge("auth-2", "head1", MergeMethod::Squash),
        merge("auth-2", "head1", MergeMethod::Merge),
        merge("auth-2", "other", MergeMethod::Squash),
        merge("auth", "head1", MergeMethod::Squash),
        Command::CancelTask { task_id: "t".into(), reason: None },
        Command::CancelTask { task_id: "missing".into(), reason: None },
        Command::ReopenTask { task_id: "t".into() },
        Command::ArchiveTask { task_id: "t".into(), archived: true },
        Command::ArchiveTask { task_id: "t".into(), archived: false },
        Command::ClearCompleted { seen: 0 },
        Command::ClearCompleted { seen: cancelled.revision },
        Command::ClearCompleted { seen: MAX_REVISION },
        Command::SetMergeMethod { method: MergeMethod::Merge },
        Command::SetMergeMethod { method: MergeMethod::Squash },
        Command::SetBranchUpdate { update: BranchUpdate::Merge },
        Command::SetBranchUpdate { update: BranchUpdate::Rebase },
        Command::InterruptTurn { agent_id: "a".into() },
        Command::InterruptTurn { agent_id: "s".into() },
        Command::InterruptTurn { agent_id: "missing".into() },
        Command::ForceStopTurn { agent_id: "a".into() },
        Command::ForceStopTurn { agent_id: "s".into() },
        Command::ForceStopTurn { agent_id: "missing".into() },
        Command::SetModel { task_id: "sdk".into(), model: "claude-opus".into() },
        Command::SetModel { task_id: "sdk".into(), model: " ".into() },
        Command::SetModel { task_id: "t".into(), model: "claude-opus".into() },
        Command::SetPermissionMode { task_id: "sdk".into(), mode: PermissionModeRecord::DontAsk },
        Command::ReadMcpStatus { task_id: "sdk".into() },
        Command::RecordDecisionSettled { task_id: "sdk".into(), generation: 1, epoch: 1 },
        Command::RecordDecisionSettled { task_id: "sdk".into(), generation: 2, epoch: 1 },
        Command::RecordDecisionSettled { task_id: "t".into(), generation: 1, epoch: 1 },
        Command::RecordDecisionAborted { task_id: "sdk".into(), generation: 1, epoch: 1 },
        Command::RecordDecisionAborted { task_id: "sdk".into(), generation: 1, epoch: 9 },
        Command::RecordDecisionAborted { task_id: "missing".into(), generation: 1, epoch: 1 },
        Command::AnnounceRequestTasks,
        Command::AcknowledgeRequestTasks,
    ];
    let mut sdk = presented.clone();
    exec(&mut sdk, Actor::System, Command::RegisterAgent { agent_id: "s".into(), name: "SDK".into(), at: 0 }).unwrap();
    exec(&mut sdk, orchestrator(), Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "sdk".into(), request_id: "r".into(),
        title: "SDK".into(), agent_id: None, review_prs: false, dependencies: BTreeSet::new(), stack: None,
        launch: Some(crate::LaunchPlan::new("node", "/tmp")) }).unwrap();
    exec(&mut sdk, Actor::System, Command::AdmitExecution { provider: Default::default(), task_id: "sdk".into(), agent_id: "s".into(),
        conversation: "conversation".into(), instance: "instance".into(), host: "sdk-host".into(), model: None, account: None, leaves_limit: None }).unwrap();
    let LifecycleRecord::Planned { input } = sdk.lifecycle_journal[&TaskId::from("sdk")][0].clone() else { panic!("planned first") };
    exec(&mut sdk, Actor::System, Command::RecordRuntimeFacts { task_id: "sdk".into(), generation: 1, facts: vec![
        RuntimeObservation::ResourceAvailable, RuntimeObservation::TurnStarted { turn: "turn".into(), input: input.clone() },
    ] }).unwrap();
    let mut ended = sdk.clone();
    exec(&mut ended, Actor::System, Command::RecordHostEnded { task_id: "sdk".into(), generation: 1, resumes: false, ended_work: vec![], by_alondra: false, end: None }).unwrap();
    let mut lost = sdk.clone();
    exec(&mut lost, Actor::System, Command::RecordHostLost { task_id: "sdk".into(), reason: "the host did not answer".into(), quiet: false, signed_out: true, node: None, cause: None, release: String::new() }).unwrap();
    let mut resting = sdk.clone();
    exec(&mut resting, Actor::System, Command::RecordTurnBoundary { task_id: "sdk".into(), generation: 1, turn: "turn".into(), failure: None, failed: None }).unwrap();
    let mut accepted = sdk.clone();
    exec(&mut accepted, user(), Command::InterruptTurn { agent_id: "s".into() }).unwrap();
    exec(&mut accepted, Actor::System, Command::RecordInterruptAccepted { task_id: "sdk".into(), generation: 1, turn: "turn".into() }).unwrap();
    let mut forcing = accepted.clone();
    exec(&mut forcing, user(), Command::ForceStopTurn { agent_id: "s".into() }).unwrap();
    let mut asking = sdk.clone();
    exec(&mut asking, Actor::System, Command::RecordDecisionRequest { task_id: "sdk".into(), generation: 1, epoch: 1, hold: Hold::Permission,
        tool: Some("Bash".into()), input: serde_json::json!({"command": "make"}), mcp_server: None,
        prompt: DecisionPrompt::Card { body: "Run make".into(), options: Hold::Permission.options(), card: CardSpec::new(CardKind::Authorize, "Run make") } }).unwrap();
    let mut asked_resting = asking.clone();
    exec(&mut asked_resting, Actor::System, Command::RecordTurnBoundary { task_id: "sdk".into(), generation: 1, turn: "turn".into(), failure: None, failed: None }).unwrap();
    let mut decided = asking.clone();
    exec(&mut decided, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: decision_card_id(&"sdk".into(), 1, 1),
        option_id: Hold::ALLOW.into(), inputs: BTreeMap::new() }).unwrap();
    let mut granted = sdk.clone();
    let mut offering = CardSpec::new(CardKind::Authorize, "Run make");
    offering.allow_for_task = Some(alondra_core::allow_for_task::AllowForTask::Exact { command: "make".into(), cwd: "/tmp".into() });
    exec(&mut granted, Actor::System, Command::RecordDecisionRequest { task_id: "sdk".into(), generation: 1, epoch: 1, hold: Hold::Permission,
        tool: Some("Bash".into()), input: serde_json::json!({"command": "make"}), mcp_server: None,
        prompt: DecisionPrompt::Card { body: "Run make".into(), options: Hold::Permission.permission_offering(false, true), card: offering } }).unwrap();
    exec(&mut granted, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: decision_card_id(&"sdk".into(), 1, 1),
        option_id: Hold::FOR_TASK.into(), inputs: BTreeMap::new() }).unwrap();
    assert_eq!(granted.tasks[&TaskId::from("sdk")].allowed.len(), 1);
    let mut mcp = sdk.clone();
    exec(&mut mcp, Actor::System, Command::RecordMcpServers { task_id: "sdk".into(), generation: 1, servers: vec![
        McpServerState { name: "linear".into(), status: McpStatus::NeedsAuth, error: None, source: None, transport: None, url: None, traits: Default::default() },
        McpServerState { name: "files".into(), status: McpStatus::Connected, error: None, source: None, transport: None, url: None, traits: Default::default() },
    ] }).unwrap();
    let mut waiting_mcp = mcp.clone();
    exec(&mut waiting_mcp, Actor::Agent { agent_id: "s".into() }, Command::WaitForMcp { task_id: "sdk".into(), server: "linear".into() }).unwrap();
    commands.append(&mut vec![
        Command::BeginAccountLogin { account: alondra_core::accounts::AccountKey::native(Provider::Codex), attempt: "attempt".into(), started_at: 0 },
        Command::BeginAccountLogin { account: alondra_core::accounts::AccountKey::new(Provider::Codex, alondra_core::accounts::AccountId::parse("missing").unwrap()), attempt: "attempt".into(), started_at: 0 },
        Command::CancelAccountLogin { account: alondra_core::accounts::AccountKey::native(Provider::Codex), attempt: "stale".into() },
        Command::WaitForMcp { task_id: "sdk".into(), server: "linear".into() },
        Command::WaitForMcp { task_id: "sdk".into(), server: "files".into() },
        Command::WaitForMcp { task_id: "sdk".into(), server: "missing".into() },
        Command::WaitForMcp { task_id: "t".into(), server: "linear".into() },
        Command::RevokeTaskGrant { task_id: "sdk".into(), card: decision_card_id(&"sdk".into(), 1, 1) },
        Command::RevokeTaskGrant { task_id: "sdk".into(), card: "missing".into() },
        Command::RevokeTaskGrant { task_id: "missing".into(), card: decision_card_id(&"sdk".into(), 1, 1) },
        Command::ReportFailure { task_id: "sdk".into() },
        Command::ReportFailure { task_id: "t".into() },
        Command::ReportFailure { task_id: "missing".into() },
    ]);
    use alondra_core::accounts::{AccountBilling, AccountChange, AccountId, AccountState, AccountStatus, Policy, Provider};
    let account = |id: &str, state| AccountStatus { antigravity: None,
        provider: Provider::Claude, id: AccountId::parse(id).unwrap(), name: id.into(), state, native_identity: None, email: None, plan: Some("max".into()),
        billing: if id == "api" { AccountBilling::PayPerUse } else { AccountBilling::default() }, sign_ins: 0, profile: None,
    };
    let mut accounts = sdk.clone();
    exec(&mut accounts, Actor::System, Command::RecordAccounts { accounts: vec![
        account("default", AccountState::SignedIn), account("work", AccountState::SignedIn), account("api", AccountState::SignedIn),
        account("old", AccountState::Disabled),
    ], reserve: alondra_core::usage::default_reserve() }).unwrap();
    let mut work_busy = accounts.clone();
    work_busy.tasks.get_mut(&TaskId::from("sdk")).unwrap().account = Some(AccountId::parse("work").unwrap());
    let mut alone = sdk.clone();
    exec(&mut alone, Actor::System, Command::RecordAccounts { accounts: vec![
        account("default", AccountState::Disabled), account("work", AccountState::SignedIn),
    ], reserve: alondra_core::usage::default_reserve() }).unwrap();
    let id = |text: &str| AccountId::parse(text).unwrap();
    let change = |change| Command::ChangeAccounts { provider: Provider::Claude, change };
    commands.append(&mut vec![
        change(AccountChange::Disable { account: id("default") }),
        change(AccountChange::Disable { account: id("work") }),
        change(AccountChange::Disable { account: id("old") }),
        change(AccountChange::Enable { account: id("old") }),
        change(AccountChange::Enable { account: id("work") }),
        change(AccountChange::Remove { account: id("work") }),
        change(AccountChange::Remove { account: id("default") }),
        change(AccountChange::Remove { account: id("missing") }),
        change(AccountChange::MoveUp { account: id("default") }),
        change(AccountChange::MoveUp { account: id("work") }),
        change(AccountChange::MoveDown { account: id("old") }),
        change(AccountChange::MoveDown { account: id("work") }),
        change(AccountChange::SetWeight { account: id("work"), weight: Some(3) }),
        change(AccountChange::SetWeight { account: id("work"), weight: Some(0) }),
        change(AccountChange::SetWeight { account: id("work"), weight: None }),
        change(AccountChange::SetWeight { account: id("api"), weight: Some(3) }),
        change(AccountChange::SetPolicy { policy: Policy::Chain }),
        change(AccountChange::SetPolicy { policy: Policy::Margin }),
        change(AccountChange::SetMoveWhenExhausted { on: true }),
        change(AccountChange::SetMoveWhenExhausted { on: false }),
        change(AccountChange::Connect),
        Command::ChangeAccounts { provider: Provider::Codex, change: AccountChange::Connect },
        change(AccountChange::Add { antigravity: None, name: "Side".into() }),
        change(AccountChange::Add { antigravity: None, name: "WORK".into() }),
        change(AccountChange::Add { antigravity: None, name: " ".into() }),
        Command::ChangeAccounts { provider: Provider::Codex, change: AccountChange::Add { antigravity: None, name: "Side".into() } },
    ]);
    let mut proposing = fixture();
    let mut proposal = crate::CardSpec::delivery("Approve the plan", &text(), true);
    proposal.plan = Some("- [ ] Build it\n".into());
    exec(&mut proposing, agent(), Command::PresentResult { checklist: Vec::new(), attachments: vec![], task_id: "t".into(),
        interaction_id: "p".into(), body: "Report".into(), targets: text(), is_final: true, nothing_to_review: false, card: proposal }).unwrap();
    commands.append(&mut vec![
        Command::AcceptDelivery { presentation_id: "p".into(), targets: text() },
        Command::DecideProposedPlan { presentation_id: "p".into(), targets: text(), choice: PlanChoice::Implement },
        Command::DecideProposedPlan { presentation_id: "p".into(), targets: text(), choice: PlanChoice::Archive },
    ]);
    let mut snoozed = presented.clone();
    exec(&mut snoozed, user(), Command::SnoozeCard { interaction_id: "d".into(), until: 200, now: 100 }).unwrap();
    let (mut allowed, mut refusals) = (0, BTreeSet::new());
    for state in [&snoozed, &proposing, &presented, &authorized, &merged, &cancelled, &sdk, &ended, &lost, &resting, &accepted, &forcing, &asking, &asked_resting, &decided, &granted, &mcp, &waiting_mcp,
        &accounts, &work_busy, &alone] {
        for actor in [user(), agent(), Actor::Agent { agent_id: "s".into() }, Actor::System, Actor::Orchestrator { generation: 0 }, Actor::Orchestrator { generation: 9 }] {
            for command in &commands {
                for (protocol, epoch, revision) in [(PROTOCOL_VERSION, state.data_epoch.clone(), state.revision),
                    (0, state.data_epoch.clone(), state.revision),
                    (PROTOCOL_VERSION, "other-epoch".into(), state.revision),
                    (PROTOCOL_VERSION, state.data_epoch.clone(), 0),
                    (PROTOCOL_VERSION, state.data_epoch.clone(), state.revision + 1)] {
                    let envelope = CommandEnvelope { protocol_version: protocol, data_epoch: epoch,
                        command_id: "guard-check".into(), expected_revision: revision, command: command.clone() };
                    let guarded = state.guard(&actor, &envelope);
                    assert_eq!(guarded, state.preview(&actor, &envelope).map(drop), "{command:?} by {actor:?}");
                    match guarded {
                        Ok(()) => allowed += 1,
                        Err(error) => { refusals.insert(error.code); }
                    }
                }
            }
        }
    }
    assert!(allowed > 0, "some buttons are allowed");
    for code in ["incompatible_protocol", "stale_epoch", "stale_revision", "stale_generation", "forbidden", "not_found",
        "invalid_input", "invalid_action_for_kind", "acceptance_stale", "stale_head", "task_not_active", "plan_choice_required", "plan_approve_or_change"] {
        assert!(refusals.contains(code), "no button was refused with {code}: {refusals:?}");
    }
}

/// Connecting a provider and adding an account only change the settings: the buttons offer each
/// one exactly when its rule allows it, and nothing in them signs in.
#[test]
fn connecting_a_provider_and_adding_an_account_follow_their_rules() {
    use alondra_core::accounts::{AccountBilling, AccountChange, AccountId, AccountState, AccountStatus, Provider};
    let mut state = fixture();
    let claude = AccountStatus { antigravity: None, provider: Provider::Claude, id: AccountId::default_account(), name: "Default".into(), state: AccountState::SignedOut,
        native_identity: None, email: None, plan: None, billing: AccountBilling::default(), sign_ins: 0, profile: None };
    exec(&mut state, Actor::System, Command::RecordAccounts { accounts: vec![claude], reserve: alondra_core::usage::default_reserve() }).unwrap();
    assert!(state.account_action(Provider::Codex, AccountChange::Connect).enabled, "a provider not yet connected can be");
    assert!(!state.account_action(Provider::Claude, AccountChange::Connect).enabled, "a connected provider is not connected again");
    assert!(state.account_action(Provider::Claude, AccountChange::Add { antigravity: None, name: "Work".into() }).enabled);
    assert!(!state.account_action(Provider::Claude, AccountChange::Add { antigravity: None, name: "default".into() }).enabled, "two accounts never share a name");
    assert!(!state.account_action(Provider::Codex, AccountChange::Add { antigravity: None, name: "Work".into() }).enabled, "a provider is connected before an account is added to it");
    let before = state.accounts.clone();
    exec(&mut state, user(), Command::ChangeAccounts { provider: Provider::Codex, change: AccountChange::Connect }).unwrap();
    assert_eq!(state.accounts, before, "the settings record the accounts; no sign-in is recorded");
    assert!(state.account_logins.is_empty());
}

/// 97 messages to the orchestrator stayed open after their tasks ended: `close_request` waits for
/// the tasks and nobody came back once they had.
#[test]
fn a_message_closes_when_its_last_task_ends_and_a_users_request_does_not() {
    let mut s = fixture();
    exec(&mut s, user(), Command::CreateRequest {
        request_id: "m".into(), body: "Launch two more".into(), auto_merge: false, maintenance: false, message: true,
    }).unwrap();
    exec(&mut s, orchestrator(), Command::TitleRequest { request_id: "m".into(), title: "Two more".into() }).unwrap();
    for task in ["m-1", "m-2"] {
        exec(&mut s, orchestrator(), Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: task.into(), request_id: "m".into(), title: task.into(), agent_id: None, review_prs: false,
            dependencies: BTreeSet::new(), stack: None, launch: Some(crate::LaunchPlan::new("node", "/tmp")),
        }).unwrap();
    }
    exec(&mut s, user(), Command::CancelTask { task_id: "m-1".into(), reason: None }).unwrap();
    assert!(!s.requests[&"m".into()].closed, "one of its tasks is still open");
    exec(&mut s, user(), Command::CancelTask { task_id: "m-2".into(), reason: None }).unwrap();
    assert!(s.requests[&"m".into()].closed);
    exec(&mut s, user(), Command::CancelTask { task_id: "t".into(), reason: None }).unwrap();
    assert!(!s.requests[&"r".into()].closed, "the orchestrator may still add work to a request of the user's");
}

#[test]
fn alondra_closes_a_request_but_never_one_with_open_tasks() {
    let mut s = fixture();
    let close = |withdrawn| Command::CloseRequest { covered_by: vec![], outcome: None, request_id: "r".into(), answer: None, withdrawn, title: None, headline: None, folded_into: None };
    assert!(exec(&mut s, Actor::System, close(false)).is_err());
    exec(&mut s, user(), Command::CancelTask { task_id: "t".into(), reason: None }).unwrap();
    exec(&mut s, Actor::System, close(true)).unwrap();
    assert!(s.requests[&"r".into()].closed && s.requests[&"r".into()].withdrawn);
}
#[test]
fn cards_about_a_pr_named_by_its_repository_get_an_id_the_apps_can_open() {
    let mut s = fixture();
    exec(&mut s, agent(), Command::RegisterPr { task_id: "t".into(), pr_id: "github.com/owner/repo#1".into(),
        host: "github.com".into(), repository: "owner/repo".into(), number: 1, head: "head1".into(), base: "main".into(),
        allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None }).unwrap();
    let pr = &s.pull_requests[&"github.com/owner/repo#1".into()];
    assert_eq!(pr.slug(), "t");
    assert!(alondra_core::id::valid(&format!("problem-merge-{}-abc123", pr.slug())));
    let mut s = fixture();
    register(&mut s);
    assert_eq!(s.pull_requests[&"pr".into()].slug(), "pr", "cards already open about an older PR keep their id");
}

#[test]
fn the_daemon_records_each_accounts_usage_and_the_index_reads_its_margin() {
    use alondra_core::accounts::{AccountBilling, AccountId, AccountState, AccountStatus, Provider};
    use alondra_core::usage::{Share, UsageReading, WindowKind, WindowReading};
    let account = |id: &str| AccountStatus { antigravity: None,
        provider: Provider::Claude, id: AccountId::parse(id).unwrap(), name: id.into(), state: AccountState::SignedIn,
        native_identity: None, email: None, plan: None, billing: AccountBilling::default(), sign_ins: 0, profile: None,
    };
    let (now, day) = (1_790_192_202_000, "2026-09-23");
    let reading = |week: f64| UsageReading {
        windows: vec![WindowReading { kind: WindowKind::Weekly, used: Share::of(week), resets_at: Some(now + 3 * 86_400_000), exhausted: false, models: vec![] }],
        plan: Some("max".into()), complete: true,
    };
    let record = |account: &str, week: f64, day: &str| Command::RecordAccountUsage {
        provider: Provider::Claude, account: AccountId::parse(account).unwrap(), reading: reading(week), at: now, day: day.into(),
    };
    let mut s = DomainState::new("epoch");
    exec(&mut s, Actor::System, Command::RecordAccounts { accounts: vec![account("default"), account("work")], reserve: Share::of(0.8) }).unwrap();
    assert_eq!(exec(&mut s, user(), record("default", 0.4, day)).unwrap_err().code, "forbidden");
    assert_eq!(exec(&mut s, Actor::System, record("default", 0.4, "yesterday")).unwrap_err().code, "invalid_input");
    exec(&mut s, Actor::System, record("default", 0.4, day)).unwrap();
    exec(&mut s, Actor::System, record("work", 0.0, day)).unwrap();
    let index = ReadIndex::build(&s);
    let margins = index.margins(now, day);
    assert_eq!(margins.accounts.iter().map(|m| (m.account.as_str(), m.own)).collect::<Vec<_>>(), [("default", 0.6), ("work", 1.0)]);
    assert_eq!(margins.combined, Some(0.8));
    assert_eq!(index.usage(now, day).map(|usage| usage.week_percent), Some(20.0));
    let restored: DomainState = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
    assert_eq!((restored.account_usage, restored.account_reserve), (s.account_usage.clone(), Share::of(0.8)), "the readings survive a restart");
    exec(&mut s, Actor::System, Command::RecordAccounts { accounts: vec![account("default")], reserve: Share::of(0.8) }).unwrap();
    assert_eq!(s.account_usage.iter().map(|u| u.account.as_str()).collect::<Vec<_>>(), ["default"], "a removed account's usage goes with it");
}

/// What the user changes of the accounts from Settings reaches the recorded accounts at once, in
/// the order and state the next check of `options.toml` will see.
#[test]
fn a_settings_change_to_the_accounts_is_recorded_as_the_file_will_hold_it() {
    use alondra_core::accounts::{AccountBilling, AccountChange, AccountId, AccountState, AccountStatus, Policy, Provider};
    let account = |id: &str, state| AccountStatus { antigravity: None,
        provider: Provider::Claude, id: AccountId::parse(id).unwrap(), name: id.into(), state, native_identity: None, email: Some(format!("{id}@example.org")),
        plan: Some("max".into()), billing: AccountBilling::default(), sign_ins: 0, profile: None,
    };
    let mut s = DomainState::new("epoch");
    exec(&mut s, Actor::System, Command::RecordAccounts { accounts: vec![
        account("default", AccountState::SignedIn), account("work", AccountState::SignedIn),
    ], reserve: alondra_core::usage::default_reserve() }).unwrap();
    let id = |text: &str| AccountId::parse(text).unwrap();
    let change = |s: &mut DomainState, change| exec(s, user(), Command::ChangeAccounts { provider: Provider::Claude, change });
    let order = |s: &DomainState| s.accounts.iter().map(|a| (a.id.to_string(), a.state)).collect::<Vec<_>>();

    assert_eq!(exec(&mut s, agent(), Command::ChangeAccounts { provider: Provider::Claude, change: AccountChange::SetPolicy { policy: Policy::Chain } })
        .unwrap_err().code, "forbidden", "only the user changes the accounts");
    change(&mut s, AccountChange::MoveUp { account: id("work") }).unwrap();
    assert_eq!(order(&s), [("work".into(), AccountState::SignedIn), ("default".into(), AccountState::SignedIn)]);
    change(&mut s, AccountChange::Disable { account: id("work") }).unwrap();
    assert_eq!(s.accounts[0].state, AccountState::Disabled);
    assert_eq!(s.accounts[0].email, None, "a disabled account is not checked, so its email is not known");
    assert_eq!(change(&mut s, AccountChange::Disable { account: id("work") }).unwrap_err().code, "unchanged");
    change(&mut s, AccountChange::Enable { account: id("work") }).unwrap();
    assert_eq!(s.accounts[0].state, AccountState::Unchecked, "turned on, it waits for its next check");
    change(&mut s, AccountChange::SetWeight { account: id("work"), weight: Some(3) }).unwrap();
    assert_eq!(s.accounts[0].billing, AccountBilling::Subscription { plan: None, weight: Some(3) });
    change(&mut s, AccountChange::SetPolicy { policy: Policy::Chain }).unwrap();
    assert_eq!(ReadIndex::build(&s).account_policy(), Policy::Chain);
    assert_eq!(change(&mut s, AccountChange::SetMoveWhenExhausted { on: false }).unwrap_err().code, "unchanged", "moving is off by default");
    change(&mut s, AccountChange::SetMoveWhenExhausted { on: true }).unwrap();
    assert!(ReadIndex::build(&s).account_moves());
    let refused = change(&mut s, AccountChange::Remove { account: AccountId::default_account() }).unwrap_err();
    assert_eq!(refused.why(), crate::Refusal::DefaultAccountStays { name: "default".into() });
    change(&mut s, AccountChange::Remove { account: id("work") }).unwrap();
    assert_eq!(order(&s), [("default".into(), AccountState::SignedIn)]);
    let restored: DomainState = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
    assert_eq!(restored.account_policy, Policy::Chain, "the policy survives a restart");
    assert!(restored.account_moves, "so does moving nodes");
}

#[test]
fn mixed_account_order_conflicts_only_with_configuration_and_qualified_tasks_do_not_collide() {
    use alondra_core::accounts::{AccountBilling, AccountChange, AccountKey, AccountState, AccountStatus, Provider};
    let mut s = fixture();
    let keys = [AccountKey::native(Provider::Claude), AccountKey::native(Provider::Codex)];
    let accounts = keys.iter().map(|key| AccountStatus { antigravity: None, provider: key.provider, id: key.account.clone(), name: key.provider.as_str().into(),
        state: AccountState::SignedIn, native_identity: None, email: None, plan: None, billing: AccountBilling::default(), sign_ins: 0, profile: None }).collect();
    exec(&mut s, Actor::System, Command::RecordAccounts { accounts, reserve: alondra_core::usage::default_reserve() }).unwrap();
    exec(&mut s, Actor::System, Command::RecordAccountConfiguration { order: keys.to_vec(), version: "settings-one".into() }).unwrap();
    let stale = Command::SetAccountOrder { order: keys.iter().rev().cloned().collect(), expected_config_version: "settings-old".into() };
    assert_eq!(exec(&mut s, user(), stale).unwrap_err().code, "stale_config");
    exec(&mut s, Actor::System, Command::RecordAccountUsage { provider: Provider::Codex, account: keys[1].account.clone(),
        reading: alondra_core::usage::UsageReading::default(), at: 1, day: "2026-10-25".into() }).unwrap();
    exec(&mut s, user(), Command::SetAccountOrder { order: keys.iter().rev().cloned().collect(), expected_config_version: "settings-one".into() }).unwrap();
    assert_eq!(ReadIndex::build(&s).account_order(), &[keys[1].clone(), keys[0].clone()]);
    assert_eq!(ReadIndex::build(&s).account_policy(), alondra_core::accounts::Policy::Margin);
    let duplicate = Command::SetAccountOrder { order: vec![keys[0].clone(), keys[0].clone()], expected_config_version: "settings-one".into() };
    assert_eq!(exec(&mut s, user(), duplicate).unwrap_err().code, "invalid_input");
    assert_eq!(s.tasks_on_account_key(&keys[0]), 1);
    assert_eq!(s.tasks_on_account_key(&keys[1]), 0);
    let task = s.tasks.get_mut(&TaskId::from("t")).unwrap();
    task.provider = Provider::Codex;
    assert_eq!(s.tasks_on_account_key(&keys[0]), 0);
    assert_eq!(ReadIndex::build(&s).nodes_on_account_key(&keys[1]), 1);
    exec(&mut s, user(), Command::ChangeAccounts { provider: Provider::Claude, change: AccountChange::Disable { account: keys[0].account.clone() } }).unwrap();
    assert_eq!(exec(&mut s, user(), Command::ChangeAccounts { provider: Provider::Codex, change: AccountChange::Disable { account: keys[1].account.clone() } }).unwrap_err().code, "invalid_input");
}

#[test]
fn task_selection_is_committed_metadata_and_only_the_system_records_pending_switches() {
    use alondra_core::accounts::{AccountKey, Provider};
    use alondra_core::model_selection::{ModelKey, ModelProfile, ModelSelection, PendingTaskSelection, TaskSelection};
    let mut s = fixture();
    let mut intent = TaskSelection::automatic(ModelProfile::Implementation);
    intent.request_model(Some(ModelKey { provider: Provider::Codex, model: "advertised-model".into() }));
    intent.requested_reasoning_effort = Some("high".into());
    let model = ModelSelection { model: intent.requested.clone().unwrap(), reasoning_effort: Some("high".into()), catalog_revision: "native-catalog".into() };
    let pending = PendingTaskSelection { account: AccountKey::native(Provider::Codex), model: model.clone(), reason: "The previous account reached its limit".into() };
    let record = |selection, pending| Command::RecordTaskSelection { task_id: "t".into(), selection, pending };
    assert_eq!(exec(&mut s, user(), record(intent.clone(), Some(pending.clone()))).unwrap_err().code, "forbidden");
    exec(&mut s, Actor::System, record(intent.clone(), Some(pending.clone()))).unwrap();
    let index = ReadIndex::build(&s);
    assert_eq!(index.pending_task_selection(&"t".into()), Some(&pending));
    assert!(index.task_selection(&"t".into()).unwrap().effective.is_none());
    intent.effective = Some(model.clone());
    assert_eq!(exec(&mut s, Actor::System, record(intent.clone(), None)).unwrap_err().code, "invalid_input", "the new model is not effective before its provider is admitted");
    exec(&mut s, Actor::System, Command::RecordAccounts { accounts: vec![alondra_core::accounts::AccountStatus { antigravity: None,
        provider: Provider::Codex, id: AccountKey::native(Provider::Codex).account, name: "Native".into(), state: alondra_core::accounts::AccountState::SignedIn,
        native_identity: None, email: None, plan: None, billing: Default::default(), sign_ins: 0, profile: None,
    }], reserve: alondra_core::usage::default_reserve() }).unwrap();
    exec(&mut s, Actor::System, Command::RecordModelCatalog { catalog: alondra_core::model_selection::AccountModelCatalog {
        account: AccountKey::native(Provider::Codex), revision: "native-catalog".into(), native_default: None, measured_at: 1,
        models: vec![alondra_core::model_selection::CatalogModel { model: "advertised-model".into(), display_name: "Advertised".into(), reasoning_efforts: vec!["high".into()],
            default_reasoning_effort: Some("high".into()), context_window: None, input_modalities: vec![], is_default: false, hidden: false }],
    } }).unwrap();
    exec(&mut s, Actor::System, Command::AdmitExecution { provider: Provider::Codex, task_id: "t".into(), agent_id: "a".into(), conversation: "native-conversation".into(),
        instance: "native-instance".into(), host: "codex-host".into(), model: None, account: None, leaves_limit: None }).unwrap();
    exec(&mut s, Actor::System, record(intent.clone(), None)).unwrap();
    let index = ReadIndex::build(&s);
    assert!(index.pending_task_selection(&"t".into()).is_none());
    assert_eq!(index.task_selection(&"t".into()).unwrap().requested_reasoning_effort.as_deref(), Some("high"));
    let encoded = serde_json::to_value(&s.tasks[&TaskId::from("t")]).unwrap();
    let restored: Task = serde_json::from_value(encoded).unwrap();
    assert_eq!(restored.selection, Some(intent));
}

#[test]
fn an_execution_cannot_grant_itself_a_paid_account_or_rewrite_user_constraints() {
    let mut state = fixture();
    let original = alondra_core::model_selection::TaskSelection::automatic(alondra_core::model_selection::ModelProfile::Implementation);
    exec(&mut state, Actor::System, Command::RecordTaskSelection { task_id: "t".into(), selection: original.clone(), pending: None }).unwrap();
    let mut paid = original.clone();
    paid.account = Some(alondra_core::accounts::AccountKey::native(alondra_core::accounts::Provider::Codex));
    paid.paid_account_grant = paid.account.clone();
    let mut substituted = original.clone(); substituted.allow_model_substitution = false;
    let mut changed_model = original; changed_model.requested = Some(alondra_core::model_selection::ModelKey { provider: alondra_core::accounts::Provider::Codex, model: "other-model".into() });
    for selection in [paid, substituted, changed_model] {
        reject_unchanged(&mut state, Actor::System, Command::RecordTaskSelection { task_id: "t".into(), selection, pending: None }, "invalid_input");
    }
}

#[test]
fn a_pr_merges_by_the_preferred_method_or_the_first_its_repository_allows() {
    use MergeMethod::{Merge, Rebase, Squash};
    assert_eq!(MergeMethod::default(), Squash);
    assert_eq!(MergeMethod::for_pr(Merge, &[Squash, Merge, Rebase]), Some(Merge));
    assert_eq!(MergeMethod::for_pr(Merge, &[Rebase, Squash]), Some(Squash));
    assert_eq!(MergeMethod::for_pr(Squash, &[Rebase, Merge]), Some(Merge));
    assert_eq!(MergeMethod::for_pr(Squash, &[Rebase]), Some(Rebase));
    assert_eq!(MergeMethod::for_pr(Rebase, &[]), None, "no button until GitHub says how the repository merges");
}
#[test]
fn accepting_a_pr_authorizes_its_merge_by_the_method_set_in_settings() {
    use MergeMethod::{Merge, Rebase, Squash};
    for (preferred, allowed, expected) in [
        (Rebase, vec![Squash, Merge, Rebase], Rebase),
        (Merge, vec![Squash, Rebase], Squash),
        (Squash, vec![Merge, Rebase], Merge),
    ] {
        let mut s = fixture();
        if s.merge_method != preferred {
            exec(&mut s, user(), Command::SetMergeMethod { method: preferred }).unwrap();
        }
        assert_eq!(s.merge_method, preferred);
        exec(&mut s, agent(), Command::RegisterPr { task_id: "t".into(), pr_id: "pr".into(), host: "github.com".into(),
            repository: "owner/repo".into(), number: 1, head: "head1".into(), base: "main".into(), allowed_methods: allowed.clone(), branch: None, worktree: None }).unwrap();
        present(&mut s, "d", pr_targets());
        exec(&mut s, user(), Command::AcceptDelivery { presentation_id: "d".into(), targets: pr_targets() }).unwrap();
        let methods: Vec<MergeMethod> = s.merge_authorizations.values().map(|a| a.method).collect();
        assert_eq!(methods, vec![expected], "preferred {preferred:?}, the repository allows {allowed:?}");
    }
}
#[test]
fn only_the_user_sets_the_merge_method_and_merges_already_authorized_keep_theirs() {
    let mut s = fixture();
    for actor in [agent(), orchestrator(), Actor::System] {
        reject_unchanged(&mut s, actor, Command::SetMergeMethod { method: MergeMethod::Rebase }, "forbidden");
    }
    register(&mut s);
    present(&mut s, "d", pr_targets());
    authorize(&mut s);
    exec(&mut s, user(), Command::SetMergeMethod { method: MergeMethod::Rebase }).unwrap();
    assert_eq!(s.merge_method, MergeMethod::Rebase);
    assert_eq!(s.merge_authorizations[&AuthorizationId::from("auth")].method, MergeMethod::Squash);
}
#[test]
fn nodes_rebase_by_default_only_the_user_changes_it_and_old_state_reads_as_rebase() {
    let mut s = fixture();
    assert_eq!(s.branch_update, BranchUpdate::Rebase);
    for actor in [agent(), orchestrator(), Actor::System] {
        reject_unchanged(&mut s, actor, Command::SetBranchUpdate { update: BranchUpdate::Merge }, "forbidden");
    }
    exec(&mut s, user(), Command::SetBranchUpdate { update: BranchUpdate::Merge }).unwrap();
    assert_eq!(s.branch_update, BranchUpdate::Merge);
    let mut stored = serde_json::to_value(&s).unwrap();
    assert_eq!(stored["branch_update"], "merge");
    stored.as_object_mut().unwrap().remove("branch_update");
    assert_eq!(serde_json::from_value::<DomainState>(stored).unwrap().branch_update, BranchUpdate::Rebase);
}
#[test]
fn a_rebase_pushes_with_lease_to_the_tasks_own_branch_and_can_fall_back_to_a_merge() {
    let rebase = BranchUpdate::Rebase.instruction("main");
    for words in ["git rebase origin/main", "git push --force-with-lease", "your task's own branch only, never to main",
        "git rebase --abort", "say so in your delivery", "allowed even if your harness lists `--force` or `-f` as denied",
        "do not open a card", "exact command and its denial message", "git merge -s ours"] {
        assert!(rebase.contains(words), "{words:?} in {rebase}");
    }
    let merge = BranchUpdate::Merge.instruction("main");
    assert!(merge.contains("git merge origin/main") && !merge.contains("force"), "{merge}");
    assert!(BranchUpdate::Rebase.from_default_branch().contains("--force-with-lease"));
    assert!(!BranchUpdate::Merge.from_default_branch().contains("force"));
}

#[test]
fn a_task_keeps_the_project_it_was_created_with() {
    let mut s = fixture();
    exec(&mut s, orchestrator(), Command::TitleRequest { request_id: "r".into(), title: "Work".into() }).unwrap();
    exec(&mut s, orchestrator(), Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "p".into(), request_id: "r".into(), title: "Fix the login".into(),
        agent_id: None, review_prs: false, dependencies: BTreeSet::new(), stack: None,
        launch: Some(crate::LaunchPlan { project: Some("quill".into()), ..crate::LaunchPlan::new("quill/login", "/tmp") }) }).unwrap();
    assert_eq!(s.tasks[&"p".into()].project.as_deref(), Some("quill"));
    assert_eq!(s.tasks[&"t".into()].project, None, "a plan that names no project gives the task none");
    exec(&mut s, user(), Command::CancelTask { task_id: "p".into(), reason: None }).unwrap();
    assert_eq!(s.tasks[&"p".into()].project.as_deref(), Some("quill"), "an ended task keeps it");
    let mut saved = serde_json::to_value(&s.tasks[&"p".into()]).unwrap();
    saved.as_object_mut().unwrap().remove("project");
    assert_eq!(serde_json::from_value::<Task>(saved).unwrap().project, None, "a task saved before projects decodes");
}

#[test]
fn a_user_selection_is_pending_until_admission_and_uses_the_same_action_guard() {
    use alondra_core::accounts::{AccountBilling, AccountId, AccountKey, AccountState, AccountStatus, Provider};
    use alondra_core::model_selection::*;
    let mut state = DomainState::new("epoch");
    exec(&mut state,user(),Command::CreateRequest {request_id:"r".into(),body:"Work".into(),auto_merge:false,maintenance:false,message:false}).unwrap();
    exec(&mut state,Actor::System,Command::RegisterAgent {agent_id:"a".into(),name:"Node".into(),at:0}).unwrap();
    exec(&mut state,orchestrator(),Command::CreateTask { priority: Default::default(),task_id:"t".into(),request_id:"r".into(),title:"Work".into(),agent_id:None,review_prs:false,dependencies:BTreeSet::new(),stack:None,launch:Some(LaunchPlan::new("node","/tmp")),plan_items: None, continues: None}).unwrap();
    exec(&mut state,Actor::System,Command::AdmitExecution {provider:Provider::Codex,task_id:"t".into(),agent_id:"a".into(),conversation:"code-session".into(),instance:"code-instance".into(),host:"alondra-host".into(),model:None,account:None,leaves_limit:None}).unwrap();
    let account = AccountKey::native(Provider::Codex);
    exec(&mut state, Actor::System, Command::RecordAccounts { accounts: vec![AccountStatus { antigravity: None,
        provider: Provider::Codex, id: AccountId::default_account(), name: "Native account".into(), state: AccountState::SignedIn,
        native_identity: None, email: None, plan: None, billing: AccountBilling::default(), sign_ins: 0, profile: None,
    }], reserve: alondra_core::usage::default_reserve() }).unwrap();
    let catalog = AccountModelCatalog { account: account.clone(), revision: "catalog".into(), measured_at: 1, native_default: Some("only-model".into()), models: vec![CatalogModel {
        model: "only-model".into(), display_name: "Only model".into(), reasoning_efforts: vec!["high".into()], default_reasoning_effort: Some("high".into()), context_window: Some(10000), input_modalities: vec!["text".into()], is_default: true, hidden: false,
    }] };
    let model = catalog.select(&RoleModelPolicy::NativeDefault).unwrap();
    exec(&mut state, Actor::System, Command::RecordModelCatalog { catalog }).unwrap();
    let mut verified=TaskSelection::automatic(ModelProfile::Implementation);
    verified.native_tool_denials=Some(vec![]);
    verified.effective=Some(model.clone());
    exec(&mut state,Actor::System,Command::RecordTaskSelection {task_id:"t".into(),selection:verified.clone(),pending:None}).unwrap();
    let mut intent = verified;
    intent.request_model(Some(model.model.clone()));
    intent.requested_reasoning_effort = Some("high".into());
    let pending = PendingTaskSelection { account, model, reason: "The user selected another model".into() };
    let stamp = state.task_selection_stamp(&"t".into()).unwrap();
    let command = |selection, pending| Command::RequestTaskSelection { task_id: "t".into(), expected_selection: stamp.clone(), selection, pending };
    assert!(state.task_selection_action(&"t".into(), intent.clone(), pending.clone()).enabled);
    let mut other_account=pending.clone();other_account.account.account=AccountId::parse("another-account").unwrap();
    assert!(!state.task_selection_action(&"t".into(),intent.clone(),other_account.clone()).enabled);
    assert_eq!(exec(&mut state,user(),command(intent.clone(),other_account)).unwrap_err().code,"invalid_input");
    let mut other_provider=pending.clone();other_provider.account.provider=Provider::Claude;other_provider.model.model.provider=Provider::Claude;
    assert!(!state.task_selection_action(&"t".into(),intent.clone(),other_provider.clone()).enabled);
    assert_eq!(exec(&mut state,user(),command(intent.clone(),other_provider)).unwrap_err().code,"invalid_input");
    let mut new_pin=intent.clone();new_pin.account=Some(pending.account.clone());
    assert!(!state.task_selection_action(&"t".into(),new_pin,pending.clone()).enabled,"active editing cannot create an account pin");
    let mut new_grant=intent.clone();new_grant.paid_account_grant=Some(pending.account.clone());
    assert!(!state.task_selection_action(&"t".into(),new_grant,pending.clone()).enabled,"active editing cannot create payment consent");
    let mut changed_effort=pending.clone();changed_effort.model.reasoning_effort=None;
    assert!(!state.task_selection_action(&"t".into(),intent.clone(),changed_effort).enabled,"active effort stays fixed because the verified native control only changes model");
    let mut unknown=state.clone();
    unknown.tasks.get_mut(&TaskId::from("t")).unwrap().selection.as_mut().unwrap().native_tool_denials=None;
    let mut unknown_intent=intent.clone();unknown_intent.native_tool_denials=None;
    assert!(!unknown.task_selection_action(&"t".into(),unknown_intent,pending.clone()).enabled,"Unknown native restrictions cannot silently permit Codex");
    let mut denied=state.clone();
    denied.tasks.get_mut(&TaskId::from("t")).unwrap().selection.as_mut().unwrap().native_tool_denials=Some(vec!["Write".into()]);
    let mut denied_intent=intent.clone();denied_intent.native_tool_denials=Some(vec!["Write".into()]);
    let denied_stamp=denied.task_selection_stamp(&"t".into()).unwrap();
    assert!(!denied.task_selection_action(&"t".into(),denied_intent.clone(),pending.clone()).enabled);
    assert_eq!(exec(&mut denied,user(),Command::RequestTaskSelection {task_id:"t".into(),expected_selection:denied_stamp,selection:denied_intent,pending:pending.clone()}).unwrap_err().code,"unsupported_tool_policy");
    let mut forged=intent.clone();forged.native_tool_denials=None;
    assert!(!state.task_selection_action(&"t".into(),forged,pending.clone()).enabled,"A user selection cannot erase the verified runtime fact");

    let mut substituted = intent.clone();
    substituted.requested = Some(ModelKey { provider: Provider::Claude, model: "earlier-user-choice".into() });
    substituted.requested_reasoning_effort = Some("earlier-effort".into());
    substituted.allow_model_substitution = true;
    assert!(state.task_selection_action(&"t".into(), substituted.clone(), pending.clone()).enabled, "authorized substitution keeps the original model and effort intent");
    substituted.allow_model_substitution = false;
    assert!(!state.task_selection_action(&"t".into(), substituted, pending.clone()).enabled);
    let mut progress_only = state.clone();
    progress_only.revision += 1;
    progress_only.tasks.get_mut(&TaskId::from("t")).unwrap().revision += 1;
    assert_eq!(progress_only.task_selection_stamp(&"t".into()).as_deref(), Some(stamp.as_str()));
    let mut changed_epoch = state.clone();
    changed_epoch.data_epoch = "a-different-data-epoch".into();
    assert_ne!(changed_epoch.task_selection_stamp(&"t".into()), Some(stamp.clone()));

    assert_eq!(exec(&mut state, agent(), command(intent.clone(), pending.clone())).unwrap_err().code, "forbidden");
    let mut stale = pending.clone();
    stale.model.catalog_revision = "old-catalog".into();
    assert!(!state.task_selection_action(&"t".into(), intent.clone(), stale.clone()).enabled);
    assert_eq!(exec(&mut state, user(), command(intent.clone(), stale)).unwrap_err().code, "model_unavailable");
    let mut forged = intent.clone();
    forged.effective = None;
    assert_eq!(exec(&mut state, user(), command(forged, pending.clone())).unwrap_err().code, "invalid_input");
    exec(&mut state, user(), command(intent.clone(), pending.clone())).unwrap();
    assert_eq!(state.tasks[&TaskId::from("t")].selection.as_ref().unwrap().effective.as_ref(),Some(&pending.model));
    assert_eq!(state.tasks[&TaskId::from("t")].pending_selection.as_ref(), Some(&pending));
    let mut cancelled=state.clone();let original_selection=cancelled.tasks[&TaskId::from("t")].selection.clone();
    exec(&mut cancelled,user(),Command::CancelTask {task_id:"t".into(), reason: None}).unwrap();
    assert!(cancelled.tasks[&TaskId::from("t")].pending_selection.is_none(),"a model change cannot remain pending after cancellation starts");
    assert_eq!(cancelled.tasks[&TaskId::from("t")].selection,original_selection,"cancellation preserves requested model, account and grant provenance");
    assert!(!state.task_selection_action(&"t".into(), intent.clone(), pending.clone()).enabled);
    assert_eq!(exec(&mut state, user(), command(intent, pending)).unwrap_err().code, "selection_pending");
}

#[test]
fn native_account_is_chosen_at_first_admission_and_cannot_change_after_release(){
    use alondra_core::accounts::{AccountId,AccountKey,Provider};
    use alondra_core::model_selection::{TaskSelection,ModelProfile};
    for (provider,typed) in [Provider::Claude,Provider::Codex].into_iter().flat_map(|provider|[false,true].map(|typed|(provider,typed))){
        let mut state=fixture();let work=AccountId::parse("work").unwrap();
        if typed {exec(&mut state,Actor::System,Command::RecordTaskSelection{task_id:"t".into(),selection:TaskSelection::automatic(ModelProfile::Implementation),pending:None}).unwrap();}
        let admit=|provider,account,instance:&str|Command::AdmitExecution{provider,task_id:"t".into(),agent_id:"a".into(),conversation:"same-native-conversation".into(),instance:instance.into(),host:"alondra-host".into(),model:None,account,leaves_limit:None};
        exec(&mut state,Actor::System,admit(provider,Some(work.clone()),"first")).unwrap();
        assert_eq!(state.tasks[&TaskId::from("t")].account_key(),AccountKey::new(provider,work.clone()));
        let other=if provider==Provider::Claude{Provider::Codex}else{Provider::Claude};
        reject_unchanged(&mut state,Actor::System,admit(other,Some(work.clone()),"other-provider"),"active_account_immutable");
        reject_unchanged(&mut state,Actor::System,admit(provider,None,"other-account"),"active_account_immutable");
        exec(&mut state,Actor::System,Command::ReleaseTask{task_id:"t".into(),reason:"The physical old host has ended".into(),relaunch:Relaunch::ByItself,cwd:None}).unwrap();
        assert!(state.lifecycle_of(&"t".into()).unwrap().execution().is_none());
        reject_unchanged(&mut state,Actor::System,admit(other,Some(work.clone()),"after-release-provider"),"active_account_immutable");
        reject_unchanged(&mut state,Actor::System,admit(provider,None,"after-release-account"),"active_account_immutable");
        exec(&mut state,Actor::System,admit(provider,Some(work),"same-account")).unwrap();
    }
}

#[test]
fn a_crash_report_is_offered_for_the_last_failure_a_report_explains() {
    let mut sdk = fixture();
    exec(&mut sdk, Actor::System, Command::RegisterAgent { agent_id: "s".into(), name: "SDK".into(), at: 0 }).unwrap();
    exec(&mut sdk, orchestrator(), Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "sdk".into(), request_id: "r".into(),
        title: "SDK".into(), agent_id: None, review_prs: false, dependencies: BTreeSet::new(), stack: None,
        launch: Some(crate::LaunchPlan::new("node", "/tmp")) }).unwrap();
    exec(&mut sdk, Actor::System, Command::AdmitExecution { provider: Default::default(), task_id: "sdk".into(), agent_id: "s".into(),
        conversation: "conversation".into(), instance: "instance".into(), host: "sdk-host".into(), model: None, account: None, leaves_limit: None }).unwrap();
    let LifecycleRecord::Planned { input } = sdk.lifecycle_journal[&TaskId::from("sdk")][0].clone() else { panic!("planned first") };
    exec(&mut sdk, Actor::System, Command::RecordRuntimeFacts { task_id: "sdk".into(), generation: 1, facts: vec![
        RuntimeObservation::ResourceAvailable, RuntimeObservation::TurnStarted { turn: "turn".into(), input },
    ] }).unwrap();
    let task = TaskId::from("sdk");
    let offered = |state: &DomainState| state.report_failure_action(&task).enabled.then(|| state.task_failure(&task)).flatten();
    assert_eq!(offered(&sdk), None, "a task that works offers none");
    let mut finished = sdk.clone();
    exec(&mut finished, Actor::System, Command::RecordTurnBoundary { task_id: "sdk".into(), generation: 1, turn: "turn".into(), failure: None, failed: None }).unwrap();
    assert_eq!(offered(&finished), None, "a turn that ended is no failure");
    let mut ended = sdk.clone();
    exec(&mut ended, Actor::System, Command::RecordHostEnded { task_id: "sdk".into(), generation: 1, resumes: false, ended_work: vec![], by_alondra: false, end: None }).unwrap();
    assert_eq!(offered(&ended), Some(ReportedFailure::SessionEnded));
    let mut paused = sdk.clone();
    exec(&mut paused, Actor::System, Command::MoveNode { agent_id: "s".into(), event: NodeEvent::Paused { pause: Pause {
        reason: PauseReason::ByUser, since: 1, cut: None, turn_since: None, cleanup: PauseCleanup::Done, released: false } } }).unwrap();
    exec(&mut paused, Actor::System, Command::RecordHostEnded { task_id: "sdk".into(), generation: 1, resumes: true, ended_work: vec![], by_alondra: true, end: None }).unwrap();
    assert_eq!(offered(&paused), None, "a pause by the user stops the host: that is no failure");
    let mut held = sdk.clone();
    exec(&mut held, Actor::System, Command::MoveNode { agent_id: "s".into(), event: NodeEvent::Paused { pause: Pause {
        reason: PauseReason::Disk, since: 1, cut: None, turn_since: None, cleanup: PauseCleanup::Done, released: false } } }).unwrap();
    exec(&mut held, Actor::System, Command::RecordHostEnded { task_id: "sdk".into(), generation: 1, resumes: true, ended_work: vec![], by_alondra: false, end: None }).unwrap();
    assert_eq!(offered(&held), Some(ReportedFailure::SessionEnded), "no other pause stops the host: its end is a failure");
    let mut lost = sdk.clone();
    exec(&mut lost, Actor::System, Command::RecordHostLost { task_id: "sdk".into(), reason: "the host did not answer".into(), quiet: false, signed_out: true, node: None, cause: None, release: String::new() }).unwrap();
    assert_eq!(offered(&lost), Some(ReportedFailure::NotResumed));
    assert_eq!(offered(&fixture()), None, "the fixture's task never ran through a host");
    let refused = lost.guard(&agent(), &CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: lost.data_epoch.clone(),
        command_id: "report".into(), expected_revision: lost.revision, command: Command::ReportFailure { task_id: task.clone() } });
    assert_eq!(refused.unwrap_err().code, "forbidden", "only the user asks for a report");
    assert_eq!(["session-ended", "message-not-delivered", "not-resumed"],
        [ReportedFailure::SessionEnded.word(), ReportedFailure::MessageNotDelivered.word(), ReportedFailure::NotResumed.word()]);
}



#[test]
fn a_policy_refusal_stands_until_the_account_itself_changes() {
    use alondra_core::accounts::{AccountBilling, AccountKey, AccountState, AccountStatus, Provider};
    let codex = AccountKey::native(Provider::Codex);
    let status = |state: AccountState, email: &str, billing: AccountBilling| AccountStatus { antigravity: None, provider: Provider::Codex, id: codex.account.clone(), name: "codex".into(),
        state, native_identity: None, email: Some(email.into()), plan: None, billing, sign_ins: 0, profile: None };
    let record = |s: &mut DomainState, seen: AccountStatus| { exec(s, Actor::System, Command::RecordAccounts { accounts: vec![seen], reserve: alondra_core::usage::default_reserve() }).unwrap(); };
    let refused = || {
        let mut s = fixture();
        record(&mut s, status(AccountState::SignedIn, "same@example.invalid", AccountBilling::default()));
        exec(&mut s, Actor::System, Command::RecordAccountPolicyRefused { provider: Provider::Codex, account: codex.account.clone() }).unwrap();
        assert_eq!(s.accounts[0].state, AccountState::PolicyRefused);
        s
    };
    let mut s = refused();
    for _ in 0..3 { record(&mut s, status(AccountState::SignedIn, "same@example.invalid", AccountBilling::default())); }
    record(&mut s, status(AccountState::Unchecked, "same@example.invalid", AccountBilling::default()));
    assert_eq!(s.accounts[0].state, AccountState::PolicyRefused, "probing again decides nothing: time does not clear it");
    for (name, seen) in [
        ("another identity", status(AccountState::SignedIn, "other@example.invalid", AccountBilling::default())),
        ("another billing", status(AccountState::SignedIn, "same@example.invalid", AccountBilling::PayPerUse)),
        ("turned off", status(AccountState::Disabled, "same@example.invalid", AccountBilling::default())),
        ("signed out", status(AccountState::SignedOut, "same@example.invalid", AccountBilling::default())),
    ] {
        let mut s = refused();
        record(&mut s, seen);
        assert_ne!(s.accounts[0].state, AccountState::PolicyRefused, "{name} closes the refusal");
    }
    let mut s = refused();
    record(&mut s, status(AccountState::Disabled, "same@example.invalid", AccountBilling::default()));
    record(&mut s, status(AccountState::SignedIn, "same@example.invalid", AccountBilling::default()));
    assert_eq!(s.accounts[0].state, AccountState::SignedIn, "enabling it again closes the refusal");
}
