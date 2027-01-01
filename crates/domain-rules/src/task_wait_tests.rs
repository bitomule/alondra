//! A task waits for another only through the domain: a dependency the orchestrator sets, or a wait
//! its node declares with wait_for_tasks. Whatever ends that wait, the node of a started task is
//! told in the same step; a cancelled task never stays as a wait of a started task; and a turn that
//! ended waiting for what nothing can end any more is an empty turn.
//! On 3 December a node validating the specs of a pull request slept two and a half days: the task
//! it waited for, both as a dependency and with wait_for_tasks, was cancelled, and nothing reached it.
use super::lifecycle_tests::{assert_aggregate_rules, last, must, node, rewoken, sdk_turn, task, user, world};
use super::*;
use std::collections::BTreeSet;

fn orchestrator() -> Actor {
    Actor::Orchestrator { generation: 0 }
}
fn ids(ids: &[&str]) -> BTreeSet<TaskId> {
    ids.iter().map(|id| TaskId::from(*id)).collect()
}
fn t(s: &DomainState) -> &Task {
    &s.tasks[&TaskId::from("t")]
}
/// An open task `id` titled `title`, run by `agent` when it has one.
fn titled(s: &mut DomainState, id: &str, title: &str, agent: Option<&str>, continues: Option<&str>) {
    must(s, orchestrator(), Command::CreateTask { priority: Default::default(),
        task_id: id.into(), request_id: "r".into(), title: title.into(), agent_id: agent.map(Into::into), review_prs: false,
        dependencies: BTreeSet::new(), stack: None, launch: Some(LaunchPlan::new("node", "/tmp")), plan_items: None,
        continues: continues.map(Into::into),
    });
    if let Some(agent) = agent {
        must(s, node(agent), Command::StartTask { task_id: id.into() });
    }
}
fn depend(s: &mut DomainState, on: &[&str], reason: Option<&str>) -> CommandOutcome {
    must(s, orchestrator(), Command::SetDependencies { task_id: "t".into(), dependencies: ids(on), stack: None, reason: reason.map(Into::into) })
}
fn declare(s: &mut DomainState, on: &[&str]) {
    must(s, node("a"), Command::WaitForTasks { task_id: "t".into(), tasks: ids(on) });
}
fn end_turn(s: &mut DomainState, turn: &str) -> CommandOutcome {
    must(s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: turn.into(), failure: None, failed: None })
}
/// What the node of "t" is told by `outcome`.
fn told(outcome: &CommandOutcome) -> Vec<String> {
    outcome.effects.iter().filter_map(|effect| match effect {
        DomainEffect::NotifyAgent { agent_id, message, .. } if agent_id.0 == "a" => Some(message.clone()),
        _ => None,
    }).collect()
}
/// The one message the node of "t" is told by `outcome`.
fn the_message(outcome: &CommandOutcome) -> String {
    let told = told(outcome);
    assert_eq!(told.len(), 1, "the node is told once: {told:?}");
    told[0].clone()
}
fn has_line(message: &str, line: &str) -> bool {
    message.lines().any(|l| l == line)
}
/// `id`, run by `agent`, delivers `result` and ends: what the node of "t" is told meanwhile.
fn finish(s: &mut DomainState, id: &str, agent: &str, result: &str) -> Vec<String> {
    let targets = vec![DeliveryTarget::Text { text: result.into() }];
    let presentation = format!("final-{id}");
    let mut messages = vec![];
    let mut run = |s: &mut DomainState, actor: Actor, command: Command| messages.extend(told(&must(s, actor, command)));
    run(s, node(agent), Command::PresentResult {
        attachments: vec![], task_id: id.into(), interaction_id: presentation.as_str().into(), body: result.into(), is_final: true,
        nothing_to_review: false, targets: targets.clone(), checklist: vec![], card: CardSpec::delivery("Review the result", &[], true),
    });
    run(s, user(), Command::AcceptDelivery { presentation_id: presentation.as_str().into(), targets });
    run(s, node(agent), Command::ConfirmCleanup { task_id: id.into(), discard: vec![], not_done: vec![] });
    run(s, Actor::System, Command::RecordNodeEnd { task_id: id.into(), end: NodeEnd::Closed, agent_id: Some(agent.into()) });
    assert_eq!(s.tasks[&TaskId::from(id)].state, TaskState::Done);
    messages
}
/// The started task "t", whose node's turn ended waiting for "b", titled "Fix B": a dependency
/// when `dependency`, and a wait its node declared when `declared`.
fn waiting_for_fix_b(dependency: bool, declared: bool) -> DomainState {
    let mut s = world();
    titled(&mut s, "b", "Fix B", None, None);
    sdk_turn(&mut s, "t", "a");
    if declared {
        declare(&mut s, &["b"]);
    } else if dependency {
        depend(&mut s, &["b"], None);
    }
    end_turn(&mut s, "turn-1");
    assert_eq!(t(&s).state, TaskState::WaitingDependency);
    assert_eq!(lifecycle(&s).awaits(), Some(&alondra_domain::Await::Tasks(alondra_domain::Several::new(ids(&["b"])).unwrap())));
    s
}
fn lifecycle(s: &DomainState) -> alondra_domain::TaskLifecycle {
    replay(&"t".into(), &s.lifecycle_journal[&TaskId::from("t")]).unwrap()
}
/// No wake follows what the node was told: the next command leaves its turn as it ended.
fn not_woken(s: &mut DomainState) {
    let review = must(s, Actor::System, Command::ReviewWaits);
    assert!(told(&review).is_empty(), "the node is told nothing more");
    assert!(!matches!(last(s, "t"), LifecycleRecord::AwaitEnded { .. }), "no wake: {:?}", last(s, "t"));
    assert_aggregate_rules(s);
}
/// The state as an older version stored it, `edit`ed, read again by a daemon that starts.
fn stored(s: &DomainState, edit: impl FnOnce(&mut Task)) -> DomainState {
    let mut loaded: DomainState = serde_json::from_slice(&serde_json::to_vec(s).unwrap()).unwrap();
    edit(loaded.tasks.get_mut(&TaskId::from("t")).unwrap());
    loaded.derive_loaded_states();
    loaded
}
/// What the node is woken with after a turn that waited for what nothing can end any more.
fn woken_with(s: &DomainState) -> String {
    let LifecycleRecord::AwaitEnded { wake: Some(_), text: Some(text), .. } = last(s, "t") else { panic!("woken: {:?}", last(s, "t")) };
    text
}

// spec: task-waits/task-wait/cancelled-dependency-removed
#[test]
fn a_cancelled_task_is_taken_out_of_the_waits_of_a_started_task_and_its_node_is_told() {
    let mut s = waiting_for_fix_b(true, true);
    let cancelled = must(&mut s, orchestrator(), Command::CancelTask { task_id: "b".into(), reason: Some("Replaced by a smaller fix".into()) });
    assert!(!t(&s).dependencies.contains(&TaskId::from("b")));
    let message = the_message(&cancelled);
    assert_eq!(message.lines().next(), Some("What you were waiting for is over: “Fix B”."), "{message}");
    assert!(has_line(&message, "### “Fix B”"), "{message}");
    assert!(has_line(&message, "It was cancelled: Replaced by a smaller fix. Nothing of it landed."), "{message}");
    assert!(message.contains("Alondra took it out of what your task waits for: go on without it, or ask the orchestrator for what replaces it."), "{message}");
    assert_eq!(t(&s).state, TaskState::Running);
    assert_eq!(s.replanned_for(t(&s)), None, "the orchestrator has nothing to re-plan");
    not_woken(&mut s);
}

// spec: task-waits/task-wait/cancelled-without-reason
#[test]
fn a_task_cancelled_with_no_reason_says_so() {
    let mut s = waiting_for_fix_b(false, true);
    let cancelled = must(&mut s, user(), Command::CancelTask { task_id: "b".into(), reason: None });
    assert!(has_line(&the_message(&cancelled), "It was cancelled, with no reason given. Nothing of it landed."));
}

// spec: task-waits/task-wait/cancelled-with-merged-pr
#[test]
fn a_cancelled_task_whose_pull_request_merged_says_what_landed() {
    let mut s = world();
    titled(&mut s, "b", "Fix B", Some("b"), None);
    for (pr, number) in [("pr-9", 9), ("pr-10", 10)] {
        must(&mut s, node("b"), Command::RegisterPr {
            task_id: "b".into(), pr_id: pr.into(), host: "github.com".into(), repository: "example/repo".into(), number,
            head: "head1".into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
        });
    }
    must(&mut s, Actor::System, Command::ObservePrState {
        pr_id: "pr-9".into(), head: "head1".into(), base: "main".into(), state: PrState::Merged, merged_head: Some("head1".into()),
    });
    sdk_turn(&mut s, "t", "a");
    depend(&mut s, &["b"], None);
    end_turn(&mut s, "turn-1");
    assert_eq!(t(&s).state, TaskState::WaitingDependency, "its other pull request is still open");
    let cancelled = must(&mut s, orchestrator(), Command::CancelTask { task_id: "b".into(), reason: Some("Closed by hand".into()) });
    let message = the_message(&cancelled);
    assert!(has_line(&message, "It was cancelled: Closed by hand. Its pull request https://github.com/example/repo/pull/9 merged: what it changed is on the default branch."), "{message}");
    assert!(!message.contains("Nothing of it landed"), "{message}");
}

// spec: task-waits/task-wait/other-waits-remain
// spec: task-waits/task-wait/other-waits-remain-2
#[test]
fn a_cancelled_task_among_several_is_told_with_the_last_one() {
    let mut s = world();
    titled(&mut s, "b", "Fix B", None, None);
    titled(&mut s, "c", "Fix C", Some("b"), None);
    sdk_turn(&mut s, "t", "a");
    depend(&mut s, &["b", "c"], None);
    end_turn(&mut s, "turn-1");
    let cancelled = must(&mut s, orchestrator(), Command::CancelTask { task_id: "b".into(), reason: Some("Not needed".into()) });
    assert_eq!(t(&s).dependencies, ids(&["c"]));
    assert_eq!(t(&s).state, TaskState::WaitingDependency);
    assert!(told(&cancelled).is_empty(), "the node is told nothing while it still waits");
    let messages = finish(&mut s, "c", "b", "Fixed C");
    assert_eq!(messages.len(), 1, "{messages:?}");
    let message = &messages[0];
    let fix_c = message.find("### “Fix C”\nFixed C").expect(message);
    let fix_b = message.find("### “Fix B”\nIt was cancelled: Not needed. Nothing of it landed.").expect(message);
    assert_ne!(fix_c, fix_b);
    not_woken(&mut s);
}

// spec: task-waits/task-wait/continuation-takes-the-wait
// spec: task-waits/task-wait/continuation-takes-the-wait-2
#[test]
fn the_wait_moves_to_the_task_that_continues_the_cancelled_one() {
    let mut s = waiting_for_fix_b(true, true);
    titled(&mut s, "d", "Fix B again", Some("b"), Some("b"));
    let cancelled = must(&mut s, orchestrator(), Command::CancelTask { task_id: "b".into(), reason: None });
    assert_eq!(t(&s).dependencies, ids(&["d"]));
    assert_eq!(t(&s).state, TaskState::WaitingDependency);
    assert_eq!(the_message(&cancelled),
        "“Fix B” was cancelled and “Fix B again” continues it: your task now waits for “Fix B again”. End your turn; Alondra tells you when that wait is over.");
    not_woken(&mut s);
    let messages = finish(&mut s, "d", "b", "Fixed B");
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert_eq!(messages[0].lines().next(), Some("What you were waiting for is over: “Fix B again”."), "{}", messages[0]);
    assert!(messages[0].contains("Fixed B"));
    not_woken(&mut s);
}

// spec: task-waits/task-wait/continuation-already-done
#[test]
fn the_wait_ends_with_the_result_of_a_continuation_already_over() {
    let mut s = waiting_for_fix_b(true, false);
    titled(&mut s, "d", "Fix B again", Some("b"), Some("b"));
    finish(&mut s, "d", "b", "Fixed B");
    let cancelled = must(&mut s, orchestrator(), Command::CancelTask { task_id: "b".into(), reason: None });
    assert!(t(&s).dependencies.is_empty());
    let message = the_message(&cancelled);
    assert_eq!(message.lines().next(), Some("What you were waiting for is over: “Fix B again”."), "{message}");
    assert!(message.contains("Fixed B"));
    not_woken(&mut s);
}

// spec: task-waits/task-wait/not-started-waits-for-replan
#[test]
fn a_task_that_has_not_started_keeps_its_cancelled_dependency_for_the_orchestrator() {
    let mut s = world();
    titled(&mut s, "b", "Fix B", None, None);
    task(&mut s, "e", None);
    must(&mut s, orchestrator(), Command::SetDependencies { task_id: "e".into(), dependencies: ids(&["b"]), stack: None, reason: None });
    let cancelled = must(&mut s, orchestrator(), Command::CancelTask { task_id: "b".into(), reason: None });
    let e = &s.tasks[&TaskId::from("e")];
    assert_eq!(e.dependencies, ids(&["b"]));
    assert!(!e.started);
    assert_eq!(e.state, TaskState::WaitingDependency);
    assert_eq!(s.replanned_for(e), Some(TaskId::from("b")), "the orchestrator is told to re-plan it");
    assert!(!cancelled.effects.iter().any(|effect| matches!(effect, DomainEffect::NotifyAgent { .. })));
}

// spec: task-waits/task-wait/dependencies-changed-tell-the-node
#[test]
fn a_change_of_a_started_tasks_dependencies_reaches_its_node_with_the_reason() {
    for (dependencies, change, next) in [
        (&[][..], "it no longer waits for “Fix B”", "Go on with your task."),
        (&["c"][..], "it no longer waits for “Fix B”; it now waits for “Fix C”", "End your turn; Alondra tells you when that wait is over."),
        (&["b", "c"][..], "it now also waits for “Fix C”", "End your turn; Alondra tells you when that wait is over."),
    ] {
        let mut s = waiting_for_fix_b(true, false);
        titled(&mut s, "c", "Fix C", None, None);
        let changed = depend(&mut s, dependencies, Some("Its fix is already on main"));
        let message = the_message(&changed);
        assert!(message.contains(&format!("The orchestrator changed what your task waits for: {change}. Why: Its fix is already on main.")), "{message}");
        assert!(message.ends_with(next), "{message}");
        not_woken(&mut s);
    }
}

// spec: task-waits/task-wait/dependencies-changed-without-reason
#[test]
fn a_change_of_dependencies_with_no_reason_says_so() {
    let mut s = waiting_for_fix_b(true, false);
    let changed = depend(&mut s, &[], None);
    let message = the_message(&changed);
    assert!(message.contains("The orchestrator changed what your task waits for: it no longer waits for “Fix B”. It gave no reason."), "{message}");
    assert!(message.ends_with("Go on with your task."), "{message}");
    not_woken(&mut s);
}

// spec: task-waits/task-wait/wait-nothing-ends-is-empty
#[test]
fn a_turn_that_waits_for_what_nothing_can_end_is_an_empty_turn() {
    let line = |why: &str| format!("Your turn ended waiting for “Fix B”, and nothing holds that wait any more: {why}. Go on with your task, or wait again with wait_for_tasks naming what you need.");
    // "b" cancelled, its declared wait recorded as ended and never told.
    let mut s = waiting_for_fix_b(false, true);
    must(&mut s, orchestrator(), Command::CancelTask { task_id: "b".into(), reason: None });
    let ended = t(&s).ended_task_waits[&TaskId::from("b")].clone();
    let cancelled = stored(&s, |t| {
        t.ended_task_waits.insert("b".into(), Landed { told: false, ..ended });
    });
    // "b" done, its declared wait recorded as ended and never told.
    let mut s = world();
    titled(&mut s, "b", "Fix B", Some("b"), None);
    sdk_turn(&mut s, "t", "a");
    declare(&mut s, &["b"]);
    end_turn(&mut s, "turn-1");
    finish(&mut s, "b", "b", "Fixed B");
    let over = stored(&s, |t| {
        t.dependencies.clear();
        t.ended_task_waits.insert("b".into(), Landed { title: "Fix B".into(), cancelled: false, result: None, merged_pr: None, reason: None, told: false });
    });
    // "b" still open, but no longer a dependency, and nobody said so.
    let s = waiting_for_fix_b(true, false);
    let taken = stored(&s, |t| t.dependencies.clear());
    for (mut s, why) in [(cancelled, "“Fix B” was cancelled"), (over, "“Fix B” is over"), (taken, "“Fix B” is no longer something your task waits for")] {
        must(&mut s, Actor::System, Command::ReviewWaits);
        let text = woken_with(&s);
        assert!(has_line(&text, &line(why)), "{text}");
        assert_eq!(lifecycle(&s).empty_turns(), 1, "the wake counts as one stop");
        assert_eq!(lifecycle(&s).activity(), alondra_domain::ActivityView::Starting);
        assert_aggregate_rules(&s);
    }
}

// spec: task-waits/task-wait/wait-nothing-ends-past-limit
#[test]
fn a_node_that_keeps_stopping_on_such_a_wait_goes_to_the_orchestrator() {
    let s = waiting_for_fix_b(true, false);
    let mut s = stored(&s, |t| t.dependencies.clear());
    must(&mut s, Actor::System, Command::ReviewWaits);
    let LifecycleRecord::AwaitEnded { wake: Some(input), .. } = last(&s, "t") else { panic!("woken") };
    let input = rewoken(&mut s, "t", "turn-woken", input);
    must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation: 1, facts: vec![
        RuntimeObservation::TurnStarted { turn: "turn-2".into(), input },
    ] });
    end_turn(&mut s, "turn-2");
    let case = InteractionId::from(format!("{STALLED_PREFIX}t-1-turn-2").as_str());
    assert!(is_stall_case(&s.interactions[&case]), "a stall case goes to the orchestrator");
    assert!(!t(&s).cancelled());
}

// spec: task-waits/task-wait/open-wait-holds-the-turn
#[test]
fn a_wait_something_can_still_end_holds_the_turn() {
    let mut s = waiting_for_fix_b(true, false);
    assert!(matches!(last(&s, "t"), LifecycleRecord::TurnEnded { wake: None, .. }), "not woken");
    assert!(!s.interactions.keys().any(|id| id.0.starts_with(STALLED_PREFIX)), "no stall case");
    assert_eq!(s.waited_tasks(&"t".into()), vec!["Fix B".to_owned()]);
    not_woken(&mut s);
}

// spec: task-waits/task-wait/prose-is-never-a-wait
#[test]
fn a_wait_the_node_only_wrote_is_no_wait() {
    let mut s = world();
    titled(&mut s, "b", "Fix B", None, None);
    sdk_turn(&mut s, "t", "a");
    // The node wrote that it waits for “Fix B”; nothing it writes reaches the domain as a wait.
    end_turn(&mut s, "turn-1");
    assert!(t(&s).dependencies.is_empty());
    let LifecycleRecord::TurnEnded { wake: Some(_), text: Some(text), .. } = last(&s, "t") else { panic!("woken: {:?}", last(&s, "t")) };
    assert_eq!(text, WAKE_INSTRUCTION);
}

// spec: task-waits/task-wait/stored-ended-wait-woken
#[test]
fn a_node_a_stored_state_left_waiting_for_nothing_is_woken() {
    let mut s = waiting_for_fix_b(true, true);
    must(&mut s, orchestrator(), Command::CancelTask { task_id: "b".into(), reason: None });
    let older: Landed = serde_json::from_str(r#"{"title":"Fix B","cancelled":true,"result":null,"merged_pr":null}"#).unwrap();
    assert_eq!((older.reason.as_deref(), older.told), (None, false), "what 0.3.81 stored decodes as never told");
    let mut s = stored(&s, |t| {
        t.dependencies.clear();
        t.ended_task_waits = [(TaskId::from("b"), older)].into();
    });
    assert_eq!(t(&s).state, TaskState::Running);
    must(&mut s, Actor::System, Command::ReviewWaits);
    let text = woken_with(&s);
    assert!(has_line(&text, "Your turn ended waiting for “Fix B”, and nothing holds that wait any more: “Fix B” was cancelled. Go on with your task, or wait again with wait_for_tasks naming what you need."), "{text}");
}

// spec: task-waits/task-wait/stored-cancelled-dependency-removed
#[test]
fn a_started_task_a_stored_state_left_depending_on_a_cancelled_task_is_repaired() {
    let mut s = waiting_for_fix_b(true, false);
    must(&mut s, orchestrator(), Command::CancelTask { task_id: "b".into(), reason: None });
    let mut s = stored(&s, |t| {
        t.dependencies = ids(&["b"]);
        t.ended_task_waits.clear();
        t.state = TaskState::WaitingDependency;
    });
    assert_eq!(t(&s).state, TaskState::WaitingDependency);
    let review = must(&mut s, Actor::System, Command::ReviewWaits);
    assert!(!t(&s).dependencies.contains(&TaskId::from("b")));
    assert_eq!(the_message(&review).lines().next(), Some("What you were waiting for is over: “Fix B”."));
    not_woken(&mut s);
}

// spec: task-waits/task-wait/told-once
#[test]
fn the_node_is_told_once_also_across_a_restart() {
    let mut s = waiting_for_fix_b(true, true);
    let cancelled = must(&mut s, orchestrator(), Command::CancelTask { task_id: "b".into(), reason: None });
    assert!(the_message(&cancelled).contains("“Fix B”"));
    let mut s = stored(&s, |_| {});
    let review = must(&mut s, Actor::System, Command::ReviewWaits);
    assert!(told(&review).is_empty(), "a restart tells nothing again");
    let error = super::lifecycle_tests::exec(&mut s, orchestrator(), Command::CancelTask { task_id: "b".into(), reason: None }).unwrap_err();
    assert_eq!(error.code, "task_not_active");
    not_woken(&mut s);
}

// spec: task-waits/wait-is-a-dependency/recorded-as-dependency
#[test]
fn a_declared_wait_is_a_dependency_of_the_task() {
    let s = waiting_for_fix_b(false, true);
    assert_eq!(t(&s).dependencies, ids(&["b"]));
    assert_eq!(s.waited_tasks(&"t".into()), vec!["Fix B".to_owned()]);
}

// spec: task-waits/wait-is-a-dependency/second-wait-adds
#[test]
fn a_node_cannot_drop_its_own_wait_by_naming_another_task() {
    let mut s = waiting_for_fix_b(false, true);
    titled(&mut s, "c", "Fix C", Some("b"), None);
    finish(&mut s, "c", "b", "Fixed C");
    declare(&mut s, &["c"]);
    assert!(t(&s).dependencies.contains(&TaskId::from("b")));
    assert_eq!(t(&s).state, TaskState::WaitingDependency);
    assert_aggregate_rules(&s);
}

// spec: task-waits/wait-is-a-dependency/released-when-it-lands
#[test]
fn a_declared_wait_ends_when_the_other_tasks_pull_request_merges() {
    let mut s = world();
    titled(&mut s, "b", "Fix B", Some("b"), None);
    must(&mut s, node("b"), Command::RegisterPr {
        task_id: "b".into(), pr_id: "pr-9".into(), host: "github.com".into(), repository: "example/repo".into(), number: 9,
        head: "head1".into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
    });
    sdk_turn(&mut s, "t", "a");
    declare(&mut s, &["b"]);
    end_turn(&mut s, "turn-1");
    let merged = must(&mut s, Actor::System, Command::ObservePrState {
        pr_id: "pr-9".into(), head: "head1".into(), base: "main".into(), state: PrState::Merged, merged_head: Some("head1".into()),
    });
    assert_eq!(t(&s).state, TaskState::Running);
    assert_eq!(the_message(&merged).lines().next(), Some("What you were waiting for is over: “Fix B”."));
    not_woken(&mut s);
}

const DELIVERED_HEAD: &str = "1111111111111111111111111111111111111111";

fn delivered_pr() -> Vec<DeliveryTarget> {
    vec![DeliveryTarget::PullRequest { pr_id: "pr-t".into(), head: DELIVERED_HEAD.into() }]
}
/// The node of "t" delivers its pull request as the card `presentation`.
fn deliver(s: &mut DomainState, presentation: &str) {
    must(s, node("a"), Command::PresentResult {
        attachments: vec![], task_id: "t".into(), interaction_id: presentation.into(), body: "Ready".into(), is_final: true,
        nothing_to_review: false, targets: delivered_pr(), checklist: vec![], card: CardSpec::delivery("Review the result", &[], true),
    });
}
fn accept(s: &mut DomainState, presentation: &str) {
    must(s, user(), Command::AcceptDelivery { presentation_id: presentation.into(), targets: delivered_pr() });
    assert_eq!(t(s).state, TaskState::WaitingDependency, "the accepted delivery waits for its merge");
}
/// The merge the user accepted fails and the delivery goes back: what the node of "t" is told in
/// that step besides the feedback.
fn hand_back(s: &mut DomainState, presentation: &str) -> Vec<String> {
    let returned = must(s, Actor::System, Command::SubmitFeedback {
        attachments: vec![], presentation_id: presentation.into(), targets: delivered_pr(), body: "Validate it again".into(),
        instruction: Instruction::Conflicts, merge_failure: Some(MergeFailure { number: 7, reason: "its checks failed".into() }),
    });
    assert_eq!(t(s).state, TaskState::Running);
    let mut told = told(&returned);
    let feedback = told.iter().position(|message| message.contains("Validate it again")).expect("the node hears why it came back");
    told.remove(feedback);
    told
}
/// The started task "t" with its pull request, and "b", titled "Fix B", still at work.
fn with_a_pull_request_and_fix_b() -> DomainState {
    let mut s = world();
    titled(&mut s, "b", "Fix B", Some("b"), None);
    sdk_turn(&mut s, "t", "a");
    must(&mut s, node("a"), Command::RegisterPr {
        task_id: "t".into(), pr_id: "pr-t".into(), host: "github.com".into(), repository: "example/repo".into(), number: 7,
        head: DELIVERED_HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None,
    });
    s
}

// spec: task-waits/wait-is-a-dependency/released-when-it-lands
#[test]
fn a_delivery_that_comes_back_does_not_tell_again_the_end_of_a_wait_already_told() {
    let mut s = with_a_pull_request_and_fix_b();
    declare(&mut s, &["b"]);
    let ended = finish(&mut s, "b", "b", "Fixed B");
    assert_eq!(ended.len(), 1, "{ended:?}");
    assert_eq!(ended[0].lines().next(), Some("What you were waiting for is over: “Fix B”."));
    for presentation in ["first", "second", "third"] {
        deliver(&mut s, presentation);
        accept(&mut s, presentation);
        assert_eq!(hand_back(&mut s, presentation), Vec::<String>::new(), "{presentation}");
    }
    assert_aggregate_rules(&s);
}

// spec: task-waits/wait-is-a-dependency/released-when-it-lands
#[test]
fn a_wait_that_ends_while_the_delivery_waits_for_its_merge_is_told_once_when_it_comes_back() {
    let mut s = with_a_pull_request_and_fix_b();
    deliver(&mut s, "first");
    depend(&mut s, &["b"], None);
    accept(&mut s, "first");
    assert_eq!(finish(&mut s, "b", "b", "Fixed B"), Vec::<String>::new(), "a delivery the user accepted needs nothing of its node");
    let mut s = stored(&s, |_| {});
    let told = hand_back(&mut s, "first");
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].lines().next(), Some("What you were waiting for is over: “Fix B”."));
    assert!(told[0].contains("Fixed B"), "{}", told[0]);
    deliver(&mut s, "second");
    accept(&mut s, "second");
    assert_eq!(hand_back(&mut s, "second"), Vec::<String>::new());
    assert_aggregate_rules(&s);
}
