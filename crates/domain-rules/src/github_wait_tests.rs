//! A final delivery GitHub's rate limit held back leaves its task waiting for GitHub, and its node
//! is told once, for each time it was held back, to present it again.
use super::lifecycle_tests::{assert_aggregate_rules, exec, last, must, node, sdk_turn, user, world};
use super::*;
use proptest::prelude::*;
use std::collections::BTreeSet;

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const PR: &str = "github.com/owner/site#7";

fn t() -> TaskId {
    "t".into()
}

/// Task "t" of node "a", in a turn, with owner/site#7 registered.
fn working() -> DomainState {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    must(&mut s, node("a"), Command::RegisterPr {
        task_id: t(), pr_id: PR.into(), host: "github.com".into(), repository: "owner/site".into(), number: 7,
        head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None,
    });
    s
}

fn hold(s: &mut DomainState) -> Result<CommandOutcome, DomainError> {
    exec(s, Actor::System, Command::RecordGithubWait { task_id: t(), agent_id: "a".into(), delivery: "d1".into() })
}

fn github_answers(s: &mut DomainState) -> CommandOutcome {
    must(s, Actor::System, Command::EndGithubWait { task_id: t() })
}

fn end_turn(s: &mut DomainState) -> CommandOutcome {
    let lifecycle = s.lifecycle_of(&t()).unwrap();
    let (generation, turn) = (lifecycle.execution().unwrap().generation(), lifecycle.turn().unwrap().as_str().to_owned());
    must(s, Actor::System, Command::RecordTurnBoundary { task_id: t(), generation, turn, failure: None, failed: None })
}

/// The node takes the input that waits for it, in a new turn.
fn take_input(s: &mut DomainState) {
    let lifecycle = s.lifecycle_of(&t()).unwrap();
    let (generation, input) = (lifecycle.execution().unwrap().generation(), lifecycle.pending_inputs()[0].as_str().to_owned());
    let turn = format!("turn-{}", s.revision);
    must(s, Actor::System, Command::RecordRuntimeFacts { task_id: t(), generation, facts: vec![RuntimeObservation::TurnStarted { turn, input }] });
}

fn present(s: &mut DomainState, id: &str) -> Result<CommandOutcome, DomainError> {
    let targets = vec![DeliveryTarget::PullRequest { pr_id: PR.into(), head: HEAD.into() }];
    exec(s, node("a"), Command::PresentResult {
        checklist: vec![], attachments: vec![], task_id: t(), interaction_id: id.into(), body: "Done".into(),
        card: CardSpec::delivery("Review the result", &targets, true), targets, is_final: true, nothing_to_review: false,
    })
}

/// What the node was told of GitHub answering again: the input and the text of each.
fn told(s: &DomainState) -> Vec<(String, String)> {
    s.lifecycle_journal[&t()].iter().filter_map(|record| match record {
        LifecycleRecord::Told { input, text: Some(text), .. } if input.starts_with("github-answers:") => Some((input.clone(), text.clone())),
        _ => None,
    }).collect()
}

fn waits(s: &DomainState) -> bool {
    s.tasks[&t()].github_wait.is_some()
}

// spec: github-reads/delivery-wait/held-delivery-waits [unit]
#[test]
fn a_node_that_ends_its_turn_after_githubs_limit_held_its_delivery_waits_for_github() {
    let mut s = working();
    assert!(s.slots().contains(&"a".into()), "its turn takes a slot");
    let cards = s.interactions.len();
    hold(&mut s).unwrap();
    let ended = end_turn(&mut s);

    let LifecycleRecord::TurnEnded { wake, awaits, .. } = last(&s, "t") else { panic!("{:?}", last(&s, "t")) };
    assert_eq!((wake, awaits), (None, Some(TurnAwait::Github)), "no empty-turn wake");
    assert_eq!(s.live_state(&t()), Some(alondra_domain::LiveState::WaitingCapacity(alondra_domain::Capacity::Github)));
    let task = &s.tasks[&t()];
    assert_eq!(task.running_reason, Some(RunningReason::Github));
    assert!(s.slots().is_empty(), "it holds no working slot");
    assert_eq!(s.interactions.len(), cards, "no stall case and no card");
    assert!(!ended.effects.iter().any(|effect| matches!(effect, DomainEffect::NotifyUser { .. } | DomainEffect::NotifyOrchestrator { .. } | DomainEffect::NotifyAgent { .. })),
        "{:?}", ended.effects);
    let review = must(&mut s, Actor::System, Command::ReviewWaits);
    assert!(told(&s).is_empty() && waits(&s), "the wait holds while the limit lasts: {:?}", review.effects);
    assert_aggregate_rules(&s);
}

// spec: github-reads/delivery-wait/woken-once-on-the-first-good-read [unit]
#[test]
fn the_node_is_told_once_to_present_again_and_the_wait_ends_with_it() {
    let mut s = working();
    hold(&mut s).unwrap();
    end_turn(&mut s);
    for _ in 0..4 {
        github_answers(&mut s);
    }
    let told = told(&s);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].1.contains("GitHub answers again") && told[0].1.contains("d1") && told[0].1.contains("present_result"), "{told:?}");
    assert!(!waits(&s));
    assert_eq!(s.lifecycle_of(&t()).unwrap().pending_inputs().len(), 1, "one input waits for the node");
}

// spec: github-reads/delivery-wait/held-again-is-told-again [unit]
#[test]
fn a_delivery_held_back_a_second_time_waits_again_and_is_told_again() {
    let mut s = working();
    hold(&mut s).unwrap();
    hold(&mut s).unwrap();
    end_turn(&mut s);
    github_answers(&mut s);
    take_input(&mut s);
    hold(&mut s).unwrap();
    end_turn(&mut s);
    assert_eq!(s.live_state(&t()), Some(alondra_domain::LiveState::WaitingCapacity(alondra_domain::Capacity::Github)));
    github_answers(&mut s);
    let inputs: BTreeSet<String> = told(&s).into_iter().map(|(input, _)| input).collect();
    assert_eq!((told(&s).len(), inputs.len()), (2, 2), "once for each time it was held back: {inputs:?}");
}

// spec: github-reads/delivery-wait/delivery-ends-the-wait [unit]
#[test]
fn a_delivery_that_goes_through_ends_the_wait_and_the_node_is_told_nothing() {
    let mut s = working();
    hold(&mut s).unwrap();
    present(&mut s, "d1").unwrap();
    assert!(!waits(&s));
    github_answers(&mut s);
    assert!(told(&s).is_empty());
}

// spec: github-reads/delivery-wait/end-of-task-ends-the-wait [unit]
#[test]
fn a_task_the_user_cancels_takes_its_wait_with_it() {
    let mut s = working();
    hold(&mut s).unwrap();
    end_turn(&mut s);
    must(&mut s, user(), Command::CancelTask { task_id: t(), reason: None });
    assert!(!waits(&s));
    github_answers(&mut s);
    assert!(told(&s).is_empty());
    assert_eq!(hold(&mut s).unwrap_err().code, "task_not_active");
}

#[test]
fn a_wait_with_no_pull_request_left_to_read_is_dropped_and_its_node_goes_on() {
    let mut s = working();
    hold(&mut s).unwrap();
    end_turn(&mut s);
    must(&mut s, Actor::System, Command::ObservePrAddress {
        pr_id: PR.into(), read: PrRead::Address { repository: "owner/site".into() }, read_started_at: 1_000, verdict: PrAddressVerdict::NamesAnotherPr,
    });
    assert!(waits(&s));
    must(&mut s, user(), Command::DetachPr { pr_id: PR.into(), at: 2_000 });
    assert!(!waits(&s));
    assert_ne!(s.live_state(&t()), Some(alondra_domain::LiveState::WaitingCapacity(alondra_domain::Capacity::Github)));
}

#[test]
fn a_wait_lasts_while_the_only_pull_request_is_one_its_node_opened_and_nobody_read_yet() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    must(&mut s, Actor::System, Command::NotePrOpened { task_id: t(), host: "github.com".into(), repository: "owner/site".into(), number: 7 });
    hold(&mut s).unwrap();
    end_turn(&mut s);
    assert!(waits(&s));
    github_answers(&mut s);
    assert_eq!(told(&s).len(), 1);
}

#[test]
fn an_agent_that_may_not_present_the_result_leaves_the_task_without_a_wait() {
    let mut s = working();
    let refused = exec(&mut s, Actor::System, Command::RecordGithubWait { task_id: t(), agent_id: "b".into(), delivery: "d1".into() }).unwrap_err();
    assert_eq!(refused.code, "not_assigned");
    assert!(!waits(&s));
}

#[test]
fn work_that_passes_to_an_agent_of_another_role_leaves_the_wait_behind() {
    let mut s = super::validation_tests::validating();
    must(&mut s, Actor::System, Command::NotePrOpened { task_id: t(), host: "github.com".into(), repository: "owner/site".into(), number: 7 });
    must(&mut s, Actor::System, Command::RecordGithubWait { task_id: t(), agent_id: "c".into(), delivery: "d1".into() });
    assert!(waits(&s));
    must(&mut s, node("c"), Command::EndValidation { task_id: t(), findings: "The refund is not recorded".into() });
    assert!(super::validation_tests::handover(&s).is_some() && !waits(&s));
}

#[test]
fn only_alondra_records_and_ends_the_wait() {
    let mut s = working();
    for actor in [node("a"), user()] {
        assert!(exec(&mut s, actor.clone(), Command::RecordGithubWait { task_id: t(), agent_id: "a".into(), delivery: "d1".into() }).is_err());
        assert!(exec(&mut s, actor, Command::EndGithubWait { task_id: t() }).is_err());
    }
    assert!(!waits(&s));
}

#[derive(Clone, Debug)]
enum Step { Hold, EndTurn, TakeInput, GithubAnswers, Present, Close, Reopen, Cancel, Restart }

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        4 => Just(Step::Hold), 4 => Just(Step::EndTurn), 4 => Just(Step::TakeInput), 4 => Just(Step::GithubAnswers),
        1 => Just(Step::Present), 1 => Just(Step::Close), 1 => Just(Step::Reopen), 1 => Just(Step::Cancel), 2 => Just(Step::Restart),
    ]
}

fn observe(s: &mut DomainState, state: PrState) {
    let _ = exec(s, Actor::System, Command::ObservePrState { pr_id: PR.into(), head: HEAD.into(), base: "main".into(), state, merged_head: None });
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, failure_persistence: None, ..ProptestConfig::default() })]

    // spec: github-reads/delivery-wait/woken-once-on-the-first-good-read [unit]
    // spec: github-reads/delivery-wait/delivery-ends-the-wait [unit]
    // spec: github-reads/delivery-wait/end-of-task-ends-the-wait [unit]
    #[test]
    fn no_sequence_leaves_a_wait_in_a_task_that_ended_or_delivered_nor_tells_twice_for_one(steps in prop::collection::vec(step(), 1..40)) {
        let mut s = working();
        let mut held = 0;
        for (n, step) in steps.iter().enumerate() {
            let waited = waits(&s);
            let already = told(&s).len();
            match step {
                Step::Hold => held += usize::from(hold(&mut s).is_ok() && !waited),
                Step::EndTurn => {
                    let lifecycle = s.lifecycle_of(&t()).unwrap();
                    if let (Some(execution), Some(turn)) = (lifecycle.execution(), lifecycle.turn()) {
                        let (generation, turn) = (execution.generation(), turn.as_str().to_owned());
                        let _ = exec(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: t(), generation, turn, failure: None, failed: None });
                    }
                }
                Step::TakeInput => {
                    let lifecycle = s.lifecycle_of(&t()).unwrap();
                    if lifecycle.turn().is_none() && !lifecycle.pending_inputs().is_empty() && lifecycle.execution().is_some() {
                        let (generation, input) = (lifecycle.execution().unwrap().generation(), lifecycle.pending_inputs()[0].as_str().to_owned());
                        let _ = exec(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: t(), generation,
                            facts: vec![RuntimeObservation::TurnStarted { turn: format!("next-{n}"), input }] });
                    }
                }
                Step::GithubAnswers => {
                    github_answers(&mut s);
                    prop_assert_eq!(told(&s).len(), already + usize::from(waited), "a wait that ends is told: {:?}", steps);
                    prop_assert!(!waits(&s));
                }
                Step::Present => if present(&mut s, &format!("d-{n}")).is_ok() {
                    prop_assert!(!waits(&s), "a delivery that went through waits for nothing: {:?}", steps);
                },
                Step::Close => observe(&mut s, PrState::Closed),
                Step::Reopen => observe(&mut s, PrState::Open),
                Step::Cancel => {
                    let _ = exec(&mut s, user(), Command::CancelTask { task_id: t(), reason: None });
                }
                Step::Restart => {
                    s = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
                    s.derive_loaded_states();
                }
            }
            let task = &s.tasks[&t()];
            let ended = task.closing() || task.ending.is_some();
            prop_assert!(!waits(&s) || !ended, "a task that ended waits for nothing: {:?}", steps);
            let shown = s.live_state(&t()) == Some(alondra_domain::LiveState::WaitingCapacity(alondra_domain::Capacity::Github));
            prop_assert!(!shown || waits(&s), "a task shows a wait it no longer has: {:?}", steps);
            let lifecycle = s.lifecycle_of(&t()).unwrap();
            let resting_on_it = lifecycle.awaits() == Some(&alondra_domain::Await::Github);
            prop_assert!(ended || !resting_on_it || waits(&s), "nothing would wake the node of an open task: {:?}", steps);
            let told = told(&s);
            let inputs: BTreeSet<&String> = told.iter().map(|(input, _)| input).collect();
            prop_assert_eq!(told.len(), inputs.len(), "one wait tells once: {:?}", steps);
            prop_assert!(told.len() <= held, "{} told for {} waits: {:?}", told.len(), held, steps);
        }
    }
}
