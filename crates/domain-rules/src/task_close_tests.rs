//! The task close, the rules suite of the component `task-close`: a task whose work is merged
//! ends by itself, and what the component's rules may reach.
use super::lifecycle_tests::{assert_aggregate_rules, exec, must, node, sdk_turn, task, user, world};
use super::*;
use std::collections::BTreeSet;
use crate::close_problem::{CloseProblem, CloseStop, MERGED_CLOSE, MERGED_RESUME, MergedUnproven};

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

fn the(s: &DomainState) -> Task {
    s.tasks[&TaskId::from("t")].clone()
}

fn register(s: &mut DomainState, pr: &str, repository: &str, number: u64) {
    must(s, node("a"), Command::RegisterPr { task_id: "t".into(), pr_id: pr.into(), host: "github.com".into(), repository: repository.into(), number,
        head: HEAD.into(), base: "main".into(), branch: None, allowed_methods: vec![MergeMethod::Squash], worktree: None });
}

fn observe(s: &mut DomainState, pr: &str, state: PrState) -> CommandOutcome {
    must(s, Actor::System, Command::ObservePrState { pr_id: pr.into(), head: HEAD.into(), base: "main".into(), state,
        merged_head: (state == PrState::Merged).then(|| HEAD.into()) })
}

fn end_turn(s: &mut DomainState) {
    must(s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-1".into(), failure: None, failed: None });
}

/// Task `t` of the SDK node `a`, in a turn, with `example/repo#7` open.
fn running() -> DomainState {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    register(&mut s, "pr", "example/repo", 7);
    s
}

fn pause(s: &mut DomainState, reason: PauseReason) {
    must(s, Actor::System, Command::MoveNode { agent_id: "a".into(), event: NodeEvent::Paused {
        pause: Pause { reason, since: 1, cut: None, turn_since: None, cleanup: PauseCleanup::Done, released: false } } });
}

fn paused() -> DomainState {
    let mut s = running();
    pause(&mut s, PauseReason::ByUser);
    end_turn(&mut s);
    s
}

fn waiting_for_task() -> DomainState {
    let mut s = running();
    task(&mut s, "u", None);
    must(&mut s, node("a"), Command::WaitForTasks { task_id: "t".into(), tasks: ["u".into()].into() });
    end_turn(&mut s);
    s
}

fn waiting_for_the_user() -> DomainState {
    let mut s = running();
    must(&mut s, node("a"), Command::AskQuestion { attachments: vec![], interaction_id: "q".into(), scope: Scope::Task { task_id: "t".into() },
        recipient: Recipient::User, body: "Which one?".into(), blocking: true,
        options: vec![QuestionOption { id: "a".into(), label: "A".into(), description: Some("Takes A".into()) },
            QuestionOption { id: "b".into(), label: "B".into(), description: Some("Takes B".into()) }],
        card: CardSpec::new(CardKind::Decide, "Choose one").why("The work needs it") });
    end_turn(&mut s);
    s
}

fn queued_without_agent() -> DomainState {
    let mut s = running();
    end_turn(&mut s);
    must(&mut s, Actor::System, Command::ReleaseTask { task_id: "t".into(), reason: "closed".into(), relaunch: Relaunch::ByItself, cwd: None });
    s
}

fn open_cards(s: &DomainState) -> Vec<&Interaction> {
    s.interactions.values().filter(|i| !i.withdrawn && matches!(&i.scope, Scope::Task { task_id } if task_id.0 == "t")
        && matches!(i.payload, InteractionPayload::Question { answer: None, .. } | InteractionPayload::ActionRequest { answer: None, .. })).collect()
}

fn ended_by_merge(s: &DomainState) -> bool {
    the(s).ending == Some(TaskEnding::Completing) || the(s).state == TaskState::Done
}

fn merged_ends(s: &DomainState) -> usize {
    s.lifecycle_journal[&TaskId::from("t")].iter().filter(|record| matches!(record, LifecycleRecord::WorkMerged { .. })).count()
}

// spec: task-close/merged-work/waiting-task-ends
#[test]
fn a_paused_or_waiting_task_ends_when_its_last_pull_request_is_merged() {
    let by_alondra = || { let mut s = running(); pause(&mut s, PauseReason::Memory); end_turn(&mut s); s };
    for (case, mut s) in [("paused by the user", paused()), ("paused for memory", by_alondra()), ("waiting for a task", waiting_for_task()),
        ("waiting for the user", waiting_for_the_user()), ("queued", queued_without_agent())] {
        observe(&mut s, "pr", PrState::Merged);
        assert!(ended_by_merge(&s), "{case}: {:?}", the(&s).state);
        assert_eq!(the(&s).wrap_up.work_merged, ["example/repo#7"], "{case}");
        assert!(open_cards(&s).is_empty(), "{case}: {:?}", open_cards(&s));
        assert_aggregate_rules(&s);
        let t = the(&s);
        if t.wrap_up.node.is_none() && t.agent_id.is_some() && t.state != TaskState::Done {
            must(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: Some("a".into()) });
        } else if t.state != TaskState::Done {
            must(&mut s, Actor::System, Command::RecordTaskCleanup { task_id: "t".into() });
        }
        assert_eq!(the(&s).state, TaskState::Done, "{case}");
        assert_aggregate_rules(&s);
    }
}

// spec: task-close/merged-work/a-paused-task-that-had-presented-its-final-result-ends-too
#[test]
fn a_paused_task_that_had_presented_its_final_result_ends_when_its_pull_request_is_merged() {
    let mut s = running();
    let targets = vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: HEAD.into() }];
    must(&mut s, node("a"), Command::PresentResult {
        attachments: vec![], task_id: "t".into(), interaction_id: "r".into(), body: "Done".into(), is_final: true, nothing_to_review: false,
        card: CardSpec::delivery("Review it", &targets, true), targets, checklist: vec![],
    });
    end_turn(&mut s);
    pause(&mut s, PauseReason::ByUser);
    assert!(s.node_pause(&"a".into()).is_some(), "paused with its result presented");
    observe(&mut s, "pr", PrState::Merged);
    assert!(s.in_cleanup(&the(&s)) && s.cleanup_held_by_alondra(&the(&s)), "its node is closed without waiting for the end of the pause");
    must(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: Some("a".into()) });
    assert_eq!(the(&s).state, TaskState::Done);
    assert_eq!(the(&s).final_presentation, Some("r".into()));
    assert!(open_cards(&s).is_empty(), "{:?}", open_cards(&s));
    assert_aggregate_rules(&s);
}

// spec: task-close/merged-work/waits-for-the-last-pull-request
// spec: task-close/merged-work/waits-for-the-last-pull-request-2
#[test]
fn a_task_with_several_pull_requests_ends_only_when_none_is_open() {
    let mut s = running();
    register(&mut s, "other", "example/other", 3);
    pause(&mut s, PauseReason::ByUser);
    end_turn(&mut s);
    observe(&mut s, "pr", PrState::Merged);
    assert!(!ended_by_merge(&s));
    assert!(s.node_pause(&"a".into()).is_some(), "still paused");
    observe(&mut s, "other", PrState::Closed);
    assert!(ended_by_merge(&s));
}

// spec: task-close/merged-work/nothing-merged-stays
#[test]
fn a_task_whose_pull_requests_were_all_closed_does_not_end() {
    let mut s = paused();
    observe(&mut s, "pr", PrState::Closed);
    assert!(!ended_by_merge(&s));
    assert!(s.node_pause(&"a".into()).is_some());
}

// spec: task-close/merged-work/unanswered-message-keeps-it
#[test]
fn a_task_with_a_message_of_the_user_still_unanswered_does_not_end() {
    let mut s = paused();
    must(&mut s, Actor::System, Command::TellNode { task_id: "t".into(), text: "Rename the button too".into(), from_user: true, answers: None });
    assert!(!the(&s).pending_user_inputs.is_empty());
    let cards: BTreeSet<InteractionId> = s.interactions.keys().cloned().collect();
    observe(&mut s, "pr", PrState::Merged);
    must(&mut s, Actor::System, Command::ReviewWaits);
    assert!(!ended_by_merge(&s));
    assert!(s.node_pause(&"a".into()).is_some(), "it stays paused");
    assert_eq!(s.interactions.keys().cloned().collect::<BTreeSet<_>>(), cards, "no card is raised");
}

// spec: task-close/merged-work/running-turn-gets-the-notice
#[test]
fn a_task_whose_agent_is_in_a_turn_is_only_told() {
    let mut s = running();
    let outcome = observe(&mut s, "pr", PrState::Merged);
    assert_eq!(the(&s).state, TaskState::Running);
    assert!(outcome.effects.iter().any(|effect| matches!(effect, DomainEffect::NotifyAgent { message, .. } if message.contains("#7 is merged"))));
}

// spec: task-close/merged-work/post-merge-work-keeps-it
#[test]
fn a_task_that_declared_work_after_the_merge_keeps_waiting() {
    let mut s = running();
    task(&mut s, "u", None);
    must(&mut s, node("a"), Command::DeclarePostMergeWork { task_id: "t".into(), reason: Some("publish".into()), waits_for: vec![] });
    observe(&mut s, "pr", PrState::Merged);
    must(&mut s, node("a"), Command::DeclarePostMergeWork { task_id: "t".into(), reason: Some("publish".into()), waits_for: vec![WaitTarget::Task { task_id: "u".into() }] });
    end_turn(&mut s);
    observe(&mut s, "pr", PrState::Merged);
    must(&mut s, Actor::System, Command::ReviewWaits);
    assert!(!ended_by_merge(&s));
    assert_eq!(the(&s).state, TaskState::WaitingDependency);
    assert!(!s.interactions.values().any(|i| i.system_card == Some(SystemCard::MergedUnproven)));
}

/// `paused`, whose approved plan has points 2 and 3 with no evidence.
pub(super) fn unproven() -> DomainState {
    let mut s = running();
    let body = "# Release\n\nThe work below changes what happens today.\n\nThe user asked for it.\n\nNothing else changes.\n\n- [ ] Publish it\n";
    let card = CardSpec::new(CardKind::Review, "Review the plan").content(ContentKind::Plan, body);
    must(&mut s, Actor::System, Command::RecordDecisionRequest { task_id: "t".into(), generation: 1, epoch: 7, hold: Hold::Plan, tool: Some("plan".into()),
        input: serde_json::json!({}), mcp_server: None, prompt: DecisionPrompt::Card { body: body.into(), options: Hold::Plan.options_offering(false), card: card.into() } });
    super::spec_tests::answer(&mut s, decision_card_id(&"t".into(), 1, 7), Hold::APPROVE, None).unwrap();
    must(&mut s, Actor::System, Command::RecordDecisionSettled { task_id: "t".into(), generation: 1, epoch: 7 });
    s.checklists.get_mut(&"t".into()).expect("the approved plan has a checklist").items =
        ["2", "3"].map(|id| ChecklistItem { id: id.into(), text: format!("Point {id}") }).to_vec();
    pause(&mut s, PauseReason::ByUser);
    end_turn(&mut s);
    observe(&mut s, "pr", PrState::Merged);
    s
}

fn unproven_cards(s: &DomainState) -> Vec<&Interaction> {
    s.interactions.values().filter(|i| i.system_card == Some(SystemCard::MergedUnproven)).collect()
}

// spec: task-close/merged-work/unproven-checklist-asks
#[test]
fn a_task_with_unproven_points_asks_the_user_once() {
    let mut s = unproven();
    observe(&mut s, "pr", PrState::Merged);
    must(&mut s, Actor::System, Command::ReviewWaits);
    assert!(!ended_by_merge(&s));
    let cards = unproven_cards(&s);
    assert_eq!(cards.len(), 1);
    let card = MergedUnproven::from_body(&cards[0].body).unwrap();
    assert_eq!(card.points, ["2", "3"]);
    assert!(card.text(alondra_core::text::Lang::En).1.contains("points 2 and 3"));
    assert_eq!(card.options().iter().map(|option| option.label.clone()).collect::<Vec<_>>(), ["Close the task", "Resume the task"]);
}

// spec: task-close/merged-work/unproven-checklist-answers
#[test]
fn the_answer_to_the_unproven_card_closes_or_resumes() {
    for answer in [MERGED_CLOSE, MERGED_RESUME] {
        let mut s = unproven();
        let card = unproven_cards(&s)[0].id.clone();
        let outcome = must(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card, option_id: answer.into(), inputs: Default::default() });
        if answer == MERGED_CLOSE {
            assert!(ended_by_merge(&s));
            must(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: Some("a".into()) });
            assert_eq!(the(&s).state, TaskState::Done);
        } else {
            assert!(!ended_by_merge(&s));
            assert!(s.node_pause(&"a".into()).is_none(), "resumed");
            assert!(outcome.effects.iter().any(|effect| matches!(effect, DomainEffect::NotifyAgent { message, .. } if message.contains("#7 is merged"))));
        }
        assert_aggregate_rules(&s);
    }
}

fn open_unproven(s: &DomainState) -> Vec<InteractionId> {
    unproven_cards(s).into_iter().filter(|i| !i.withdrawn).map(|i| i.id.clone()).collect()
}

#[test]
fn the_unproven_card_leaves_while_the_task_works_again_and_is_asked_again_once_parked() {
    let mut s = unproven();
    let first = open_unproven(&s);
    let pause = s.held_pause(&"t".into()).expect("paused by the user");
    must(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: pause, option_id: "resume".into(), inputs: Default::default() });
    register(&mut s, "next", "example/repo", 8);
    assert!(open_unproven(&s).is_empty(), "another pull request is open");
    assert!(exec(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: first[0].clone(), option_id: MERGED_CLOSE.into(), inputs: Default::default() }).is_err());
    assert!(!ended_by_merge(&s));
    self::pause(&mut s, PauseReason::ByUser);
    observe(&mut s, "next", PrState::Merged);
    let again = open_unproven(&s);
    assert_eq!(again.len(), 1);
    assert_ne!(again, first);
    assert_aggregate_rules(&s);
}

#[test]
fn the_unproven_card_leaves_when_the_user_writes_to_the_task() {
    let mut s = unproven();
    crate::rules::awaits_answer_to_user(&mut s, &"t".into(), "message".into());
    must(&mut s, Actor::System, Command::ReviewWaits);
    assert!(open_unproven(&s).is_empty());
    s.tasks.get_mut(&TaskId::from("t")).unwrap().pending_user_inputs.clear();
    must(&mut s, Actor::System, Command::ReviewWaits);
    assert_eq!(open_unproven(&s).len(), 1, "parked and merged again");
}

// spec: task-close/merged-work/stored-task-ends-at-start
#[test]
fn a_stored_task_ends_when_the_daemon_starts() {
    let mut s = paused();
    let pr = s.pull_requests.get_mut(&PrId::from("pr")).unwrap();
    pr.state = PrState::Merged;
    pr.merged_head = Some(HEAD.into());
    assert_eq!(s.merged_work_candidates(), [TaskId::from("t")]);
    must(&mut s, Actor::System, Command::ReviewWaits);
    assert!(ended_by_merge(&s));
    assert_eq!(the(&s).wrap_up.work_merged, ["example/repo#7"]);
}

// spec: task-close/merged-work/merge-observed-twice
#[test]
fn a_merge_observed_twice_ends_the_task_once() {
    let mut s = paused();
    observe(&mut s, "pr", PrState::Merged);
    let again = || Command::ObservePrState { pr_id: "pr".into(), head: HEAD.into(), base: "main".into(), state: PrState::Merged, merged_head: Some(HEAD.into()) };
    let _ = exec(&mut s, Actor::System, again());
    must(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: Some("a".into()) });
    let _ = exec(&mut s, Actor::System, again());
    assert_eq!(the(&s).state, TaskState::Done);
    assert_eq!(merged_ends(&s), 1);
    assert_aggregate_rules(&s);
}

// spec: task-close/merged-work/no-work-no-end
#[test]
fn a_task_with_no_pull_request_does_not_end() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    pause(&mut s, PauseReason::ByUser);
    end_turn(&mut s);
    assert!(s.merged_work_candidates().is_empty());
    assert!(exec(&mut s, Actor::System, Command::ReviewWaits).is_err() || !ended_by_merge(&s));
    assert!(!ended_by_merge(&s));
}

// spec: task-close/worktree-removal/leave-option-says-what-it-keeps
#[test]
fn the_close_card_says_the_worktrees_are_not_kept() {
    for cancelled in [false, true] {
        let card = CloseProblem { title: "Release".into(), cancelled, stop: CloseStop::Error, detail: String::new() };
        let leave = card.options().0.into_iter().find(|option| option.id == "leave").unwrap();
        let description = leave.description.unwrap();
        assert!(description.contains("session stays open") && description.contains("worktrees are removed"), "{description}");
    }
}

// spec: task-close/boundary/rules-reach-nothing-outside
#[test]
fn the_domain_files_of_the_component_never_reach_outside() {
    let sources = [
        ("crates/domain-rules/src/rules.rs", include_str!("rules.rs")),
        ("crates/domain-rules/src/rules/close_rules.rs", include_str!("rules/close_rules.rs")),
        ("crates/domain-rules/src/rules/transition.rs", include_str!("rules/transition.rs")),
        ("crates/domain-rules/src/rules/merged_work.rs", include_str!("rules/merged_work.rs")),
        ("crates/domain-model/src/lifecycle.rs", include_str!("../../domain-model/src/lifecycle.rs")),
        ("crates/domain-model/src/checks.rs", include_str!("../../domain-model/src/checks.rs")),
        ("crates/domain-model/src/close_problem.rs", include_str!("../../domain-model/src/close_problem.rs")),
        ("crates/domain-model/src/discard_worktrees.rs", include_str!("../../domain-model/src/discard_worktrees.rs")),
        ("crates/domain-rules/src/task_close_tests.rs", include_str!("task_close_tests.rs")),
        ("crates/domain-rules/src/worktree_close_tests.rs", include_str!("worktree_close_tests.rs")),
        ("crates/domain-model/src/crash_report.rs", include_str!("../../domain-model/src/crash_report.rs")),
        ("crates/domain-rules/src/open_pr_close_tests.rs", include_str!("open_pr_close_tests.rs")),
    ];
    let outside = [["std::", "fs"], ["std::", "process"], ["std::", "net"], ["std::", "thread"], ["std::", "env"],
        ["System", "Time"], ["Inst", "ant"], ["now_", "millis"], ["ran", "dom"]].map(|halves| halves.concat());
    for (path, source) in sources {
        let code = source.split("#[cfg(test)]\nmod tests").next().unwrap();
        for reached in &outside {
            assert!(!code.contains(reached.as_str()), "{path} uses {reached}");
        }
    }
}

/// Task `t` of the SDK node `a` that presented its final result while a command it started in the
/// background runs, and whose turn ended with that command still running.
fn delivered_with_a_command_running(post_merge: bool) -> DomainState {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation: 1, facts: vec![
        RuntimeObservation::WorkStarted { turn: "turn-1".into(), work: "tests".into() },
    ] });
    if post_merge {
        must(&mut s, node("a"), Command::DeclarePostMergeWork { task_id: "t".into(), reason: Some("Publish the release".into()), waits_for: vec![] });
    }
    must(&mut s, node("a"), Command::PresentResult {
        attachments: vec![], task_id: "t".into(), interaction_id: "r".into(), body: "Done".into(), is_final: true, nothing_to_review: false,
        targets: vec![DeliveryTarget::Text { text: "Done".into() }], checklist: vec![], card: CardSpec::delivery("Review it", &[], true),
    });
    end_turn(&mut s);
    must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation: 1, facts: vec![
        RuntimeObservation::WorkEnded { work: "tests".into(), continuation: "tests-ended".into() },
    ] });
    s
}

fn next_step(s: &DomainState) -> (alondra_domain::Party, alondra_domain::Owed) {
    let obligation = s.lifecycle_of(&"t".into()).unwrap().obligation().expect("a live task owes a next step");
    (obligation.party, obligation.owed)
}

// spec: task-close/delivery-leftovers/no-turn-after-final-delivery
#[test]
fn work_that_ended_after_the_final_result_owes_the_user_and_wakes_no_node() {
    let s = delivered_with_a_command_running(false);
    assert_eq!(next_step(&s), (alondra_domain::Party::User, alondra_domain::Owed::User));
    assert!(s.host_releasable(&"t".into()), "nothing the node left running keeps its host");
}

// spec: task-close/delivery-leftovers/post-merge-work-keeps-running
#[test]
fn work_declared_for_after_the_merge_still_wakes_its_node_when_it_ends() {
    let s = delivered_with_a_command_running(true);
    assert_eq!(next_step(&s), (alondra_domain::Party::Alondra, alondra_domain::Owed::Wake));
    assert!(!s.lifecycle_of(&"t".into()).unwrap().leaves_work_running());
}

// spec: task-close/delivery-leftovers/sent-back-after-stop
#[test]
fn what_a_node_runs_for_changes_asked_after_its_result_is_not_a_leftover() {
    let mut s = delivered_with_a_command_running(false);
    must(&mut s, Actor::System, Command::TellNode { task_id: "t".into(), text: "Rename the column".into(), from_user: true, answers: None });
    let input = s.lifecycle_of(&"t".into()).unwrap().pending_inputs().first().map(|input| input.as_str().to_owned()).expect("the request waits for the node");
    must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation: 1, facts: vec![
        RuntimeObservation::TurnStarted { turn: "turn-2".into(), input },
        RuntimeObservation::WorkStarted { turn: "turn-2".into(), work: "snapshots".into() },
    ] });
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-2".into(), failure: None, failed: None });
    assert!(!s.lifecycle_of(&"t".into()).unwrap().leaves_work_running(), "the command runs for the changes");
    assert!(!s.host_releasable(&"t".into()), "the node keeps its host while it works");
}

// spec: task-close/idle-worktree-release/end-after-idle-release
#[test]
fn a_worktree_released_while_its_task_waits_ends_removed_with_the_task_and_comes_back_when_recorded_again() {
    let path = "/repo/.claude/worktrees/t";
    let release = |end| Command::ReleaseTaskWorktree { task_id: "t".into(), path: path.into(), end };
    let record = Command::RecordTaskWorktree { task_id: "t".into(), path: path.into(), origin: WorktreeOrigin::Task, branch: Some("worktree-t".into()) };
    let mut s = paused();
    must(&mut s, Actor::System, record.clone());
    must(&mut s, Actor::System, release(WorktreeEnd::ReleasedWhileIdle));
    assert_eq!(the(&s).worktrees[path].end, Some(WorktreeEnd::ReleasedWhileIdle));
    assert_eq!(the(&s).open_worktrees().count(), 0, "a released worktree is not open");
    must(&mut s, Actor::System, record);
    assert_eq!(the(&s).worktrees[path].end, None, "made again, it is the task's again");
    must(&mut s, Actor::System, release(WorktreeEnd::ReleasedWhileIdle));
    must(&mut s, user(), Command::CancelTask { task_id: "t".into(), reason: None });
    must(&mut s, Actor::System, release(WorktreeEnd::Removed));
    assert_eq!(the(&s).worktrees[path].end, Some(WorktreeEnd::Removed));
}

// spec: task-close/orphan-worktrees/locked-by-another-lets-the-task-end
#[test]
fn a_worktree_is_left_locked_only_by_a_task_that_ends_and_every_later_release_settles_it() {
    let path = "/repo/.claude/worktrees/t";
    let release = |end| Command::ReleaseTaskWorktree { task_id: "t".into(), path: path.into(), end };
    let mut s = paused();
    must(&mut s, Actor::System, Command::RecordTaskWorktree { task_id: "t".into(), path: path.into(), origin: WorktreeOrigin::Task, branch: None });
    assert_eq!(exec(&mut s, Actor::System, release(WorktreeEnd::LeftLocked)).unwrap_err().code, "conflict", "the task goes on");
    must(&mut s, user(), Command::CancelTask { task_id: "t".into(), reason: None });
    must(&mut s, Actor::System, release(WorktreeEnd::LeftLocked));
    assert_eq!(the(&s).open_worktrees().count(), 0, "nothing keeps the task from ending");
    assert_eq!(exec(&mut s, Actor::System, release(WorktreeEnd::ReleasedWhileIdle)).unwrap_err().code, "conflict");
    for end in [WorktreeEnd::LeftLocked, WorktreeEnd::Removed, WorktreeEnd::KeptByUser, WorktreeEnd::UsersOwn] {
        let mut settled = s.clone();
        must(&mut settled, Actor::System, release(end));
        assert_eq!(the(&settled).worktrees[path].end, Some(end));
    }
    must(&mut s, Actor::System, release(WorktreeEnd::Removed));
    assert_eq!(exec(&mut s, Actor::System, release(WorktreeEnd::LeftLocked)).unwrap_err().code, "conflict", "a removed worktree stays removed");
}

#[test]
fn a_worktree_of_a_task_that_ends_is_never_released_while_idle() {
    let path = "/repo/.claude/worktrees/t";
    let mut s = paused();
    must(&mut s, Actor::System, Command::RecordTaskWorktree { task_id: "t".into(), path: path.into(), origin: WorktreeOrigin::Task, branch: None });
    must(&mut s, user(), Command::CancelTask { task_id: "t".into(), reason: None });
    let refused = exec(&mut s, Actor::System, Command::ReleaseTaskWorktree { task_id: "t".into(), path: path.into(), end: WorktreeEnd::ReleasedWhileIdle });
    assert_eq!(refused.unwrap_err().code, "conflict");
    assert_eq!(the(&s).worktrees[path].end, None);
}

/// The failure the "Send crash report" button of `t` offers a report of, if it shows.
fn crash_report(s: &DomainState) -> Option<ReportedFailure> {
    let task = TaskId::from("t");
    s.report_failure_action(&task).enabled.then(|| s.task_failure(&task)).flatten()
}

fn cancel(s: &mut DomainState) {
    must(s, user(), Command::CancelTask { task_id: "t".into(), reason: None });
}

fn end_host(s: &mut DomainState) {
    must(s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 1, resumes: false, ended_work: vec![], by_alondra: false, end: None });
}

// spec: task-close/cancelled-task/open-turn-not-taken-over
#[test]
fn a_task_cancelled_in_an_open_turn_is_never_taken_over() {
    let mut s = running();
    cancel(&mut s);
    assert!(!the(&s).state.terminal(), "its node still has to close");

    let journal = s.lifecycle_journal.clone();
    let refused = exec(&mut s, Actor::System, Command::RecordRuntimeFacts {
        task_id: "t".into(), generation: 1, facts: vec![RuntimeObservation::TakenOver],
    }).unwrap_err();
    assert_eq!(refused.code, CLOSING);
    assert_eq!(s.lifecycle_journal, journal);
}

// spec: task-close/cancelled-task/no-report-for-the-cancel
#[test]
fn the_end_of_the_host_a_cancel_stops_offers_no_crash_report() {
    let mut s = running();
    cancel(&mut s);
    end_host(&mut s);
    assert_eq!(crash_report(&s), None);
}

// spec: task-close/cancelled-task/earlier-failure-still-reported
#[test]
fn a_failure_from_before_the_cancel_is_still_offered() {
    let mut s = running();
    end_host(&mut s);
    assert_eq!(crash_report(&s), Some(ReportedFailure::SessionEnded));
    cancel(&mut s);
    assert_eq!(crash_report(&s), Some(ReportedFailure::SessionEnded));
}

// spec: task-close/cancelled-task/reopened-task-reports-again
#[test]
fn a_cancelled_task_opened_again_offers_the_report_of_its_next_failure() {
    let mut s = running();
    let task = TaskId::from("t");
    cancel(&mut s);
    end_host(&mut s);
    must(&mut s, Actor::System, Command::RecordNodeEnd { task_id: task.clone(), end: NodeEnd::Closed, agent_id: Some("a".into()) });
    must(&mut s, user(), Command::ReopenTask { task_id: task.clone() });
    assert_eq!(crash_report(&s), None, "nothing failed since it was opened again");

    must(&mut s, Actor::System, Command::RegisterAgent { agent_id: "fresh".into(), name: "Fresh".into(), at: 1 });
    must(&mut s, Actor::System, Command::AdmitExecution { provider: Default::default(), task_id: task.clone(), agent_id: "fresh".into(),
        conversation: "after-reopening".into(), instance: "after-reopening".into(), host: "sdk-host".into(), model: None, account: None, leaves_limit: None });
    let generation = s.lifecycle_of(&task).unwrap().execution().unwrap().generation();
    must(&mut s, Actor::System, Command::RecordHostEnded { task_id: task, generation, resumes: false, ended_work: vec![], by_alondra: false, end: None });
    assert_eq!(crash_report(&s), Some(ReportedFailure::SessionEnded));
}
