//! The buttons a delivering agent offers: a press asks that agent, keeps the delivery open and
//! ends with what the agent says happened.
use super::lifecycle_tests::{assert_aggregate_rules, exec, must, node, sdk_turn, user, world};
use super::*;
use alondra_domain_model::action_runs::{ActionOutcome, ActionRun, ActionRunState, AgentAction, DeliveryActions};
use alondra_domain_model::command_runs::CommandToRun;

const COMMIT: &str = "c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1";

fn button(id: &str, label: &str, reaches_others: bool) -> AgentAction {
    AgentAction { id: id.into(), label: label.into(), does: format!("{label} from this commit"), reaches_others: Some(reaches_others) }
}
fn install() -> AgentAction {
    button("install", "Install on my iPhone", false)
}
fn offer(list: Vec<AgentAction>) -> CardSpec {
    let mut card = CardSpec::delivery("Review the result", &[], true);
    card.actions = Some(Box::new(DeliveryActions { list, commit: Some(COMMIT.into()) }));
    card
}
fn result(id: &str, card: CardSpec, is_final: bool, nothing_to_review: bool) -> Command {
    Command::PresentResult {
        attachments: vec![], task_id: "t".into(), interaction_id: id.into(), body: "Done".into(), is_final, nothing_to_review,
        targets: vec![DeliveryTarget::Text { text: "Done".into() }], checklist: vec![], card,
    }
}
fn end_turn(s: &mut DomainState, turn: &str) {
    must(s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: turn.into(), failure: None, failed: None });
}
/// Task "t" of node "a", delivered with `list` and resting.
fn delivered(list: Vec<AgentAction>) -> DomainState {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    must(&mut s, node("a"), result("d1", offer(list), true, false));
    end_turn(&mut s, "turn-1");
    s
}
fn press_of(delivery: &str, action: &str) -> Command {
    Command::PressAction { presentation_id: delivery.into(), action: action.into() }
}
fn press(s: &mut DomainState) -> CommandOutcome {
    must(s, user(), press_of("d1", "install"))
}
fn runs(s: &DomainState) -> &[ActionRun] {
    &s.tasks[&TaskId::from("t")].action_runs
}
fn last_run(s: &DomainState) -> ActionRun {
    runs(s).last().expect("a run").clone()
}
fn pending(s: &DomainState) -> Vec<String> {
    replay(&"t".into(), &s.lifecycle_journal[&TaskId::from("t")]).unwrap().pending_inputs().iter().map(|input| input.as_str().to_owned()).collect()
}
/// The agent starts the turn that takes the oldest input waiting for it.
fn takes(s: &mut DomainState, turn: &str) {
    let input = pending(s).first().expect("an input waits for the agent").clone();
    must(s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation: 1, facts: vec![
        RuntimeObservation::TurnStarted { turn: turn.into(), input },
    ] });
}
fn running() -> DomainState {
    let mut s = delivered(vec![install()]);
    press(&mut s);
    takes(&mut s, "turn-2");
    assert_eq!(last_run(&s).state, ActionRunState::Running);
    s
}
fn report_of(run: &str, outcome: ActionOutcome, text: &str, head: &str, dirty: bool) -> Command {
    Command::ReportAction { task_id: "t".into(), run: run.into(), outcome, text: text.into(), head: Some(head.into()), dirty }
}
fn report(s: &mut DomainState, outcome: ActionOutcome, text: &str) -> CommandOutcome {
    let run = last_run(s).id;
    must(s, node("a"), report_of(&run, outcome, text, COMMIT, false))
}
fn refused(s: &mut DomainState, actor: Actor, command: Command) -> DomainError {
    let before = s.clone();
    let error = exec(s, actor, command).unwrap_err();
    assert_eq!(*s, before, "a refused command changes nothing");
    error
}
/// What the journal of "t" holds for its agent.
fn told(s: &DomainState) -> Vec<String> {
    s.lifecycle_journal[&TaskId::from("t")].iter().filter_map(|record| match record {
        LifecycleRecord::Told { text, .. } => text.clone(),
        _ => None,
    }).collect()
}
fn notices(outcome: &CommandOutcome) -> usize {
    outcome.effects.iter().filter(|effect| matches!(effect, DomainEffect::NotifyAction { .. })).count()
}
fn state(s: &DomainState) -> TaskState {
    s.tasks[&TaskId::from("t")].state
}

// spec: delivery-card/agent-actions/a-final-result-carries-its-buttons
#[test]
fn a_final_result_keeps_its_buttons_and_the_commit_it_delivers() {
    let s = delivered(vec![install()]);
    let kept = s.interactions[&InteractionId::from("d1")].card.actions.clone().unwrap();
    assert_eq!((kept.list, kept.commit), (vec![install()], Some(COMMIT.to_owned())));
}

// spec: delivery-card/agent-actions/the-buttons-keep-their-limits
#[test]
fn buttons_outside_their_limits_create_no_card() {
    let change = |change: fn(&mut AgentAction)| {
        let mut action = install();
        change(&mut action);
        vec![action]
    };
    let cases = [
        ((0..4).map(|n| button(&format!("a{n}"), "Open it", false)).collect(), "actions"),
        (vec![install(), install()], "actions[1].id"),
        (change(|a| a.label.clear()), "actions[0].label"),
        (change(|a| a.label = "x".repeat(41)), "actions[0].label"),
        (change(|a| a.does.clear()), "actions[0].does"),
        (change(|a| a.does = "x".repeat(201)), "actions[0].does"),
        (change(|a| a.reaches_others = None), "actions[0].reaches_others"),
    ];
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    for (list, field) in cases {
        let error = refused(&mut s, node("a"), result("d1", offer(list), true, false));
        assert_eq!((error.code.as_str(), error.subject.as_deref()), ("actions_invalid", Some(field)));
    }
    for (is_final, nothing_to_review) in [(false, false), (true, true)] {
        let error = refused(&mut s, node("a"), result("d1", offer(vec![install()]), is_final, nothing_to_review));
        assert_eq!((error.code.as_str(), error.subject.as_deref()), ("actions_invalid", Some("actions")));
    }
}

// spec: delivery-card/agent-actions/a-press-leaves-the-delivery-open
#[test]
fn a_press_asks_for_one_run_and_leaves_the_delivery_as_it_was() {
    let mut s = delivered(vec![install()]);
    let card = s.interactions[&InteractionId::from("d1")].clone();
    press(&mut s);
    assert_eq!(runs(&s).len(), 1);
    assert_eq!((last_run(&s).state, state(&s)), (ActionRunState::Requested, TaskState::ForYourReview));
    assert_eq!(s.interactions[&InteractionId::from("d1")], card);
    assert!(s.takes_actions(&"t".into(), &"d1".into()));
    assert_aggregate_rules(&s);
}

// spec: delivery-card/agent-actions/the-agent-is-told-exactly-what-was-pressed
#[test]
fn the_agent_is_told_what_was_pressed_on_which_commit_and_what_the_press_allows() {
    let mut s = delivered(vec![install()]);
    press(&mut s);
    let run = last_run(&s).id;
    let [message] = told(&s).try_into().unwrap();
    for part in [run.as_str(), "Install on my iPhone", "Install on my iPhone from this commit", COMMIT, "nothing else", "never merge",
        "never install or restart Alondra", "report_action"] {
        assert!(message.contains(part), "the message names {part}: {message}");
    }
}

// spec: delivery-card/agent-actions/the-message-says-whether-publishing-is-allowed
#[test]
fn the_message_allows_publishing_only_for_a_button_that_reaches_other_people() {
    for (reaches, permission) in [
        (true, "The user confirmed that this reaches other people: publish or deploy only what the button says."),
        (false, "This button does not say it reaches other people: if it would publish or deploy, do not do it and report \"failed\"."),
    ] {
        let mut s = delivered(vec![button("install", "Deploy to production", reaches)]);
        press(&mut s);
        assert!(told(&s)[0].contains(permission), "{}", told(&s)[0]);
    }
}

// spec: delivery-card/agent-actions/one-action-runs-at-a-time
// spec: delivery-card/agent-actions/the-same-press-twice-starts-one-run
#[test]
fn a_second_press_while_one_runs_is_refused_and_tells_the_agent_nothing() {
    let mut s = delivered(vec![install(), button("open-web", "Open the web", false)]);
    press(&mut s);
    for action in ["install", "open-web"] {
        let error = refused(&mut s, user(), press_of("d1", action));
        assert_eq!(error.code, "action_running");
    }
    assert_eq!((runs(&s).len(), told(&s).len()), (1, 1));
}

// spec: delivery-card/agent-actions/a-finished-action-can-be-pressed-again
#[test]
fn a_failed_action_is_pressed_again_as_a_second_run() {
    let mut s = running();
    report(&mut s, ActionOutcome::Failed, "Your iPhone is locked");
    press(&mut s);
    assert_eq!(runs(&s).iter().map(|run| run.state).collect::<Vec<_>>(), [ActionRunState::Failed, ActionRunState::Requested]);
}

// spec: delivery-card/agent-actions/a-press-reaches-an-agent-that-is-not-running
// spec: delivery-card/ActionRun/agent-takes-it
#[test]
fn a_press_reaches_a_resting_agent_and_the_run_starts_when_it_takes_it() {
    let mut s = delivered(vec![install()]);
    press(&mut s);
    assert_eq!(pending(&s), [last_run(&s).input], "the same session has the press to take");
    takes(&mut s, "turn-2");
    assert_eq!(last_run(&s).state, ActionRunState::Running);
    assert_aggregate_rules(&s);
}

// spec: delivery-card/agent-actions/a-press-reaches-an-agent-that-is-not-running
#[test]
fn a_press_brings_back_the_same_session_after_its_program_closed() {
    let mut s = delivered(vec![install()]);
    must(&mut s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 1, resumes: false, ended_work: vec![], by_alondra: false, end: None });
    press(&mut s);
    let lifecycle = replay(&"t".into(), &s.lifecycle_journal[&TaskId::from("t")]).unwrap();
    let execution = lifecycle.execution().expect("its session is kept");
    assert_eq!((execution.generation(), s.waits_for_turn(&"t".into())), (1, true), "a turn is owed to the same session");
    assert_eq!(pending(&s), [last_run(&s).input]);
    takes(&mut s, "turn-2");
    assert_eq!(last_run(&s).state, ActionRunState::Running);
    assert_aggregate_rules(&s);
}

// spec: delivery-card/agent-actions/a-press-reaches-an-agent-that-is-not-running
#[test]
fn a_press_keeps_its_agents_slot_while_other_tasks_fill_the_rest() {
    let mut s = delivered(vec![install()]);
    for n in 0..12 {
        let (id, agent) = (format!("busy-{n}"), format!("node-{n}"));
        must(&mut s, Actor::System, Command::RegisterAgent { agent_id: agent.as_str().into(), name: agent.clone(), at: 0 });
        sdk_turn(&mut s, &id, &agent);
    }
    press(&mut s);
    assert!(s.tasks[&TaskId::from("t")].owns_slot(), "the press needs no slot of the queue");
    takes(&mut s, "turn-2");
    assert_eq!(last_run(&s).state, ActionRunState::Running);
    assert_aggregate_rules(&s);
}

// spec: delivery-card/agent-actions/a-press-waits-while-the-mac-has-no-room-for-the-agent
#[test]
fn a_press_the_mac_has_no_room_for_waits_as_requested_until_the_agent_takes_it() {
    let mut s = delivered(vec![install()]);
    must(&mut s, Actor::System, Command::RecordTurnHolds { holds: [("t".into(), crate::TurnHold::Memory)].into() });
    press(&mut s);
    assert_eq!(last_run(&s).state, ActionRunState::Requested);
    must(&mut s, Actor::System, Command::RecordTurnHolds { holds: Default::default() });
    takes(&mut s, "turn-2");
    assert_eq!(last_run(&s).state, ActionRunState::Running);
}

// spec: delivery-card/agent-actions/the-agent-reports-how-the-action-ended
// spec: delivery-card/ActionRun/agent-reports-done
// spec: delivery-card/ActionRun/agent-reports-failure
#[test]
fn a_report_ends_the_run_with_its_text_and_leaves_the_delivery_to_review() {
    for (outcome, ended, text) in [
        (ActionOutcome::Done, ActionRunState::Done, "Installed. Open Quill on your iPhone"),
        (ActionOutcome::Failed, ActionRunState::Failed, "Your iPhone is locked"),
    ] {
        let mut s = running();
        let reported = report(&mut s, outcome, text);
        assert_eq!((last_run(&s).state, last_run(&s).text.as_deref()), (ended, Some(text)));
        assert_eq!((notices(&reported), state(&s)), (1, TaskState::ForYourReview));
        assert_aggregate_rules(&s);
    }
}

// spec: delivery-card/agent-actions/a-report-that-does-not-fit-is-refused
#[test]
fn a_report_that_does_not_fit_leaves_the_run_as_it_was() {
    let mut done = running();
    report(&mut done, ActionOutcome::Done, "Installed");
    let run = last_run(&done).id;
    assert_eq!(refused(&mut done, node("a"), report_of(&run, ActionOutcome::Failed, "No", COMMIT, false)).code, "action_run_settled");

    let mut withdrawn = running();
    let run = last_run(&withdrawn).id;
    report(&mut withdrawn, ActionOutcome::NeedsChange, "The build has no signing profile");
    takes(&mut withdrawn, "turn-3");
    assert_eq!(refused(&mut withdrawn, node("a"), report_of(&run, ActionOutcome::Done, "Installed", COMMIT, false)).code, "action_run_settled");

    let mut s = running();
    let run = last_run(&s).id;
    assert_eq!(refused(&mut s, node("b"), report_of(&run, ActionOutcome::Done, "Installed", COMMIT, false)).code, "action_run_unknown");
    assert_eq!(refused(&mut s, node("a"), report_of("other", ActionOutcome::Done, "Installed", COMMIT, false)).code, "action_run_unknown");
    for text in [String::new(), "x".repeat(301)] {
        assert_eq!(refused(&mut s, node("a"), report_of(&run, ActionOutcome::Failed, &text, COMMIT, false)).code, "action_text_invalid");
    }
}

// spec: delivery-card/ActionRun/agent-reports-done
// spec: delivery-card/ActionRun/agent-reports-failure
#[test]
fn a_press_no_turn_took_cannot_end_as_done_or_failed() {
    let mut s = delivered(vec![install()]);
    press(&mut s);
    let run = last_run(&s).id;
    for outcome in [ActionOutcome::Done, ActionOutcome::Failed] {
        let error = refused(&mut s, node("a"), report_of(&run, outcome, "Installed", COMMIT, false));
        assert_eq!((error.code.as_str(), last_run(&s).state), ("action_run_not_taken", ActionRunState::Requested));
    }
}

// spec: delivery-card/agent-actions/an-action-done-on-other-code-is-not-done
#[test]
fn done_on_a_worktree_that_is_not_the_delivered_commit_is_refused() {
    let mut s = running();
    let run = last_run(&s).id;
    for (head, dirty) in [("d".repeat(40), false), (COMMIT.to_owned(), true)] {
        let error = refused(&mut s, node("a"), report_of(&run, ActionOutcome::Done, "Installed", &head, dirty));
        assert_eq!(error.code, "action_changed_code");
        assert!(error.message.contains("needs_change"), "{}", error.message);
    }
    assert_eq!(last_run(&s).state, ActionRunState::Running);
}

// spec: delivery-card/ActionRun/delivery-goes-back
#[test]
fn changes_asked_or_a_newer_delivery_withdraw_a_requested_or_running_run() {
    for run_state in [ActionRunState::Requested, ActionRunState::Running] {
        for newer in [false, true] {
            let mut s = if run_state == ActionRunState::Running { running() } else { delivered(vec![install()]) };
            if run_state == ActionRunState::Requested {
                press(&mut s);
            }
            assert_eq!(last_run(&s).state, run_state);
            if newer {
                must(&mut s, node("a"), result("d2", offer(vec![install()]), true, false));
            } else {
                must(&mut s, user(), Command::SubmitFeedback { merge_failure: None, attachments: vec![], presentation_id: "d1".into(),
                    targets: vec![DeliveryTarget::Text { text: "Done".into() }], body: "Change it".into(), instruction: Instruction::Changes });
            }
            assert_eq!(last_run(&s).state, ActionRunState::Withdrawn, "{run_state:?} newer: {newer}");
            assert_aggregate_rules(&s);
        }
    }
}

// spec: delivery-card/agent-actions/an-action-that-needs-a-code-change-sends-the-work-back
// spec: delivery-card/ActionRun/delivery-goes-back
#[test]
fn needs_change_takes_the_delivery_back_and_tells_the_same_agent_why() {
    let mut s = running();
    report(&mut s, ActionOutcome::NeedsChange, "The build has no signing profile");
    assert_eq!(last_run(&s).state, ActionRunState::Withdrawn);
    assert_eq!(s.tasks[&TaskId::from("t")].final_presentation, None);
    assert_eq!(state(&s), TaskState::Running);
    let last = s.lifecycle_journal[&TaskId::from("t")].iter().filter_map(|record| match record {
        LifecycleRecord::HandedBack { text, .. } => text.clone(),
        _ => None,
    }).next_back().expect("the agent is told");
    assert!(last.contains("The build has no signing profile") && last.contains("deliver your result again"), "{last}");
    assert_eq!(s.tasks[&TaskId::from("t")].agent_id, Some("a".into()));
    assert_aggregate_rules(&s);
}

// spec: delivery-card/agent-actions/an-action-that-needs-a-code-change-sends-the-work-back
#[test]
fn needs_change_in_a_task_in_stages_owes_a_new_implementer() {
    let mut s = super::validation_tests::delivered_by_validator();
    let delivery = InteractionId::from("r1");
    s.interactions.get_mut(&delivery).unwrap().card.actions = Some(Box::new(DeliveryActions { list: vec![install()], commit: None }));
    must(&mut s, user(), press_of("r1", "install"));
    let input = pending(&s).first().expect("the validator has the press").clone();
    let generation = 3;
    must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation, facts: vec![
        RuntimeObservation::TurnStarted { turn: "turn-press".into(), input },
    ] });
    let run = last_run(&s).id;
    must(&mut s, node("c"), report_of(&run, ActionOutcome::NeedsChange, "The build has no signing profile", COMMIT, false));
    assert_eq!(last_run(&s).state, ActionRunState::Withdrawn);
    assert_eq!((state(&s), s.tasks[&TaskId::from("t")].final_presentation.clone()), (TaskState::Running, None));
    let handover = super::validation_tests::handover(&s).expect("a handover is owed");
    assert_eq!((handover.to, handover.cause), (ExecutionRole::Implementer, HandoverCause::WorkReturned));
    super::validation_tests::hand_over(&mut s, "d", 4);
    let started = s.lifecycle_journal[&TaskId::from("t")].iter().filter_map(|record| serde_json::to_string(record).ok()).collect::<Vec<_>>().join("\n");
    let received = crate::replay(&"t".into(), &s.lifecycle_journal[&TaskId::from("t")]).unwrap().pending_inputs().len();
    assert!(received > 0 && started.contains("The build has no signing profile"), "the new implementer is told what has to change");
}

// spec: delivery-card/agent-actions/the-delivery-after-a-code-change-starts-with-nothing-pressed
#[test]
fn the_delivery_after_a_code_change_has_no_run_of_its_own() {
    let mut s = running();
    report(&mut s, ActionOutcome::NeedsChange, "The build has no signing profile");
    takes(&mut s, "turn-3");
    must(&mut s, node("a"), result("d2", offer(vec![install()]), true, false));
    assert!(runs(&s).iter().all(|run| run.delivery.0 == "d1"));
    assert!(s.takes_actions(&"t".into(), &"d2".into()));
    assert_eq!(told(&s).iter().filter(|text| text.contains("pressed the button")).count(), 1);
    assert_aggregate_rules(&s);
}

// spec: delivery-card/agent-actions/an-agent-that-ends-its-turn-without-reporting-is-reminded-once
// spec: delivery-card/agent-actions/an-agent-that-never-reports-leaves-a-failure
// spec: delivery-card/ActionRun/agent-never-reports
#[test]
fn a_turn_without_a_report_reminds_once_and_then_fails_the_run() {
    let mut s = running();
    end_turn(&mut s, "turn-2");
    assert_eq!(last_run(&s).state, ActionRunState::Running);
    assert_eq!(told(&s).iter().filter(|text| text.contains("only reminder")).count(), 1);
    takes(&mut s, "turn-3");
    end_turn(&mut s, "turn-3");
    assert_eq!((last_run(&s).state, last_run(&s).text), (ActionRunState::Failed, None));
    assert_eq!(told(&s).iter().filter(|text| text.contains("only reminder")).count(), 1);
    assert_aggregate_rules(&s);
}

// spec: delivery-card/agent-actions/an-action-the-agent-left-running-in-the-background-is-still-running
#[test]
fn a_turn_that_ends_waiting_for_its_command_is_not_reminded() {
    let mut s = running();
    must(&mut s, node("a"), Command::RunCommands { task_id: "t".into(), interaction_id: "build".into(),
        commands: vec![CommandToRun { arguments: vec!["make".into(), "install".into()], time_limit_minutes: None }] });
    end_turn(&mut s, "turn-2");
    assert_eq!(last_run(&s).state, ActionRunState::Running);
    assert!(!told(&s).iter().any(|text| text.contains("only reminder")));
}

// spec: delivery-card/agent-actions/a-cut-never-repeats-an-action
#[test]
fn a_run_cut_with_its_agent_asks_it_to_check_instead_of_repeating_it() {
    let mut s = running();
    must(&mut s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 1, resumes: true, ended_work: vec![], by_alondra: false, end: None });
    let (resume, text) = s.lifecycle_journal[&TaskId::from("t")].iter().filter_map(|record| match record {
        LifecycleRecord::HostEnded { resume, text, .. } => Some((resume.clone(), text.clone())),
        _ => None,
    }).next_back().expect("the host ended");
    assert!(resume.is_some(), "a delivery with an action running is resumed");
    let text = text.expect("the resume says what to do");
    for part in [last_run(&s).id.as_str(), "Check what was already done", "do not repeat it blindly", "report_action"] {
        assert!(text.contains(part), "the message names {part}: {text}");
    }
    assert_eq!(runs(&s).len(), 1);
    assert_eq!(told(&s).iter().filter(|text| text.contains("pressed the button")).count(), 1, "the request is not sent again");
    assert_aggregate_rules(&s);
}

// spec: delivery-card/agent-actions/an-accepted-task-closes-after-its-action-ends
#[test]
fn an_accepted_task_does_not_close_while_its_action_runs() {
    let mut s = running();
    must(&mut s, node("a"), Command::RunCommands { task_id: "t".into(), interaction_id: "build".into(),
        commands: vec![CommandToRun { arguments: vec!["make".into(), "install".into()], time_limit_minutes: None }] });
    end_turn(&mut s, "turn-2");
    must(&mut s, user(), Command::AcceptDelivery { presentation_id: "d1".into(), targets: vec![DeliveryTarget::Text { text: "Done".into() }] });
    assert_eq!(last_run(&s).state, ActionRunState::Running);
    assert_eq!(s.tasks[&TaskId::from("t")].wrap_up.asked_at, None);
    report(&mut s, ActionOutcome::Done, "Installed");
    assert!(s.tasks[&TaskId::from("t")].wrap_up.asked_at.is_some());
}

// spec: delivery-card/agent-actions/a-button-of-a-delivery-that-is-gone-does-nothing
#[test]
fn a_press_on_a_delivery_that_is_gone_creates_no_run() {
    let mut accepted = delivered(vec![install()]);
    must(&mut accepted, user(), Command::AcceptDelivery { presentation_id: "d1".into(), targets: vec![DeliveryTarget::Text { text: "Done".into() }] });
    let mut sent_back = delivered(vec![install()]);
    must(&mut sent_back, user(), Command::SubmitFeedback { merge_failure: None, attachments: vec![], presentation_id: "d1".into(),
        targets: vec![DeliveryTarget::Text { text: "Done".into() }], body: "Change it".into(), instruction: Instruction::Changes });
    let mut replaced = delivered(vec![install()]);
    must(&mut replaced, node("a"), result("d2", offer(vec![install()]), true, false));
    for s in [&mut accepted, &mut sent_back, &mut replaced] {
        assert_eq!(refused(s, user(), press_of("d1", "install")).code, "delivery_not_open");
        assert!(runs(s).is_empty());
    }
}

// spec: delivery-card/ActionRun/task-is-cancelled
#[test]
fn cancelling_the_task_withdraws_its_run_requested_or_running() {
    let mut requested = delivered(vec![install()]);
    press(&mut requested);
    assert_eq!(last_run(&requested).state, ActionRunState::Requested);
    for mut s in [requested, running()] {
        must(&mut s, user(), Command::CancelTask { task_id: "t".into(), reason: None });
        assert_eq!(last_run(&s).state, ActionRunState::Withdrawn);
    }
}
