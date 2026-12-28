//! The rules suite of `task-flow/finished-checks` and `task-flow/alondra-step`: the node of a task
//! hears once that the checks of its pull request finished, and a step of Alondra that ends without
//! being done never leaves its task standing still.
use super::lifecycle_tests::{assert_aggregate_rules, must, node, sdk_turn, task, user, world};
use super::spec_tests::{admit, begin, implementing};
use super::validation_tests::{hand_over, record};
use super::*;
use crate::command_runs::{CommandEnd, CommandToRun};
use alondra_domain::ActivityView;

const HEAD: &str = "1a2b3c4000000000000000000000000000000000";
const BASE: &str = "9f8e7d6000000000000000000000000000000000";
const PUSHED: &str = "5d6e7f8000000000000000000000000000000000";
const SEVEN: &str = "github.com/example/repo#7";
const EIGHT: &str = "github.com/example/repo#8";
const LINT_FAILED: &str = "The checks of your pull request example/repo#7 failed on 1a2b3c4: lint. Fix them and push.";
const PASSED: &str = "The checks of your pull request example/repo#7 passed on 1a2b3c4: present it with present_result.";

fn t(s: &DomainState) -> &Task {
    &s.tasks[&TaskId::from("t")]
}

fn lifecycle(s: &DomainState) -> std::sync::Arc<alondra_domain::TaskLifecycle> {
    s.lifecycle_of(&"t".into()).unwrap()
}

fn open_pr(s: &mut DomainState, agent: &str, number: u64) {
    must(s, node(agent), Command::RegisterPr {
        task_id: "t".into(), pr_id: format!("github.com/example/repo#{number}").as_str().into(), host: "github.com".into(), repository: "example/repo".into(), number,
        head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None,
    });
}

/// Task `t` without stages, its node `a` in `turn-1`, with pull request #7 open.
fn in_a_turn() -> DomainState {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    open_pr(&mut s, "a", 7);
    s
}

/// Starts the turn that takes every input the task was told.
fn takes(s: &mut DomainState, turn: &str) {
    let lifecycle = lifecycle(s);
    let mut inputs = lifecycle.pending_inputs().into_iter().map(|input| input.as_str().to_owned());
    let input = inputs.next().expect("the node was told something");
    let mut facts = vec![RuntimeObservation::ResourceAvailable, RuntimeObservation::TurnStarted { turn: turn.into(), input }];
    facts.extend(inputs.map(|input| RuntimeObservation::InputConsumed { input }));
    must(s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation: lifecycle.generation(), facts });
}

fn end_turn(s: &mut DomainState, turn: &str) -> CommandOutcome {
    let generation = lifecycle(s).generation();
    must(s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation, turn: turn.into(), failure: None, failed: None })
}

fn stall_case(s: &DomainState) -> Option<InteractionId> {
    s.interactions.values().find(|i| is_stall_case(i) && s.open(i)).map(|i| i.id.clone())
}

/// The node of `t` ends `turn`, and each turn it is handed back, with nothing to go on with: it
/// rests, and the orchestrator has the case of its stop.
fn stopped(mut s: DomainState, turn: &str) -> DomainState {
    end_turn(&mut s, turn);
    for n in 1..=alondra_domain::EMPTY_TURN_WAKES {
        let again = format!("{turn}-again-{n}");
        takes(&mut s, &again);
        end_turn(&mut s, &again);
    }
    assert_eq!((lifecycle(&s).activity(), lifecycle(&s).pending_inputs().len()), (ActivityView::Resting, 0));
    assert_eq!(t(&s).running_reason, Some(RunningReason::AlondraStep));
    assert!(stall_case(&s).is_some(), "the orchestrator has its case");
    s
}

fn resting() -> DomainState {
    stopped(in_a_turn(), "turn-1")
}

/// `stopped`, read back with nobody left on the case of its stop.
fn left_alone(s: DomainState, turn: &str) -> DomainState {
    let mut s = stopped(s, turn);
    let case = stall_case(&s).unwrap();
    s.retire(&case);
    let mut s = read_back(&s);
    s.derive_loaded_states();
    assert_eq!(t(&s).running_reason, Some(RunningReason::AlondraStep));
    s
}

/// Task `t` in stages, its implementer `b` in a turn with pull request #7 open.
fn implementer_in_a_turn() -> DomainState {
    let mut s = implementing();
    takes(&mut s, "turn-1");
    open_pr(&mut s, "b", 7);
    s
}

/// What a daemon that starts reads back from what the last one saved.
fn read_back(s: &DomainState) -> DomainState {
    serde_json::from_slice(&serde_json::to_vec(s).unwrap()).unwrap()
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn failed(checks: &[&str]) -> ChecksRun {
    ChecksRun::finished(names(checks), &MergeVerdict::Unknown)
}

fn passed() -> ChecksRun {
    failed(&[])
}

fn observe(s: &mut DomainState, pr: &str, head: &str, run: ChecksRun) -> CommandOutcome {
    must(s, Actor::System, Command::ObservePrChecks { pr_id: pr.into(), head: head.into(), run })
}

/// Every text the node of `t` was told, whichever record tells it.
fn told(s: &DomainState) -> Vec<String> {
    s.lifecycle_journal[&TaskId::from("t")].iter()
        .filter_map(|record| Some(serde_json::to_value(record).unwrap().get("text")?.as_str()?.to_owned())).collect()
}

fn times(s: &DomainState, words: &str) -> usize {
    told(s).iter().map(|text| text.matches(words).count()).sum()
}

/// The delivery outbox tells the node of `t` what `outcome` sent it.
fn deliver_messages(s: &mut DomainState, outcome: &CommandOutcome) {
    for effect in &outcome.effects {
        if let DomainEffect::NotifyAgent { task_id: Some(task), message, .. } = effect {
            must(s, Actor::System, Command::TellNode { task_id: task.clone(), text: message.clone(), from_user: false, answers: None });
        }
    }
}

fn user_has_no_card(s: &DomainState) {
    let pending: Vec<String> = inbox_items(s).into_iter().filter(|item| item.pending).map(|item| item.id).collect();
    assert!(pending.is_empty(), "the user has no card: {pending:?}");
}

/// The node has one input to take, whose last line is `line`, in its own slot.
fn woken_with(s: &DomainState, line: &str) {
    assert_eq!(lifecycle(s).pending_inputs().len(), 1, "one turn is on its way: {:?}", told(s));
    assert_eq!(told(s).last().and_then(|text| text.lines().last()), Some(line));
    assert!(t(s).owns_slot() && !t(s).queued());
    assert_eq!(t(s).running_reason, Some(RunningReason::Working));
    assert_eq!(stall_case(s), None, "the news settles the case of its stop");
    assert_aggregate_rules(s);
}

// spec: finished-checks/finished-checks/failed-checks-wake-the-node [unit]
#[test]
fn the_node_is_told_which_checks_failed_and_counts_as_working() {
    let mut s = resting();
    let failing = MergeVerdict::Blocked { blockers: names(&["lint", "unit"]).into_iter().map(|name| MergeBlocker::RequiredCheckFailing { name }).collect() };
    observe(&mut s, SEVEN, HEAD, ChecksRun::finished(names(&["lint", "unit"]), &failing));

    woken_with(&s, "The checks of your pull request example/repo#7 failed on 1a2b3c4: lint, unit. Fix them and push.");
    assert_eq!(ReadIndex::build(&s).task(&"t".into()).unwrap().tally(), Some(Tally::Working));
    assert_eq!(lifecycle(&s).empty_turns(), 0, "it is not a stop of the node");
    user_has_no_card(&s);
}

// spec: finished-checks/finished-checks/passed-checks-wake-the-node [unit]
#[test]
fn the_node_is_told_that_the_checks_passed_and_what_to_do_next() {
    let mut without_stages = resting();
    observe(&mut without_stages, SEVEN, HEAD, passed());
    woken_with(&without_stages, PASSED);

    let mut in_stages = stopped(implementer_in_a_turn(), "turn-1");
    observe(&mut in_stages, SEVEN, HEAD, passed());
    woken_with(&in_stages, "The checks of your pull request example/repo#7 passed on 1a2b3c4: hand it over with ready_for_validation.");
}

// spec: finished-checks/finished-checks/optional-failure-delivers [unit]
#[test]
fn a_failed_check_the_base_does_not_require_does_not_hold_the_delivery() {
    let mut s = resting();
    observe(&mut s, SEVEN, HEAD, ChecksRun::finished(names(&["coverage"]), &MergeVerdict::mergeable()));
    woken_with(&s, &format!("{PASSED} Not required and failed: coverage."));
    assert!(s.failing_checks(t(&s)).is_empty(), "the row does not say its checks failed");
}

/// `t` in stages with #7 open, its implementer's work handed over for validation.
fn asked_for_validation() -> DomainState {
    let mut s = implementer_in_a_turn();
    let items = vec![ValidationItem { subject: "billing/unit".into(), kind: ValidationKind::Suite, inputs: "sha256:billing/unit-suite".into() }];
    must(&mut s, node("b"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items, scope: vec![], unpassed: vec![] });
    s
}

fn being_validated() -> DomainState {
    let mut s = asked_for_validation();
    hand_over(&mut s, "c", 3);
    takes(&mut s, "turn-v");
    s
}

// spec: finished-checks/finished-checks/validation-wakes-nobody [unit]
#[test]
fn checks_that_fail_while_the_task_is_validated_wake_nobody_and_are_dropped_with_the_delivery() {
    for (before, validating) in [(asked_for_validation(), false), (being_validated(), true)] {
        let mut s = before.clone();
        observe(&mut s, SEVEN, HEAD, failed(&["CI"]));
        assert_eq!(told(&s), told(&before), "no message about the checks reaches an agent");
        assert!(s.failing_checks(t(&s)).is_empty());
        assert_eq!((t(&s).running_reason, t(&s).slot.clone()), (t(&before).running_reason, t(&before).slot.clone()), "its row reads as before");
        if !validating {
            hand_over(&mut s, "c", 3);
            takes(&mut s, "turn-v");
            assert_eq!(times(&s, "The checks of your pull request"), 0, "its validator starts without the news: {:?}", told(&s));
        }
        must(&mut s, node("c"), record("billing/unit", ValidationKind::Suite, ValidationVerdict::Met));
        must(&mut s, Actor::System, Command::RecordCommitReading { task_id: "t".into(), reading: CommitReading {
            commit: HEAD.into(), worktree: false, specs: true, owed: vec![], problems: vec![], since: Some(HEAD.into()), changed: vec![], base: Some(BASE.into()), tip: Some(BASE.into()),
            pr_base: Some("main".into()), default_branch: Some("main".into()), spec_changes: vec![], uncovered: vec![], uncovered_count: 0, rejected: vec![], repository: None, merged: None, shared_ledger: None } });
        present(&mut s, "c", vec![ChecklistMark { item: "1".into(), evidence: vec![Evidence { kind: EvidenceKind::Scenario, value: "billing.partial/part".into(), detail: None }] }]);
        assert_eq!(s.pr_checks[&PrId::from(SEVEN)].news, ChecksNews::Dropped);
        assert_eq!(times(&s, "The checks of your pull request"), 0);
        assert_aggregate_rules(&s);
    }
}

/// Its validator rests with results still to record, or a command it handed over ends: the failed
/// checks stay with the round, and what wakes the validator never names them.
// spec: finished-checks/finished-checks/validation-wakes-nobody [unit]
#[test]
fn a_validator_whose_turn_or_command_ends_hears_nothing_of_the_failed_checks() {
    let silent = |s: &DomainState| {
        assert_eq!(times(s, "The checks of your pull request"), 0, "{:?}", told(s));
        assert_eq!(s.pr_checks[&PrId::from(SEVEN)].news, ChecksNews::Owed);
        assert_aggregate_rules(s);
    };
    let mut rests = being_validated();
    observe(&mut rests, SEVEN, HEAD, failed(&["CI"]));
    end_turn(&mut rests, "turn-v");
    silent(&rests);
    for n in 0..=alondra_domain::EMPTY_TURN_WAKES {
        if lifecycle(&rests).pending_inputs().is_empty() {
            break;
        }
        let turn = format!("turn-v-{n}");
        takes(&mut rests, &turn);
        end_turn(&mut rests, &turn);
        silent(&rests);
    }
    assert_eq!((lifecycle(&rests).activity(), lifecycle(&rests).pending_inputs().len()), (ActivityView::Resting, 0), "the validator rests");
    observe(&mut rests, SEVEN, HEAD, ChecksRun::Running);
    observe(&mut rests, SEVEN, HEAD, failed(&["CI"]));
    silent(&rests);

    let mut runs = being_validated();
    let arguments = vec!["alondra".to_owned(), "spec".to_owned(), "run".to_owned()];
    must(&mut runs, node("c"), Command::RunCommands { task_id: "t".into(), interaction_id: "t-run-v".into(), commands: vec![CommandToRun { arguments, time_limit_minutes: None }] });
    must(&mut runs, Actor::System, Command::RecordCommandStarted { task_id: "t".into(), run: "t-run-v".into(), index: 0, boot: "boot-1".into(), at_ms: 1 });
    end_turn(&mut runs, "turn-v");
    observe(&mut runs, SEVEN, HEAD, failed(&["CI"]));
    silent(&runs);
    let ended = must(&mut runs, Actor::System, Command::RecordCommandEnded { task_id: "t".into(), run: "t-run-v".into(), index: 0,
        end: CommandEnd::Exited { code: 0, millis: 60_000, tail: "passed".into(), output: String::new() } });
    deliver_messages(&mut runs, &ended);
    assert_eq!(lifecycle(&runs).pending_inputs().len(), 1, "the validator hears its command ended");
    silent(&runs);
}

fn present(s: &mut DomainState, agent: &str, checklist: Vec<ChecklistMark>) {
    must(s, node(agent), Command::PresentResult {
        attachments: vec![], task_id: "t".into(), interaction_id: "result-1".into(), body: "Partial refunds work".into(), checklist, is_final: true, nothing_to_review: false,
        targets: vec![DeliveryTarget::PullRequest { pr_id: SEVEN.into(), head: HEAD.into() }], card: CardSpec::delivery("Review the result", &[], true),
    });
}

// spec: finished-checks/finished-checks/sent-back-carries-the-failure [unit]
#[test]
fn work_the_validator_sends_back_carries_the_checks_that_failed_in_the_packet_alone() {
    let line = "The checks of your pull request example/repo#7 failed on 1a2b3c4: CI. Fix them and push.";
    let mut s = being_validated();
    observe(&mut s, SEVEN, HEAD, failed(&["CI"]));
    must(&mut s, node("c"), record("billing/unit", ValidationKind::Suite, ValidationVerdict::Unmet));
    must(&mut s, node("c"), Command::EndValidation { task_id: "t".into(), findings: "A refund of zero is accepted".into() });
    assert_eq!(s.told_checks(t(&s)), [line]);
    hand_over(&mut s, "d", 4);
    takes(&mut s, "turn-i");
    assert_eq!(times(&s, "The checks of your pull request"), 0, "no second turn is started for the checks: {:?}", told(&s));
    assert!(lifecycle(&s).pending_inputs().is_empty());
    assert_aggregate_rules(&s);
}

fn pause(s: &mut DomainState, reason: PauseReason) {
    must(s, Actor::System, Command::MoveNode { agent_id: "a".into(), event: NodeEvent::Paused {
        pause: Pause { reason, since: 1, cut: None, turn_since: None, cleanup: PauseCleanup::Done, released: false } } });
}

/// The news of failed checks changes nothing of the task but itself: no input, no host, no queue.
fn kept(s: &mut DomainState) {
    let before = s.clone();
    observe(s, SEVEN, HEAD, failed(&["lint"]));
    assert_eq!(told(s), told(&before));
    assert_eq!(lifecycle(s).pending_inputs(), lifecycle(&before).pending_inputs(), "nothing starts a host");
    assert_eq!((t(s).queued(), t(s).running_reason), (t(&before).queued(), t(&before).running_reason));
    assert_eq!(s.pr_checks[&PrId::from(SEVEN)].news, ChecksNews::Owed);
}

/// The node is told once that lint failed, in the last input it has to take, next to `beside`.
fn told_beside(s: &DomainState, beside: &str) {
    assert_eq!(times(s, LINT_FAILED), 1, "{:?}", told(s));
    let last = told(s).last().cloned().unwrap();
    assert!(last.contains(beside) && last.contains(LINT_FAILED), "the same turn reads what ended: {last}");
    assert_eq!(lifecycle(s).pending_inputs().len(), 1, "one turn is on its way");
    assert_aggregate_rules(s);
}

// spec: finished-checks/finished-checks/kept-while-busy-or-waiting [unit]
#[test]
fn the_news_waits_for_a_command_that_runs_and_goes_with_its_end() {
    let mut s = in_a_turn();
    let arguments = names(&["gh", "run", "watch", "42"]);
    must(&mut s, node("a"), Command::RunCommands { task_id: "t".into(), interaction_id: "t-run-1".into(), commands: vec![CommandToRun { arguments, time_limit_minutes: None }] });
    must(&mut s, Actor::System, Command::RecordCommandStarted { task_id: "t".into(), run: "t-run-1".into(), index: 0, boot: "boot-1".into(), at_ms: 1 });
    end_turn(&mut s, "turn-1");
    kept(&mut s);

    let ended = must(&mut s, Actor::System, Command::RecordCommandEnded { task_id: "t".into(), run: "t-run-1".into(), index: 0,
        end: CommandEnd::Exited { code: 1, millis: 60_000, tail: "lint failed".into(), output: String::new() } });
    deliver_messages(&mut s, &ended);
    told_beside(&s, "gh run watch 42");
}

// spec: finished-checks/finished-checks/kept-while-busy-or-waiting [unit]
#[test]
fn the_news_waits_for_the_users_answer_and_goes_with_it() {
    let mut s = in_a_turn();
    let options = vec![QuestionOption { id: "yes".into(), label: "Yes".into(), description: None }];
    must(&mut s, node("a"), Command::AskQuestion {
        attachments: vec![], interaction_id: "q".into(), scope: Scope::Task { task_id: "t".into() }, recipient: Recipient::User,
        body: "Ship it?".into(), blocking: true, card: CardSpec::question("Ship it?", &options), options });
    end_turn(&mut s, "turn-1");
    kept(&mut s);

    must(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: "q".into(), option_id: "yes".into(), inputs: Default::default() });
    must(&mut s, Actor::System, Command::TellNode { task_id: "t".into(), text: "The user answered: Yes".into(), from_user: true, answers: Some("q".into()) });
    told_beside(&s, "The user answered: Yes");
}

// spec: finished-checks/finished-checks/kept-while-busy-or-waiting [unit]
#[test]
fn the_news_waits_for_the_task_it_waits_for_and_goes_with_its_end() {
    let mut s = in_a_turn();
    task(&mut s, "t-b", None);
    must(&mut s, node("a"), Command::WaitForTasks { task_id: "t".into(), tasks: [TaskId::from("t-b")].into() });
    end_turn(&mut s, "turn-1");
    kept(&mut s);

    let ended = must(&mut s, user(), Command::CancelTask { task_id: "t-b".into(), reason: None });
    assert_eq!(times(&s, LINT_FAILED), 0, "it waits for the message that says how the other task ended");
    deliver_messages(&mut s, &ended);
    told_beside(&s, "was cancelled");
}

// spec: finished-checks/finished-checks/kept-while-busy-or-waiting [unit]
#[test]
fn the_news_waits_for_the_end_of_a_pause_and_wakes_the_node_that_rested() {
    for reason in [PauseReason::ByUser, PauseReason::Memory, PauseReason::Disk] {
        let mut s = resting();
        pause(&mut s, reason);
        kept(&mut s);

        must(&mut s, Actor::System, Command::MoveNode { agent_id: "a".into(), event: NodeEvent::Resumed });
        assert_eq!(times(&s, LINT_FAILED), 1, "{:?}", told(&s));
        assert_eq!(lifecycle(&s).pending_inputs().len(), 1, "one turn is on its way");
        assert_aggregate_rules(&s);
    }
}

// spec: finished-checks/finished-checks/kept-while-busy-or-waiting [unit]
#[test]
fn the_news_of_a_node_paused_in_its_turn_goes_when_that_turn_ends() {
    let mut s = in_a_turn();
    pause(&mut s, PauseReason::ByUser);
    kept(&mut s);

    must(&mut s, Actor::System, Command::MoveNode { agent_id: "a".into(), event: NodeEvent::Resumed });
    while lifecycle(&s).pending_inputs().is_empty() {
        let turn = lifecycle(&s).turn().expect("the resumed node goes on with its turn").as_str().to_owned();
        end_turn(&mut s, &turn);
    }
    assert_eq!(times(&s, LINT_FAILED), 1, "{:?}", told(&s));
    assert_eq!(lifecycle(&s).pending_inputs().len(), 1, "one turn is on its way");
    assert_aggregate_rules(&s);
}

// spec: finished-checks/finished-checks/kept-while-busy-or-waiting [unit]
#[test]
fn the_news_waits_for_the_usage_limit_and_goes_with_its_renewal() {
    let mut s = in_a_turn();
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-1".into(), failed: None,
        failure: Some(SdkApiFailure { error: "rate_limit".into(), status: Some(429), ..Default::default() }) });
    kept(&mut s);

    let provider = t(&s).provider;
    must(&mut s, Actor::System, Command::ProbeClaudeAccess { provider, hold: ProviderHold::Usage, account: Some(alondra_core::accounts::AccountId::default_account()), pool: None });
    assert_eq!(times(&s, LINT_FAILED), 1, "{:?}", told(&s));
    assert_eq!(lifecycle(&s).pending_inputs().len(), 1, "one turn is on its way");
    assert!(told(&s).last().unwrap().contains(LINT_FAILED));
    assert_aggregate_rules(&s);
}

// spec: finished-checks/finished-checks/told-after-the-running-turn [unit]
#[test]
fn checks_that_finish_during_a_turn_are_told_when_it_ends_and_that_is_no_stop() {
    let mut s = in_a_turn();
    kept(&mut s);
    end_turn(&mut s, "turn-1");
    woken_with(&s, LINT_FAILED);
    assert_eq!(lifecycle(&s).empty_turns(), 0);
    assert_eq!(stall_case(&s), None);
}

// spec: finished-checks/finished-checks/old-news-is-dropped [unit]
#[test]
fn news_that_no_longer_holds_is_never_told() {
    let state = |head: &str, state: PrState| Command::ObservePrState { pr_id: SEVEN.into(), head: head.into(), base: "main".into(), state,
        merged_head: (state == PrState::Merged).then(|| head.to_owned()) };
    let changes: [(&str, &dyn Fn(&mut DomainState)); 4] = [
        ("a push", &|s| drop(must(s, Actor::System, state(PUSHED, PrState::Open)))),
        ("the delivery", &|s| present(s, "a", vec![])),
        ("a merge", &|s| drop(must(s, Actor::System, state(HEAD, PrState::Merged)))),
        ("a close", &|s| drop(must(s, Actor::System, state(HEAD, PrState::Closed)))),
    ];
    for (name, change) in changes {
        let mut s = in_a_turn();
        kept(&mut s);
        change(&mut s);
        end_turn(&mut s, "turn-1");
        assert_eq!(times(&s, "lint"), 0, "after {name}: {:?}", told(&s));
        assert_aggregate_rules(&s);
    }
}

// spec: finished-checks/finished-checks/each-finish-told-once [unit]
#[test]
fn the_same_commit_is_told_again_only_when_its_checks_run_and_finish_again() {
    let mut s = resting();
    observe(&mut s, SEVEN, HEAD, failed(&["lint"]));
    takes(&mut s, "turn-2");
    for _ in 0..5 {
        let same = Command::ObservePrChecks { pr_id: SEVEN.into(), head: HEAD.into(), run: ChecksRun::finished(names(&["lint"]), &MergeVerdict::mergeable()) };
        let _ = super::lifecycle_tests::exec(&mut s, Actor::System, same);
    }
    end_turn(&mut s, "turn-2");
    assert_eq!(times(&s, "The checks of your pull request"), 1, "{:?}", told(&s));

    takes(&mut s, "turn-3");
    observe(&mut s, SEVEN, HEAD, ChecksRun::Running);
    observe(&mut s, SEVEN, HEAD, passed());
    end_turn(&mut s, "turn-3");
    woken_with(&s, PASSED);
    assert_eq!(times(&s, PASSED), 1);
}

// spec: finished-checks/finished-checks/several-pull-requests-one-turn [unit]
#[test]
fn several_pull_requests_of_a_task_are_told_in_one_turn() {
    let mut s = in_a_turn();
    open_pr(&mut s, "a", 8);
    observe(&mut s, EIGHT, HEAD, passed());
    observe(&mut s, SEVEN, HEAD, failed(&["lint"]));
    end_turn(&mut s, "turn-1");
    assert_eq!(lifecycle(&s).pending_inputs().len(), 1);
    assert_eq!(told(&s).last().unwrap(), &format!("{LINT_FAILED}\n{}", PASSED.replace("#7", "#8")));
}

// spec: finished-checks/finished-checks/restart-neither-loses-nor-repeats [unit]
#[test]
fn a_restart_neither_loses_the_news_nor_repeats_it() {
    let starts = |s: &DomainState| {
        let mut s = read_back(s);
        s.derive_loaded_states();
        let _ = super::lifecycle_tests::exec(&mut s, Actor::System, Command::RecoverStoppedTasks { release: "0.3.108".into() });
        s
    };
    let mut s = resting();
    observe(&mut s, SEVEN, HEAD, failed(&["lint"]));
    let mut s = starts(&s);
    assert_eq!((times(&s, LINT_FAILED), lifecycle(&s).pending_inputs().len()), (1, 1), "the input it was given waits for a host");

    takes(&mut s, "turn-2");
    end_turn(&mut s, "turn-2");
    let s = starts(&s);
    assert_eq!(times(&s, LINT_FAILED), 1, "never told again: {:?}", told(&s));
}

// spec: finished-checks/finished-checks/row-stops-saying-it [unit]
#[test]
fn the_failed_checks_leave_the_row_once_they_are_no_longer_so() {
    let state = |head: &str, state: PrState| Command::ObservePrState { pr_id: SEVEN.into(), head: head.into(), base: "main".into(), state,
        merged_head: (state == PrState::Merged).then(|| head.to_owned()) };
    let changes: [(&str, &dyn Fn(&mut DomainState)); 5] = [
        ("a push", &|s| drop(must(s, Actor::System, state(PUSHED, PrState::Open)))),
        ("the checks ran again and passed", &|s| { observe(s, SEVEN, HEAD, ChecksRun::Running); observe(s, SEVEN, HEAD, passed()); }),
        ("the delivery", &|s| present(s, "a", vec![])),
        ("a merge", &|s| drop(must(s, Actor::System, state(HEAD, PrState::Merged)))),
        ("a close", &|s| drop(must(s, Actor::System, state(HEAD, PrState::Closed)))),
    ];
    for (name, change) in changes {
        let mut s = resting();
        observe(&mut s, SEVEN, HEAD, failed(&["lint"]));
        takes(&mut s, "turn-2");
        assert_eq!(s.failing_checks(t(&s)), [7]);
        let revision = t(&s).revision;
        change(&mut s);
        assert!(s.failing_checks(t(&s)).is_empty(), "after {name}");
        assert!(t(&s).revision > revision, "every client reads the row again after {name}");
    }
}

// ---- A step of Alondra exists only while someone is taking it ----

// spec: finished-checks/alondra-step/step-without-owner-wakes [unit]
#[test]
fn a_task_whose_specs_cannot_be_written_stops_reading_a_step_and_its_node_is_told_why() {
    let mut s = super::spec_tests::implementing();
    takes(&mut s, "turn-1");
    open_pr(&mut s, "b", 7);
    observe(&mut s, SEVEN, HEAD, ChecksRun::Running);
    let mut s = stopped(s, "turn-1");
    let path = t(&s).specs.approved.as_ref().unwrap().files.keys().next().unwrap().clone();
    s.tasks.get_mut(&"t".into()).unwrap().specs.approved.as_mut().unwrap().unwritten.insert(path.clone());

    let unwritten = || Command::RecordSpecsUnwritten { task_id: "t".into(), reason: "No space left on device".into() };
    must(&mut s, Actor::System, unwritten());
    assert_ne!(t(&s).running_reason, Some(RunningReason::AlondraStep));
    let text = told(&s).last().cloned().unwrap();
    assert!(text.contains("No space left on device") && text.contains(&path), "{text}");
    assert_eq!(lifecycle(&s).pending_inputs().len(), 1);
    let _ = super::lifecycle_tests::exec(&mut s, Actor::System, unwritten());
    assert_eq!(times(&s, "No space left on device"), 1, "it is woken once");
    user_has_no_card(&s);
    assert_aggregate_rules(&s);
}

// spec: finished-checks/alondra-step/step-without-owner-wakes [unit]
#[test]
fn a_step_nothing_alive_takes_when_alondra_starts_again_wakes_the_node_once() {
    let mut s = in_a_turn();
    observe(&mut s, SEVEN, HEAD, ChecksRun::Running);
    let mut s = left_alone(s, "turn-1");
    must(&mut s, Actor::System, Command::RegisterAgent { agent_id: "z".into(), name: "z".into(), at: 0 });
    assert!(lifecycle(&s).pending_inputs().is_empty(), "only a start knows that nothing of an earlier run is on its way");

    must(&mut s, Actor::System, Command::RecoverStoppedTasks { release: "0.3.108".into() });
    assert_ne!(t(&s).running_reason, Some(RunningReason::AlondraStep));
    assert_eq!(lifecycle(&s).pending_inputs().len(), 1);
    assert!(told(&s).last().unwrap().contains("example/repo#7"), "it says what the task lacks: {:?}", told(&s).last());
    let _ = super::lifecycle_tests::exec(&mut s, Actor::System, Command::RecoverStoppedTasks { release: "0.3.108".into() });
    assert_eq!(lifecycle(&s).pending_inputs().len(), 1, "it is woken once");
    user_has_no_card(&s);
    assert_aggregate_rules(&s);
}

// spec: finished-checks/alondra-step/stored-stuck-tasks-go-on [unit]
#[test]
fn a_task_an_earlier_version_left_stuck_goes_on_with_what_its_checks_say() {
    for (run, line) in [(passed(), PASSED), (failed(&["CI"]), "The checks of your pull request example/repo#7 failed on 1a2b3c4: CI. Fix them and push.")] {
        let mut stored = serde_json::to_value(resting()).unwrap();
        stored.as_object_mut().unwrap().remove("pr_checks");
        let mut s: DomainState = serde_json::from_value(stored).unwrap();
        s.derive_loaded_states();
        assert_eq!(t(&s).running_reason, Some(RunningReason::AlondraStep));

        let _ = super::lifecycle_tests::exec(&mut s, Actor::System, Command::RecoverStoppedTasks { release: "0.3.108".into() });
        assert!(lifecycle(&s).pending_inputs().is_empty(), "the watcher reads its checks first");
        observe(&mut s, SEVEN, HEAD, run);
        woken_with(&s, line);
        user_has_no_card(&s);
    }
}

#[test]
fn a_change_of_agent_on_its_way_keeps_the_news_for_the_new_implementer() {
    let mut s = being_validated();
    must(&mut s, node("c"), record("billing/unit", ValidationKind::Suite, ValidationVerdict::Unmet));
    must(&mut s, node("c"), Command::EndValidation { task_id: "t".into(), findings: "A refund of zero is accepted".into() });
    begin(&mut s, "stage-4").unwrap();
    observe(&mut s, SEVEN, HEAD, failed(&["lint"]));
    assert_eq!(s.pr_checks[&PrId::from(SEVEN)].news, ChecksNews::Owed, "its packet is already written");
    must(&mut s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 3, resumes: false, ended_work: vec![], by_alondra: true, end: None });
    admit(&mut s, "d", 4);
    takes(&mut s, "turn-i");
    end_turn(&mut s, "turn-i");
    assert_eq!(times(&s, LINT_FAILED), 1, "{:?}", told(&s));
}
