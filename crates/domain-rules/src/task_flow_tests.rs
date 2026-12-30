//! The task flow, the rules suite of the component `task-flow`: a task without stages proposes and
//! validates its own specs, a task that continues another takes over its work, a cancel or a close
//! ends a task, and what the component's rules may reach.
use super::lifecycle_tests::{assert_aggregate_rules, deliver, exec, last, must, node, sdk_turn, task, user, world};
use super::spec_tests::{admit, answer, begin, implementing, told, PARTIAL_PATH};
use super::specs_tests::{changes, Mem, REFUNDS, REFUNDS_PATH, SETTINGS};
use super::validation_tests::{hand_over, handover, validating, validation};
use super::*;
use crate::spec_card::{AMENDMENT_PREFIX, APPROVE, REJECT, VALIDATE_AGAIN};
use crate::specs;
use std::collections::{BTreeMap, BTreeSet};

mod approved_specs_tests;
mod delivered_prs_tests;
mod delivery_coverage_tests;
mod kept_components_tests;
mod merged_delivery_tests;
mod node_stall_tests;
mod own_decisions_tests;
mod pr_records_tests;
mod probata_delivery_tests;
mod requested_changes_tests;
mod spec_decisions_tests;
mod specs_without_stages_tests;
mod task_cancel_tests;
mod task_flow_tests;
mod task_ownership_tests;
mod validation_rounds_tests;
mod validation_verdicts_tests;

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const BASE: &str = "1111111111111111111111111111111111111111";
const PR: &str = "github.com/example/repo#7";
const WORKTREE: &str = "/repo/.claude/worktrees/t";
pub(super) const FULL: &str = "billing.refunds/full";

fn orchestrator() -> Actor {
    Actor::Orchestrator { generation: 0 }
}
pub(super) fn the(s: &DomainState, id: &str) -> Task {
    s.tasks[&TaskId::from(id)].clone()
}

// ---- A task without stages proposes and validates its own specs ----

/// What the agent writes of refunds: a full refund now pays 40 EUR.
pub(super) fn refunds() -> String {
    REFUNDS.replace("receives 30 EUR", "receives 40 EUR")
}
/// Task `t` without stages, its first agent `a` at work.
pub(super) fn unstaged() -> DomainState {
    let mut s = world();
    task(&mut s, "t", None);
    must(&mut s, Actor::System, Command::RecordTaskStages { task_id: "t".into(), staged: false, reason: "Simple work".into(), selections: BTreeMap::new() });
    admit(&mut s, "a", 1);
    s
}
pub(super) fn proposal(text: &str) -> Command {
    let entries = [(REFUNDS_PATH, Some(text))];
    let check = specs::check(&Mem::project(), &changes(&entries), &specs::NoImages);
    Command::ProposeSpecs { task_id: "t".into(), level: SpecLevel::Light, files: vec![SpecFile::of(REFUNDS_PATH.into(), Some(text.into()))], check, summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) }
}
pub(super) fn plan_card() -> Command {
    let body = "# Refunds pay 40 EUR\n\nA full refund pays 40 EUR.\n\nIt paid 30 EUR.\n\nPartial refunds stay as they are.\n\n- [ ] Pay 40 EUR on a full refund (billing.refunds/full)\n";
    let card = CardSpec::new(CardKind::Review, "Review the plan").content(ContentKind::Plan, body);
    Command::RecordDecisionRequest { task_id: "t".into(), generation: 1, epoch: 7, hold: Hold::Plan, tool: Some("plan".into()), input: serde_json::json!({}), mcp_server: None,
        prompt: DecisionPrompt::Card { body: body.into(), options: Hold::Plan.options_offering(false), card } }
}
pub(super) fn plan_id() -> InteractionId {
    decision_card_id(&"t".into(), 1, 7)
}
/// `unstaged`, whose agent proposed the refunds it wrote and presented its plan.
pub(super) fn proposed() -> DomainState {
    let mut s = unstaged();
    must(&mut s, node("a"), proposal(&refunds()));
    must(&mut s, Actor::System, plan_card());
    s
}
/// `proposed`, with the plan approved and its specs written into the worktree.
pub(super) fn approved() -> DomainState {
    let mut s = proposed();
    answer(&mut s, plan_id(), Hold::APPROVE, None).unwrap();
    must(&mut s, Actor::System, Command::RecordDecisionSettled { task_id: "t".into(), generation: 1, epoch: 7 });
    let due = the(&s, "t").specs.due();
    must(&mut s, Actor::System, Command::RecordSpecsWritten { task_id: "t".into(), written: due.iter().map(|(path, text)| (path.clone(), specs::fingerprint(text.as_ref()))).collect() });
    s
}
fn item(subject: &str, kind: ValidationKind) -> ValidationItem {
    ValidationItem { subject: subject.into(), kind, inputs: format!("sha256:{subject}-{}", kind.as_str()) }
}
pub(super) fn ready() -> Command {
    Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items: vec![item(FULL, ValidationKind::Adequate)], scope: vec![], unpassed: vec![], own_decisions: None, language: None }
}
pub(super) fn record(verdict: ValidationVerdict) -> Command {
    Command::RecordValidation {
        task_id: "t".into(), subject: FULL.into(), check: ValidationKind::Adequate, verdict,
        reasoning: Some("The test asserts the refunded amount".into()), nearest_wrong: Some("Refunding 30 EUR".into()),
        output: None, evidence: vec![], inputs: format!("sha256:{FULL}-adequate"), listed: None, head: None,
    }
}
/// What Alondra read of the worktree's commit before a delivery, with what the engine lists there.
fn reading(owed: Vec<ValidationItem>) -> Command {
    Command::RecordCommitReading { task_id: "t".into(), reading: CommitReading {
        commit: HEAD.into(), worktree: true, specs: true, owed, problems: vec![], since: None, changed: vec![],
        base: Some(BASE.into()), tip: None, pr_base: None, default_branch: Some("main".into()), spec_changes: vec![], uncovered: vec![], uncovered_count: 0, rejected: vec![], repository: None, merged: None, shared_ledger: None,
    } }
}
fn present(id: &str) -> Command {
    let targets = vec![DeliveryTarget::Text { text: "Done".into() }];
    Command::PresentResult {
        attachments: vec![], task_id: "t".into(), interaction_id: id.into(), body: "Full refunds pay 40 EUR".into(),
        card: CardSpec::delivery("Review the result", &targets, true), targets, is_final: true, nothing_to_review: false, checklist: vec![],
    }
}
fn runs(s: &DomainState) -> usize {
    the(s, "t").stages.runs.len()
}

#[test]
fn only_the_first_agent_of_a_task_without_stages_is_told_the_rule_on_specs() {
    let mission = "Make full refunds pay 40 EUR";
    assert_eq!(unstaged_mission(mission, false, false, Some(SETTINGS.as_bytes())), mission, "only the first agent is told: a later one resumes its context");
    assert_eq!(unstaged_mission(mission, true, true, Some(SETTINGS.as_bytes())), mission, "a task in stages is told as its author instead");
}

const LEGACY: &str = "legacy/owned-file";

/// `unstaged`, whose agent opened pull request `pr` at `HEAD`, which Alondra read as a commit
/// of a project that uses specs (or does not, when `specs` is false) with `owed` listed on it.
fn unstaged_with_pr(specs: bool, owed: Vec<ValidationItem>) -> DomainState {
    let mut s = unstaged();
    must(&mut s, node("a"), Command::RegisterPr { task_id: "t".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "owner/repo".into(),
        number: 1, head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
    must(&mut s, Actor::System, Command::RecordCommitReading { task_id: "t".into(), reading: CommitReading {
        commit: HEAD.into(), worktree: false, specs, owed, problems: vec![], since: None, changed: vec![],
        base: Some(BASE.into()), tip: Some(BASE.into()), pr_base: Some("main".into()), default_branch: Some("main".into()), spec_changes: vec![], uncovered: vec![], uncovered_count: 0, rejected: vec![], repository: None, merged: None, shared_ledger: None,
    } });
    s
}

fn present_unstaged_pr(id: &str) -> Command {
    match present_pr(id, HEAD) {
        Command::PresentResult { task_id, interaction_id, body, card, targets, is_final, nothing_to_review, attachments, .. } =>
            Command::PresentResult { task_id, interaction_id, body, card, targets, is_final, nothing_to_review, attachments, checklist: vec![] },
        other => other,
    }
}

/// The commit Alondra read of the pull request once the agent of `unstaged` committed its ledger.
const LEDGER: &str = "fedcba9876543210fedcba9876543210fedcba98";

// ---- The agent working on a task hears of each decision on its specs once ----

const ZERO: &str = "A refund of zero is not covered";

/// The approved partial refunds of `implementing` with the scenario a refund of zero adds.
fn with_zero(s: &DomainState) -> (String, SpecCheck) {
    let approved = crate::specs_tests::text(&the(s, "t").specs.approved.expect("approved").files, PARTIAL_PATH).unwrap().to_owned();
    let zero = format!("{approved}\n  @id:zero\n  Scenario: Nothing to refund\n    Given a paid order of 30 EUR\n    When 0 EUR are refunded\n    Then the refund is refused\n");
    let check = specs::check(&Mem::project().with(PARTIAL_PATH, &approved), &changes(&[(PARTIAL_PATH, Some(&zero))]), &specs::NoImages);
    (zero, check)
}
/// `implementing`, whose implementer `b` asked for a change its new author `c` drafted; the change
/// of role back to the implementer is owed and has not started. The change's card.
fn drafted_change() -> (DomainState, InteractionId) {
    let mut s = implementing();
    must(&mut s, node("b"), Command::RequestSpecChange { task_id: "t".into(), reason: ZERO.into() });
    begin(&mut s, "stage-2").unwrap();
    must(&mut s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 2, resumes: false, ended_work: vec![], by_alondra: true, end: None });
    admit(&mut s, "c", 3);
    let (zero, check) = with_zero(&s);
    must(&mut s, node("c"), Command::ProposeAmendment { task_id: "t".into(), amendment_id: "a1".into(), files: vec![SpecFile::of(PARTIAL_PATH.into(), Some(zero.as_str().into()))], check, summary: crate::specs_tests::plain_summary() });
    (s, InteractionId(format!("{AMENDMENT_PREFIX}t-a1")))
}
/// The change of role back to the implementer starts: the author's execution ends, and the new
/// implementer's packet may already be written.
fn handover_started(s: &mut DomainState) {
    begin(s, "stage-3").unwrap();
    must(s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 3, resumes: false, ended_work: vec![], by_alondra: true, end: None });
}
fn write_due(s: &mut DomainState) {
    let due = the(s, "t").specs.due();
    assert!(!due.is_empty(), "approved files are owed");
    must(s, Actor::System, Command::RecordSpecsWritten { task_id: "t".into(), written: due.iter().map(|(path, text)| (path.clone(), specs::fingerprint(text.as_ref()))).collect() });
}
/// The messages queued for the task that hold `text`.
fn told_with(s: &DomainState, text: &str) -> Vec<String> {
    told(s).into_iter().filter(|said| said.contains(text)).collect()
}

// ---- A task that continues another takes over its work ----

/// Task `t`, at work in its worktree on branch `worktree-t`, with its open pull request #7.
fn with_pr() -> DomainState {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    must(&mut s, Actor::System, Command::RecordTaskWorktree { task_id: "t".into(), path: WORKTREE.into(), origin: WorktreeOrigin::Task, branch: Some("worktree-t".into()) });
    must(&mut s, node("a"), Command::RegisterPr {
        task_id: "t".into(), pr_id: PR.into(), host: "github.com".into(), repository: "example/repo".into(), number: 7,
        head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
    });
    s
}
fn continuation(request: &str) -> Command {
    Command::CreateTask { priority: Default::default(),
        task_id: "t2".into(), request_id: request.into(), title: "Task t2".into(), agent_id: None, review_prs: false,
        dependencies: BTreeSet::new(), stack: None, launch: Some(LaunchPlan::new("node", WORKTREE)), plan_items: None, continues: Some("t".into()),
    }
}
fn owner(s: &DomainState) -> TaskId {
    s.pull_requests[&PrId::from(PR)].task_id.clone()
}
/// `with_pr`, continued by `t2`.
fn continued() -> DomainState {
    let mut s = with_pr();
    must(&mut s, orchestrator(), continuation("r"));
    s
}
fn cancel(s: &mut DomainState, actor: Actor) -> CommandOutcome {
    let outcome = must(s, actor, Command::CancelTask { task_id: "t".into(), reason: None });
    must(s, Actor::System, Command::ReleaseTaskWorktree { task_id: "t".into(), path: WORKTREE.into(), end: WorktreeEnd::HandedOver });
    must(s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: None });
    outcome
}
/// `continued`, as version 0.3.72 left it: the continuation holds the worktree, and the pull
/// request still belongs to the original.
fn continued_by_an_older_version() -> DomainState {
    let mut s = continued();
    let pr = PrId::from(PR);
    s.pull_requests.get_mut(&pr).unwrap().task_id = "t".into();
    s.tasks.get_mut(&TaskId::from("t")).unwrap().pr_id = Some(pr.clone());
    s.tasks.get_mut(&TaskId::from("t2")).unwrap().pr_id = None;
    s.pr_task_history.remove(&pr);
    s
}

const UNIT: &str = "billing/unit";

/// Task `id` of the same request as `t`, whose validator recorded `billing/unit` met at
/// `sha256:unit`, continuing `continues`.
fn validated_task(s: &mut DomainState, id: &str, continues: Option<&str>) {
    let request = the(s, "t").request_id.clone();
    must(s, orchestrator(), Command::CreateTask { priority: Default::default(),
        task_id: id.into(), request_id: request, title: format!("Task {id}"), agent_id: None, review_prs: false,
        dependencies: BTreeSet::new(), stack: None, launch: Some(LaunchPlan::new("node", "/repo/other")), plan_items: None, continues: None,
    });
    let task = s.tasks.get_mut(&TaskId::from(id)).unwrap();
    task.continues = continues.map(TaskId::from);
    task.validation.push_record(ValidationRecord { subject: UNIT.into(), kind: ValidationKind::Suite, inputs: "sha256:unit".into(), verdict: ValidationVerdict::Met,
        round: 1, generation: 1, reasoning: None, nearest_wrong: None, output: Some("1 passed".into()), evidence: vec![], revision: 1 });
}
/// Task `t` without stages and with approved specs, continuing `continues` with no validation
/// of its own, and the commit of its worktree, whose ledger holds `billing/unit` met at its
/// fingerprint: the engine lists nothing there.
fn continuing(s: &mut DomainState, continues: Option<&str>) {
    s.tasks.get_mut(&TaskId::from("t")).unwrap().continues = continues.map(TaskId::from);
    assert!(the(s, "t").validation.records.is_empty() && the(s, "t").gated());
    must(s, Actor::System, reading(vec![]));
    assert!(the(s, "t").validation.readings.last().is_some_and(|read| read.owed.is_empty() && read.problems.is_empty()), "the engine lists nothing on the commit");
}
/// `present`, marking the approved plan's only point done with the delivered commit.
fn present_done(id: &str) -> Command {
    let Command::PresentResult { attachments, task_id, interaction_id, body, card, targets, is_final, nothing_to_review, .. } = present(id) else { unreachable!() };
    let checklist = vec![ChecklistMark { item: "1".into(), evidence: vec![Evidence { kind: EvidenceKind::Commit, value: HEAD.into(), detail: None }] }];
    Command::PresentResult { attachments, task_id, interaction_id, body, card, targets, is_final, nothing_to_review, checklist }
}
fn delivered(s: &DomainState) {
    assert_eq!(the(s, "t").final_presentation, Some("result-1".into()));
    assert!(s.interactions.get(&InteractionId::from("result-1")).is_some_and(|card| s.open(card)), "its card reaches the user");
}

#[test]
fn a_cycle_of_continuations_in_stored_data_ends_the_search_for_a_record() {
    let mut s = approved();
    validated_task(&mut s, "t-b", Some("t"));
    s.tasks.get_mut(&TaskId::from("t-b")).unwrap().validation.records.clear();
    continuing(&mut s, Some("t-b"));
    assert_eq!(s.validation_record(&"t".into(), UNIT, ValidationKind::Suite, "sha256:unit").map(|record| record.verdict), None, "the walk ends at a task already seen");
    must(&mut s, node("a"), present_done("result-1"));
    delivered(&s);
}

// ---- A validator hands back validated work it cannot deliver ----

const C1: &str = "c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1";
const C2: &str = "c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2";
const PART: &str = "billing.partial/part";
const LIB: &str = "crates/billing/src/lib.rs";
const CONFLICT: &str = "The pull request conflicts with main in crates/billing/src/lib.rs";

fn round_items() -> Vec<ValidationItem> {
    vec![item(PART, ValidationKind::Adequate), item(UNIT, ValidationKind::Suite)]
}
fn judged(subject: &str, kind: ValidationKind, verdict: ValidationVerdict) -> Command {
    Command::RecordValidation {
        task_id: "t".into(), subject: subject.into(), check: kind, verdict,
        reasoning: Some("The test asserts the refunded amount".into()), nearest_wrong: (kind == ValidationKind::Adequate).then(|| "Refunding 10 EUR twice".into()),
        output: kind.run().then(|| "test result: ok. 12 passed".into()), evidence: vec![],
        inputs: format!("sha256:{subject}-{}", kind.as_str()), listed: None, head: None,
    }
}
/// The change of role the task owes runs: its execution ends and `agent` takes over.
fn next_stage(s: &mut DomainState, agent: &str, generation: u64) {
    begin(s, &format!("stage-{generation}")).unwrap();
    must(s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: generation - 1, resumes: false, ended_work: vec![], by_alondra: true, end: None });
    admit(s, agent, generation);
}
/// A task in stages whose implementer `b` handed over commit `C1` of its pull request, and whose
/// validator `c` works on round 1.
fn staged_validating() -> DomainState {
    let mut s = implementing();
    must(&mut s, node("b"), Command::RegisterPr { task_id: "t".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "owner/repo".into(),
        number: 1, head: C1.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
    must(&mut s, node("b"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: C1.into(), items: round_items(), scope: vec![], unpassed: vec![], own_decisions: None, language: None });
    next_stage(&mut s, "c", 3);
    s
}
fn meet_all(s: &mut DomainState, validator: &str) {
    must(s, node(validator), judged(PART, ValidationKind::Adequate, ValidationVerdict::Met));
    must(s, node(validator), judged(UNIT, ValidationKind::Suite, ValidationVerdict::Met));
}
/// `validator` records every validation of its round met and ends it with `CONFLICT`.
fn block(s: &mut DomainState, validator: &str) {
    meet_all(s, validator);
    must(s, node(validator), Command::EndValidation { task_id: "t".into(), findings: CONFLICT.into() });
}
/// What Alondra read of `commit` of the pull request, where the engine lists `owed`, with
/// `changed` since `C1`.
fn pr_reading(commit: &str, owed: Vec<ValidationItem>, changed: Vec<String>) -> Command {
    Command::RecordCommitReading { task_id: "t".into(), reading: CommitReading {
        commit: commit.into(), worktree: false, specs: true, owed, problems: vec![], since: Some(C1.into()), changed,
        base: Some(BASE.into()), tip: Some(BASE.into()), pr_base: Some("main".into()), default_branch: Some("main".into()), spec_changes: vec![], uncovered: vec![], uncovered_count: 0, rejected: vec![], repository: None, merged: None, shared_ledger: None,
    } }
}
/// The pull request received `head`.
fn pushed(s: &mut DomainState, head: &str) {
    must(s, Actor::System, Command::ObservePrState { pr_id: "pr".into(), head: head.into(), base: "main".into(), state: PrState::Open, merged_head: None });
}
fn present_pr(id: &str, head: &str) -> Command {
    let targets = vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: head.into() }];
    Command::PresentResult {
        attachments: vec![], task_id: "t".into(), interaction_id: id.into(), body: "Partial refunds work".into(),
        card: CardSpec::delivery("Review the result", &targets, true), targets, is_final: true, nothing_to_review: false,
        checklist: vec![ChecklistMark { item: "1".into(), evidence: vec![Evidence { kind: EvidenceKind::Scenario, value: PART.into(), detail: None }] }],
    }
}

/// `present`, with the approved plan's only point marked done by the scenario it implements.
fn present_marked(id: &str) -> Command {
    let mut delivery = present(id);
    if let Command::PresentResult { checklist, .. } = &mut delivery {
        *checklist = vec![ChecklistMark { item: "1".into(), evidence: vec![Evidence { kind: EvidenceKind::Scenario, value: FULL.into(), detail: None }] }];
    }
    delivery
}
/// What Alondra read of `commit` of the worktree, where the engine lists nothing, with `since`.
fn nothing_listed_at(commit: &str, since: Option<&str>) -> Command {
    let Command::RecordCommitReading { task_id, mut reading } = reading(vec![]) else { unreachable!() };
    reading.commit = commit.into();
    reading.since = since.map(str::to_owned);
    Command::RecordCommitReading { task_id, reading }
}

#[test]
fn a_validators_delivery_is_not_refused_for_changes_after_its_pull_request_merged() {
    let mut s = staged_validating();
    meet_all(&mut s, "c");
    pushed(&mut s, C2);
    must(&mut s, Actor::System, pr_reading(C2, vec![], vec![LIB.into()]));
    s.pull_requests.get_mut(&"pr".into()).unwrap().state = PrState::Merged;
    let delivery = exec(&mut s, node("c"), present_pr("result-1", C2));
    assert_ne!(delivery.err().map(|refused| refused.code), Some("changed_after_validation".into()));
}

// ---- Cancelling or closing a task ends it ----

const PR_HEAD: &str = "2222222222222222222222222222222222222222";
const CLOSED_LINE: &str = "Task t is cancelled; Alondra closes its pull request example/repo#7 on GitHub.";

/// The staged task `t` of `implementing`, its implementer `b` at work in its worktree with its open
/// pull request example/repo#7.
fn staged_with_pr() -> DomainState {
    let mut s = implementing();
    must(&mut s, Actor::System, Command::RecordTaskWorktree { task_id: "t".into(), path: WORKTREE.into(), origin: WorktreeOrigin::Task, branch: Some("worktree-t".into()) });
    must(&mut s, node("b"), Command::RegisterPr {
        task_id: "t".into(), pr_id: PR.into(), host: "github.com".into(), repository: "example/repo".into(), number: 7,
        head: PR_HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
    });
    s
}
fn staged_item(subject: &str, kind: ValidationKind) -> ValidationItem {
    ValidationItem { subject: subject.into(), kind, inputs: format!("sha256:{subject}-{}", kind.as_str()) }
}
fn staged_items() -> Vec<ValidationItem> {
    vec![staged_item("billing/unit", ValidationKind::Suite), staged_item("billing.partial/part", ValidationKind::Adequate)]
}
/// `staged_with_pr`, whose implementer said its work is ready: the task owes a new validator.
fn owes_validator() -> DomainState {
    let mut s = staged_with_pr();
    must(&mut s, node("b"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items: staged_items(), scope: vec!["README.md".into()], unpassed: vec![], own_decisions: None, language: None });
    s
}
fn pending_input(s: &DomainState) -> String {
    s.lifecycle_of(&"t".into()).unwrap().pending_inputs().first().map(|input| input.as_str().to_owned()).expect("an input to start a turn with")
}
fn start_turn(s: &mut DomainState, generation: u64, turn: &str) {
    let input = pending_input(s);
    must(s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation, facts: vec![RuntimeObservation::TurnStarted { turn: turn.into(), input: input.into() }] });
}
/// `owes_validator`, with the change of role run: the validator `c` works on round 1.
fn in_validation() -> DomainState {
    let mut s = owes_validator();
    begin(&mut s, "stage-3").unwrap();
    must(&mut s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 2, resumes: false, ended_work: vec![], by_alondra: true, end: None });
    admit(&mut s, "c", 3);
    let input = pending_input(&s);
    must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation: 3, facts: vec![
        RuntimeObservation::ResourceAvailable, RuntimeObservation::TurnStarted { turn: "turn-v".into(), input: input.into() }] });
    s
}
fn judge(subject: &str, kind: ValidationKind) -> Command {
    Command::RecordValidation {
        task_id: "t".into(), subject: subject.into(), check: kind, verdict: ValidationVerdict::Met,
        reasoning: kind.judgment().then(|| "The test asserts the refunded amount".into()),
        nearest_wrong: (kind == ValidationKind::Adequate).then(|| "Refunding 10 EUR twice".into()),
        output: (kind == ValidationKind::Suite).then(|| "test result: ok. 12 passed".into()),
        evidence: vec![], inputs: format!("sha256:{subject}-{}", kind.as_str()), listed: None, head: None,
    }
}
/// `in_validation`, with every validation of round 1 met and the pull request not delivered yet.
fn validated() -> DomainState {
    let mut s = in_validation();
    for item in staged_items() {
        must(&mut s, node("c"), judge(&item.subject, item.kind));
    }
    s
}
/// `in_validation`, whose validator took every input waiting for it: the turn it runs, whose name
/// it returns, is the last that has something to read.
fn validator_with_nothing_waiting() -> (DomainState, String) {
    let mut s = in_validation();
    let mut turn = "turn-v".to_owned();
    for n in 0.. {
        if s.lifecycle_of(&"t".into()).unwrap().pending_inputs().is_empty() {
            break;
        }
        must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 3, turn: turn.clone(), failure: None, failed: None });
        turn = format!("turn-v-{n}");
        start_turn(&mut s, 3, &turn);
    }
    (s, turn)
}
/// `validated`, with the pull request delivered: it waits for the user on its delivery card.
fn delivered_staged() -> DomainState {
    let mut s = delivered_staged_mid_turn();
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 3, turn: "turn-v".into(), failure: None, failed: None });
    s
}
/// `delivered_staged`, with the turn that presented the delivery still to end.
fn delivered_staged_mid_turn() -> DomainState {
    let mut s = validated();
    must(&mut s, Actor::System, Command::RecordCommitReading { task_id: "t".into(), reading: CommitReading {
        commit: PR_HEAD.into(), worktree: false, specs: true, owed: vec![], problems: vec![], since: Some(HEAD.into()), changed: vec![],
        base: Some(HEAD.into()), tip: Some(HEAD.into()), pr_base: Some("main".into()), default_branch: Some("main".into()), spec_changes: vec![], uncovered: vec![], uncovered_count: 0, rejected: vec![], repository: None, merged: None, shared_ledger: None } });
    let targets = vec![DeliveryTarget::PullRequest { pr_id: PR.into(), head: PR_HEAD.into() }];
    must(&mut s, node("c"), Command::PresentResult {
        attachments: vec![], task_id: "t".into(), interaction_id: "validated".into(), body: "Partial refunds work".into(),
        card: CardSpec::delivery("Review the result", &[], true), targets, is_final: true, nothing_to_review: false,
        checklist: vec![ChecklistMark { item: "1".into(), evidence: vec![Evidence { kind: EvidenceKind::Scenario, value: "billing.partial/part".into(), detail: None }] }],
    });
    s
}
/// The node of execution `generation`, at work on `turn`, stops with nothing that explains its next
/// step, and again on each wake, until Alondra opens a case for the orchestrator.
fn stall(s: &mut DomainState, generation: u64, turn: &str) -> InteractionId {
    let case = |s: &DomainState| s.interactions.values().find(|i| is_stall_case(i) && s.open(i)).map(|i| i.id.clone());
    must(s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation, turn: turn.into(), failure: None, failed: None });
    for n in 1..=2 * alondra_domain::EMPTY_TURN_WAKES + 2 {
        if let Some(case) = case(s) {
            return case;
        }
        let again = format!("{turn}-again-{n}");
        start_turn(s, generation, &again);
        must(s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation, turn: again, failure: None, failed: None });
    }
    case(s).expect("an open stall case")
}
fn cancel_t(s: &mut DomainState) -> Result<CommandOutcome, DomainError> {
    exec(s, orchestrator(), Command::CancelTask { task_id: "t".into(), reason: None })
}
fn closes_the_pr(s: &DomainState) {
    assert_eq!(the(s, "t").ending, Some(TaskEnding::Cancelling));
    assert_eq!(the(s, "t").open_pr, Some(OpenPrPending::Close { comment: "Cancelled in Alondra: Task t".into() }));
}
fn delivery_cards(s: &DomainState) -> usize {
    s.interactions.values().filter(|i| i.system_card == Some(SystemCard::OpenPrDelivery)).count()
}
fn user_cards(s: &DomainState) -> BTreeSet<InteractionId> {
    s.interactions.values().filter(|i| i.recipient == Recipient::User).map(|i| i.id.clone()).collect()
}

/// The node of execution `generation`, at work on `turn`, stops again and again: Alondra wakes it,
/// the orchestrator instructs it on each case, until it stops past the limit and the task waits
/// for the user on the card of a stopped node.
fn stopped_past_the_limit(s: &mut DomainState, generation: u64, turn: &str) -> InteractionId {
    let stopped = |s: &DomainState| s.interactions.values().find(|i| is_stopped_card(i) && s.open(i)).map(|i| i.id.clone());
    let mut turn = turn.to_owned();
    for n in 0..STALL_ATTEMPTS {
        let case = stall(s, generation, &turn);
        must(s, orchestrator(), Command::SettleStall { case_id: case, task_id: "t".into(), outcome: StallOutcome::Instruct { text: "Run the suites".into() } });
        turn = format!("instructed-{n}");
        start_turn(s, generation, &turn);
    }
    must(s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation, turn: turn.clone(), failure: None, failed: None });
    for n in 1..=alondra_domain::EMPTY_TURN_WAKES + 1 {
        if let Some(card) = stopped(s) {
            return card;
        }
        let again = format!("{turn}-again-{n}");
        start_turn(s, generation, &again);
        must(s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation, turn: again, failure: None, failed: None });
    }
    stopped(s).expect("the card of a node that stopped past the limit")
}
fn options(s: &DomainState, card: &InteractionId) -> Vec<String> {
    let InteractionPayload::Question { options, .. } = &s.interactions[card].payload else { panic!("a question") };
    options.iter().map(|option| option.id.clone()).collect()
}
const LAST_WORDS: &str = "I cannot run the suites: the disk is full";
/// `in_validation`, whose validator said `LAST_WORDS` and then kept stopping past the limit.
fn validator_stopped_past_the_limit() -> (DomainState, InteractionId) {
    let mut s = in_validation();
    must(&mut s, Actor::System, Command::RecordLastWords { agent_id: "c".into(), text: LAST_WORDS.into() });
    let card = stopped_past_the_limit(&mut s, 3, "turn-v");
    (s, card)
}

fn choose(s: &mut DomainState, card: &InteractionId, option: &str, text: Option<&str>) {
    let inputs = text.map(|text| BTreeMap::from([(ANSWER_TEXT.to_owned(), InputValue::Text(text.into()))])).unwrap_or_default();
    must(s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card.clone(), option_id: option.into(), inputs });
}

/// `in_validation`, whose validator ends its turn empty while the disk has no room for one more build.
fn validator_stopped_with_a_short_disk() -> DomainState {
    let (mut s, turn) = validator_with_nothing_waiting();
    must(&mut s, Actor::System, Command::RecordDiskRoom { short: true });
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 3, turn, failure: None, failed: None });
    s
}
fn woken_with(s: &DomainState) -> String {
    let LifecycleRecord::TurnEnded { wake: Some(_), text: Some(text), awaits: None, .. } = last(s, "t") else { panic!("woken: {:?}", last(s, "t")) };
    text
}

// ---- What the rules may reach ----

/// Each file the component owns, by its path in the repository.
const OWNED: [(&str, &str); 20] = [
    ("crates/domain-rules/src/rules/pr_identity.rs", include_str!("rules/pr_identity.rs")),
    ("crates/domain-model/src/specs.rs", include_str!("../../domain-model/src/specs.rs")),
    ("crates/domain-model/src/requested_changes.rs", include_str!("../../domain-model/src/requested_changes.rs")),
    ("crates/domain-rules/src/rules/requested_changes.rs", include_str!("rules/requested_changes.rs")),
    ("crates/domain-rules/src/rules/spec_rules.rs", include_str!("rules/spec_rules.rs")),
    ("crates/domain-rules/src/rules/validation_rules.rs", include_str!("rules/validation_rules.rs")),
    ("crates/domain-rules/src/rules/continuation_rules.rs", include_str!("rules/continuation_rules.rs")),
    ("crates/domain-rules/src/rules/stall.rs", include_str!("rules/stall.rs")),
    ("crates/domain-rules/src/rules/open_pr.rs", include_str!("rules/open_pr.rs")),
    ("crates/domain-rules/src/stage_rules.rs", include_str!("stage_rules.rs")),
    ("crates/domain-model/src/stages.rs", include_str!("../../domain-model/src/stages.rs")),
    ("crates/domain-model/src/delivery_validation.rs", include_str!("../../domain-model/src/delivery_validation.rs")),
    ("crates/domain-model/src/checks/open_pr.rs", include_str!("../../domain-model/src/checks/open_pr.rs")),
    ("crates/domain-model/src/checks/stall.rs", include_str!("../../domain-model/src/checks/stall.rs")),
    ("crates/domain-model/src/checks/contradiction.rs", include_str!("../../domain-model/src/checks/contradiction.rs")),
    ("crates/domain-model/src/checks/spec_rules.rs", include_str!("../../domain-model/src/checks/spec_rules.rs")),
    ("crates/domain-model/src/validation.rs", include_str!("../../domain-model/src/validation.rs")),
    ("crates/engine-ports/src/spec_reading.rs", include_str!("../../engine-ports/src/spec_reading.rs")),
    ("crates/daemon-server/src/validation_checks.rs", include_str!("../../daemon-server/src/validation_checks.rs")),
    ("crates/engine-github/src/pr_identity.rs", include_str!("../../engine-github/src/pr_identity.rs")),
];

// ---- A delivery that changes a file no spec covers is not presented ----

/// What Alondra read of the pull request's commit `commit`: `uncovered` are the files it changed
/// that no spec covers, `count` how many there are in all.
fn covering(commit: &str, specs: bool, uncovered: Vec<String>, count: u32, spec_changes: Vec<SpecFileChange>) -> Command {
    Command::RecordCommitReading { task_id: "t".into(), reading: CommitReading {
        commit: commit.into(), worktree: false, specs, owed: vec![], problems: vec![], since: None, changed: vec![],
        base: Some(BASE.into()), tip: Some(BASE.into()), pr_base: Some("main".into()), default_branch: Some("main".into()), spec_changes, uncovered, uncovered_count: count, rejected: vec![], repository: None, merged: None, shared_ledger: None,
    } }
}
fn present_pull_request(id: &str, pr: &str, head: &str) -> Command {
    let targets = vec![DeliveryTarget::PullRequest { pr_id: pr.into(), head: head.into() }];
    Command::PresentResult {
        attachments: vec![], task_id: "t".into(), interaction_id: id.into(), body: "Refunds pay 40 EUR".into(),
        card: CardSpec::delivery("Review the result", &targets, true), targets, is_final: true, nothing_to_review: false, checklist: vec![],
    }
}
fn without_spec(paths: &[&str]) -> (Vec<String>, u32) {
    (paths.iter().map(|path| (*path).to_owned()).collect(), paths.len() as u32)
}
fn files_without_spec(check: DeliveryCheck) -> (Vec<String>, u32) {
    match check {
        DeliveryCheck::FilesWithoutSpec { paths, total } => (paths, total),
        other => panic!("the delivery is not held for files without a spec: {other:?}"),
    }
}
fn is_presented(s: &DomainState, id: &str) -> bool {
    the(s, "t").final_presentation == Some(id.into())
}

// ---- An approved spec file is compared by the change the task makes to it ----

const PAGE: &str = "docs/reference/billing.md";
const BILLING_BOUNDARY: &str = "specs/billing/boundary.toml";
const CREDITS_FEATURE: &str = "specs/billing/credits.feature";

fn section(id: &str, words: &str) -> String {
    format!("## {id}\n<!-- section: {id} explains: billing.refunds -->\n{words}\n\n")
}
fn page(title: &str, sections: &[(&str, &str)]) -> String {
    format!("# {title}\n\n{}", sections.iter().map(|(id, words)| section(id, words)).collect::<String>())
}
fn billing_boundary(owns: &[&str], inputs: &[&str]) -> String {
    let list = |name: &str, items: &[&str]| format!("{name} = [\n{}]\n", items.iter().map(|item| format!("  \"{item}\",\n")).collect::<String>());
    format!("id = \"billing\"\n{}{}", list("owns", owns), list("inputs", inputs))
}
fn repository(page: &str) -> Mem {
    Mem::project().with(PAGE, page)
}
fn holding(path: &str, text: Option<&str>) -> Mem {
    text.map_or_else(Mem::project, |text| Mem::project().with(path, text))
}
/// `unstaged`, whose user approved `approved` for `path` over a repository whose file held `before`.
fn file_approved(path: &str, approved: Option<&str>, before: Option<&str>) -> DomainState {
    let mut s = unstaged();
    let entries = [(path, approved)];
    let check = specs::check(&holding(path, before), &changes(&entries), &specs::NoImages);
    must(&mut s, node("a"), Command::ProposeSpecs { task_id: "t".into(), level: SpecLevel::Light, files: vec![SpecFile::of(path.into(), approved.map(Into::into))], check, summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) });
    must(&mut s, Actor::System, plan_card());
    answer(&mut s, plan_id(), Hold::APPROVE, None).unwrap();
    s
}
fn page_approved(approved: &str, before: &str) -> DomainState {
    file_approved(PAGE, Some(approved), Some(before))
}
/// What the delivery of `t` is told when its worktree holds `head` and leaves its base at `base`.
fn delivered_tree(s: &DomainState, head: Mem, base: Mem) -> Option<DomainError> {
    let tree = alondra_domain_model::DeliveredTree { head: Box::new(head), base: Box::new(base), pull_request: None };
    s.specs_delivery_refusal(&the(s, "t"), [Ok(tree)], &|_, _| true)
}
fn delivered_file(s: &DomainState, path: &str, head: Option<&str>, base: Option<&str>) -> Option<DomainError> {
    delivered_tree(s, holding(path, head), holding(path, base))
}
fn refused_naming(path: &str, refusal: Option<DomainError>, wanted: &[&str]) {
    let refused = refusal.expect("the delivery is refused");
    assert_eq!(refused.code, "specs_differ");
    for wanted in [path].iter().chain(wanted) {
        assert!(refused.message.contains(wanted), "the refusal says «{wanted}»: {}", refused.message);
    }
}
const BASE_CHANGED: &str = "the base branch changed those lines since they were approved";
const BEFORE: &[(&str, &str)] = &[("billing.refunds-overview", "Old."), ("billing.invoices", "Invoices."), ("billing.credits", "Credits.")];
const NEW_OVERVIEW: &[(&str, &str)] = &[("billing.refunds-overview", "New."), ("billing.invoices", "Invoices."), ("billing.credits", "Credits.")];
const REFUNDS_FILE: &str = "crates/billing/src/refunds.rs";

/// The user approves `text` for the page as a change of specs, drafted while the base branch held `base`.
fn page_approved_again(s: &mut DomainState, id: &str, text: &str, base: &str) {
    write_due(s);
    must(s, node("a"), Command::RequestSpecChange { task_id: "t".into(), reason: "The base branch changed the page".into() });
    let entries = [(PAGE, Some(text))];
    let check = specs::check(&repository(base), &changes(&entries), &specs::NoImages);
    must(s, node("a"), Command::ProposeAmendment { task_id: "t".into(), amendment_id: id.into(), files: vec![SpecFile::of(PAGE.into(), Some(text.into()))], check, summary: crate::specs_tests::plain_summary() });
    answer(s, InteractionId(format!("{AMENDMENT_PREFIX}t-{id}")), Hold::APPROVE, None).unwrap();
}

// ---- A task keeps the components its specs touch ----

fn feature(id: &str, title: &str, scenarios: usize) -> String {
    let mut text = format!("@spec:{id}\nFeature: {title}\n");
    for n in 0..scenarios {
        let promise = if n == 0 && id == "payments.balances" { " @boundary:dependencies" } else { "" };
        text.push_str(&format!("\n  @id:s{n}{promise}\n  Scenario: Step {n}\n    Given a thing\n    When it happens\n    Then it is done\n"));
    }
    text
}
fn billing_project() -> Mem {
    Mem::project()
        .with("specs/billing/boundary.toml", "id = \"billing\"\nowns = [\"src/billing/**\"]\ndepends_on = [\"payments\"]\n")
        .with("specs/billing/receipts.feature", &feature("billing.receipts", "Refund receipts", 4))
        .with("specs/billing/reports.feature", &feature("billing.reports", "Refund reports", 2))
        .with("specs/payments/boundary.toml", "id = \"payments\"\nowns = [\"src/payments/**\"]\n")
        .with("specs/payments/balances.feature", &feature("payments.balances", "Balances", 1))
}

// ---- A decision on the specs the user has still to make is a wait for the user ----

fn lifecycle(s: &DomainState) -> std::sync::Arc<alondra_domain::TaskLifecycle> {
    s.lifecycle_of(&"t".into()).unwrap()
}
/// Execution `generation` starts `turn` with every input waiting for its node.
fn start_turn_with_every_input(s: &mut DomainState, generation: u64, turn: &str) {
    let mut inputs = lifecycle(s).pending_inputs().iter().map(|input| input.as_str().to_owned()).collect::<Vec<_>>().into_iter();
    let first = inputs.next().expect("an input starts the turn");
    let mut facts = vec![RuntimeObservation::TurnStarted { turn: turn.into(), input: first }];
    facts.extend(inputs.map(|input| RuntimeObservation::InputConsumed { input }));
    must(s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation, facts });
}
fn end_turn(s: &mut DomainState, generation: u64, turn: &str) -> CommandOutcome {
    must(s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation, turn: turn.into(), failure: None, failed: None })
}
/// Execution `generation` takes every input waiting for its node in `turn`, and the turn ends with
/// nothing of its own running.
fn turn(s: &mut DomainState, generation: u64, name: &str) -> CommandOutcome {
    start_turn_with_every_input(s, generation, name);
    end_turn(s, generation, name)
}
pub(super) fn register_pr(s: &mut DomainState, agent: &str) {
    must(s, node(agent), Command::RegisterPr {
        task_id: "t".into(), pr_id: PR.into(), host: "github.com".into(), repository: "example/repo".into(), number: 7,
        head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
    });
}
fn amendment_card() -> InteractionId {
    InteractionId(format!("{AMENDMENT_PREFIX}t-a1"))
}
/// `approved`, whose agent registered its pull request and drafted a change of its specs: the
/// change's card waits for the user.
fn amending() -> DomainState {
    let mut s = approved();
    register_pr(&mut s, "a");
    amend(&mut s);
    s
}
fn amend(s: &mut DomainState) {
    must(s, node("a"), Command::RequestSpecChange { task_id: "t".into(), reason: "A full refund also returns the shipping".into() });
    let text = refunds().replace("receives 40 EUR", "receives 45 EUR");
    let check = specs::check(&Mem::project(), &changes(&[(REFUNDS_PATH, Some(text.as_str()))]), &specs::NoImages);
    must(s, node("a"), Command::ProposeAmendment { task_id: "t".into(), amendment_id: "a1".into(), files: vec![SpecFile::of(REFUNDS_PATH.into(), Some(text.as_str().into()))], check, summary: crate::specs_tests::plain_summary() });
}
/// `amending`, whose agent's turn ended waiting for the change's card.
fn waiting() -> DomainState {
    let mut s = amending();
    turn(&mut s, 1, "turn-1");
    s
}
/// `implementing`, whose implementer `b` asked for a change of the specs and whose new author `c`
/// is at work on it.
fn asked_for_a_change() -> DomainState {
    let mut s = implementing();
    register_pr(&mut s, "b");
    must(&mut s, node("b"), Command::RequestSpecChange { task_id: "t".into(), reason: "A refund of zero is not covered".into() });
    begin(&mut s, "stage-2").unwrap();
    must(&mut s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 2, resumes: false, ended_work: vec![], by_alondra: true, end: None });
    admit(&mut s, "c", 3);
    s
}
/// The author `c` drafts the change: its card waits for the user.
fn draft(s: &mut DomainState) {
    let approved = crate::specs_tests::text(&the(s, "t").specs.approved.unwrap().files, PARTIAL_PATH).unwrap().to_owned();
    let zero = format!("{approved}\n  @id:zero\n  Scenario: Nothing to refund\n    Given a paid order of 30 EUR\n    When 0 EUR are refunded\n    Then the refund is refused\n");
    let check = specs::check(&Mem::project().with(PARTIAL_PATH, &approved), &changes(&[(PARTIAL_PATH, Some(&zero))]), &specs::NoImages);
    must(s, node("c"), Command::ProposeAmendment { task_id: "t".into(), amendment_id: "a1".into(), files: vec![SpecFile::of(PARTIAL_PATH.into(), Some(zero.as_str().into()))], check, summary: crate::specs_tests::plain_summary() });
}
fn stall_cases(s: &DomainState) -> Vec<InteractionId> {
    s.interactions.values().filter(|i| is_stall_case(i)).map(|i| i.id.clone()).collect()
}
/// The turn that just ended waits for the user's answer on `card`: nobody wakes the node or tells
/// it anything, no case goes to the orchestrator, the task reads as waiting for the user, and its
/// host may close while the session waits.
fn waits_for(s: &DomainState, ended: &CommandOutcome, card: &InteractionId) {
    assert_eq!(lifecycle(s).awaits(), Some(&alondra_domain::Await::User(card.clone())), "{:?}", last(s, "t"));
    assert!(matches!(last(s, "t"), LifecycleRecord::TurnEnded { wake: None, awaits: Some(_), .. }), "nobody wakes the node: {:?}", last(s, "t"));
    assert!(lifecycle(s).pending_inputs().is_empty(), "the node is told nothing");
    assert!(stall_cases(s).is_empty(), "no case for the orchestrator");
    assert!(!ended.effects.iter().any(|e| matches!(e, DomainEffect::NotifyOrchestrator { .. } | DomainEffect::NotifyAgent { .. })), "{:?}", ended.effects);
    assert_eq!(s.live_state(&"t".into()), alondra_domain::Several::new([card.clone()]).map(alondra_domain::LiveState::WaitingUser));
    assert_eq!(the(s, "t").state, TaskState::NeedsYou, "the task reads as waiting for the user");
    assert!(s.host_releasable(&"t".into()), "the host may close while the session waits");
    assert_aggregate_rules(s);
}
/// What the node was told reaches it: the wait is over and its next turn starts with it.
fn goes_on(s: &DomainState, says: &str) {
    assert!(told(s).last().is_some_and(|text| text.contains(says)), "{:?}", told(s));
    assert_eq!(lifecycle(s).awaits(), None, "what the node is told ends the wait");
    assert_eq!(lifecycle(s).activity(), alondra_domain::ActivityView::Starting);
    assert_aggregate_rules(s);
}

pub(super) fn blocking_question(id: &str, blocking: bool) -> Command {
    Command::AskQuestion {
        attachments: vec![], interaction_id: id.into(), scope: Scope::Task { task_id: "t".into() }, recipient: Recipient::User,
        body: "The task waits for your decision on its specs".into(), blocking,
        options: vec![QuestionOption { id: "ok".into(), label: "Understood".into(), description: None }, QuestionOption { id: "close".into(), label: "Close the task".into(), description: None }],
        card: CardSpec::new(CardKind::Decide, "Decide on the change of the specs").why("The task waits for it"),
    }
}
fn problem(id: &str) -> Command {
    Command::RaiseProblem {
        attachments: vec![], interaction_id: id.into(), scope: Scope::Task { task_id: "t".into() }, body: "The task may end up closed".into(),
        options: vec![QuestionOption { id: "close".into(), label: "Close the task".into(), description: None }],
        card: CardSpec::new(CardKind::Problem, "The task may end up closed").why("It stopped three times"),
    }
}

// ---- A delivery the user sent back for changes no longer waits for the user ----

/// Task `t`, whose node `a` delivered `d1` in a turn that ended: the delivery waits for the review.
fn delivered_for_review() -> DomainState {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    deliver(&mut s, "t", "a", "d1");
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-1".into(), failure: None, failed: None });
    s
}
/// What the overview the orchestrator reads says of `t`: its state and its activity.
fn overview(s: &DomainState) -> (TaskState, Option<String>) {
    let task = &s.tasks[&TaskId::from("t")];
    (task.state, s.task_activity(task).map(|activity| activity.key().to_owned()))
}
/// The user requests changes on `d1` and Alondra tells the node, as the daemon does at once.
fn changes_requested(s: &mut DomainState) -> String {
    must(s, user(), Command::SubmitFeedback { merge_failure: None, attachments: vec![], presentation_id: "d1".into(),
        targets: vec![DeliveryTarget::Text { text: "Done".into() }], body: "Name the states".into(), instruction: Instruction::Changes });
    must(s, Actor::System, Command::TellNode { task_id: "t".into(), text: Instruction::Changes.message("Name the states"), from_user: false, answers: None });
    s.lifecycle_of(&"t".into()).unwrap().pending_inputs()[0].as_str().to_owned()
}
fn runtime(s: &mut DomainState, facts: Vec<RuntimeObservation>) {
    must(s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation: 1, facts });
}

// ---- Work reaches a validator only with its suites passed ----

fn ready_with(head: &str, items: Vec<ValidationItem>, unpassed: &[&str]) -> Command {
    Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: head.into(), items, scope: vec![], unpassed: unpassed.iter().map(|suite| (*suite).to_owned()).collect(), own_decisions: None, language: None }
}

// ---- A scenario that failed in two rounds goes back only after a change of specs or an answer ----

/// `validator` records `unmet` unmet and the suite met, and sends the work back.
fn fail_with(s: &mut DomainState, validator: &str, unmet: &str) {
    must(s, node(validator), judged(unmet, ValidationKind::Adequate, ValidationVerdict::Unmet));
    must(s, node(validator), judged(UNIT, ValidationKind::Suite, ValidationVerdict::Met));
    must(s, node(validator), Command::EndValidation { task_id: "t".into(), findings: format!("{unmet} is not met") });
}

/// `staged_validating`, whose validators failed round 1 with `first` unmet and round 2 with
/// `second` unmet; its implementer `i3` (generation 6) has the work. `between` runs while `i2`
/// has the work, before round 2.
fn failed_twice(first: &str, second: &str, between: impl FnOnce(&mut DomainState)) -> DomainState {
    let mut s = staged_validating();
    fail_with(&mut s, "c", first);
    next_stage(&mut s, "i2", 4);
    between(&mut s);
    must(&mut s, node("i2"), ready_with(C2, vec![item(second, ValidationKind::Adequate), item(UNIT, ValidationKind::Suite)], &[]));
    next_stage(&mut s, "v2", 5);
    fail_with(&mut s, "v2", second);
    next_stage(&mut s, "i3", 6);
    s
}

fn ready_again(s: &mut DomainState, implementer: &str) -> Result<CommandOutcome, DomainError> {
    exec(s, node(implementer), ready_with(C2, round_items(), &[]))
}

fn ask_user(s: &mut DomainState, implementer: &str, id: &str) {
    must(s, node(implementer), blocking_question(id, false));
}

/// `failed_twice` on `PART`, whose implementer then asked for a change of specs the user decided
/// with `option`; its implementer `i4` has the work.
fn decided_change(option: &str) -> DomainState {
    let mut s = failed_twice(PART, PART, |_| {});
    must(&mut s, node("i3"), Command::RequestSpecChange { task_id: "t".into(), reason: ZERO.into() });
    next_stage(&mut s, "a3", 7);
    let (zero, check) = with_zero(&s);
    let id = the(&s, "t").specs.amendments.last().expect("asked above").id.clone();
    must(&mut s, node("a3"), Command::ProposeAmendment { task_id: "t".into(), amendment_id: id.clone(), files: vec![SpecFile::of(PARTIAL_PATH.into(), Some(zero.as_str().into()))], check, summary: crate::specs_tests::plain_summary() });
    next_stage(&mut s, "i4", 8);
    let card = the(&s, "t").specs.amendment(&id).and_then(|amendment| amendment.card.clone()).expect("the change waits on its card");
    answer(&mut s, card, option, None).unwrap();
    if !the(&s, "t").specs.due().is_empty() {
        write_due(&mut s);
    }
    s
}

const VALIDATED_ELSEWHERE: &str = "2222222222222222222222222222222222222222";

/// What the agent says when nothing is left to validate on its commit.
fn ready_with_nothing() -> Command {
    Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items: vec![], scope: vec![], unpassed: vec![], own_decisions: None, language: None }
}
fn present_checked(id: &str, scenario: &str) -> Command {
    let targets = vec![DeliveryTarget::Text { text: "Done".into() }];
    Command::PresentResult {
        attachments: vec![], task_id: "t".into(), interaction_id: id.into(), body: "Full refunds pay 40 EUR".into(),
        card: CardSpec::delivery("Review the result", &targets, true), targets, is_final: true, nothing_to_review: false,
        checklist: vec![ChecklistMark { item: "1".into(), evidence: vec![Evidence { kind: EvidenceKind::Scenario, value: scenario.into(), detail: None }] }],
    }
}

/// Registers `owner/repo#number` at `head` for the task's `agent`.
fn registers(s: &mut DomainState, agent: &str, number: u64, head: &str) -> PrId {
    let id = hosted_pr_id("github.com", "owner/repo", number);
    must(s, node(agent), Command::RegisterPr { task_id: "t".into(), pr_id: id.clone(), host: "github.com".into(), repository: "owner/repo".into(),
        number, head: head.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
    id
}
fn ends(s: &mut DomainState, id: &PrId, state: PrState) {
    let head = s.pull_requests[id].head.clone();
    must(s, Actor::System, Command::ObservePrState { pr_id: id.clone(), head: head.clone(), base: "main".into(), state, merged_head: (state == PrState::Merged).then_some(head) });
}

// ---- A task delivers the pull requests it opens in other repositories ----

const APP_HEAD: &str = "5555555555555555555555555555555555555555";
const LIB_HEAD: &str = "2222222222222222222222222222222222222222";

fn app_pr() -> PrId {
    hosted_pr_id("github.com", "owner/app", 5)
}
fn lib_pr() -> PrId {
    hosted_pr_id("github.com", "owner/lib", 2)
}

/// A task in stages of `owner/app` with approved specs, its implementer at work, that registered
/// `owner/app#5` and `owner/lib#2`, and a task of `owner/lib` titled "Review the parser stack".
fn train() -> DomainState {
    let mut s = implementing();
    for (repository, number, head) in [("owner/app", 5, APP_HEAD), ("owner/lib", 2, LIB_HEAD)] {
        must(&mut s, node("b"), Command::RegisterPr {
            task_id: "t".into(), pr_id: hosted_pr_id("github.com", repository, number), host: "github.com".into(), repository: repository.into(),
            number, head: head.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
        });
    }
    must(&mut s, Actor::System, Command::RegisterAgent { agent_id: "c".into(), name: "c".into(), at: 0 });
    task(&mut s, "t2", Some("c"));
    s.tasks.get_mut(&TaskId::from("t2")).unwrap().title = "Review the parser stack".into();
    s
}

/// What Alondra read of the commit of a pull request: of the task's own repository when
/// `repository` is `None`, otherwise in the task's worktree of it; `owed` is what the engine lists.
fn train_reading(head: &str, repository: Option<&str>, specs: bool, owed: Vec<ValidationItem>) -> Command {
    Command::RecordCommitReading { task_id: "t".into(), reading: CommitReading {
        commit: head.into(), worktree: false, specs, owed, problems: vec![], since: None, changed: vec![],
        base: Some(BASE.into()), tip: Some(BASE.into()), pr_base: Some("main".into()), default_branch: Some("main".into()), spec_changes: vec![], uncovered: vec![],
        uncovered_count: 0, rejected: vec![], repository: repository.map(Into::into), merged: None, shared_ledger: None,
    } }
}

fn present_train(s: &mut DomainState) -> Result<CommandOutcome, DomainError> {
    let targets = vec![DeliveryTarget::PullRequest { pr_id: app_pr(), head: APP_HEAD.into() }, DeliveryTarget::PullRequest { pr_id: lib_pr(), head: LIB_HEAD.into() }];
    exec(s, node("b"), Command::PresentResult {
        attachments: vec![], task_id: "t".into(), interaction_id: "train".into(), body: "The parser and its caller".into(),
        card: CardSpec::delivery("Review the result", &targets, true), targets, is_final: true, nothing_to_review: false,
        checklist: vec![ChecklistMark { item: "1".into(), evidence: vec![Evidence { kind: EvidenceKind::Scenario, value: "billing.partial/part".into(), detail: None }] }],
    })
}

fn pr_cards(s: &DomainState) -> Vec<PrId> {
    ReadIndex::build(s).cards().into_iter().filter_map(|item| {
        let InboxSubject::Interaction { pr_id, .. } = &item.subject;
        pr_id.clone()
    }).collect()
}

fn register_for_t2(s: &mut DomainState) -> Result<CommandOutcome, DomainError> {
    exec(s, node("c"), Command::RegisterPr {
        task_id: "t2".into(), pr_id: lib_pr(), host: "github.com".into(), repository: "owner/lib".into(), number: 2,
        head: LIB_HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
    })
}

// ---- A task delivers a stack of its own pull requests ----

fn register_stacked(s: &mut DomainState, number: u64, head: &str, branch: &str, base: &str) -> Result<CommandOutcome, DomainError> {
    exec(s, node("b"), Command::RegisterPr {
        task_id: "t".into(), pr_id: hosted_pr_id("github.com", "owner/app", number), host: "github.com".into(), repository: "owner/app".into(),
        number, head: head.into(), base: base.into(), allowed_methods: vec![MergeMethod::Squash], branch: Some(branch.into()), worktree: None
    })
}

fn stacked_reading(head: &str, base: &str, owed: Vec<ValidationItem>) -> Command {
    let Command::RecordCommitReading { task_id, mut reading } = train_reading(head, None, true, owed) else { unreachable!() };
    reading.pr_base = Some(base.into());
    Command::RecordCommitReading { task_id, reading }
}

/// A task in stages whose implementer registered `owner/app#5` from `parser` to `main` and
/// `owner/app#6` from `printer` to `parser`.
fn own_stack() -> DomainState {
    let mut s = implementing();
    register_stacked(&mut s, 5, APP_HEAD, "parser", "main").unwrap();
    must(&mut s, Actor::System, stacked_reading(APP_HEAD, "main", vec![]));
    register_stacked(&mut s, 6, LIB_HEAD, "printer", "parser").unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));
    s
}

fn present_stacked(s: &mut DomainState, prs: &[(u64, &str)], checklist: Vec<ChecklistMark>) -> Result<CommandOutcome, DomainError> {
    let targets: Vec<DeliveryTarget> = prs.iter().map(|(number, head)| DeliveryTarget::PullRequest { pr_id: hosted_pr_id("github.com", "owner/app", *number), head: (*head).into() }).collect();
    exec(s, node("b"), Command::PresentResult {
        attachments: vec![], task_id: "t".into(), interaction_id: "stack".into(), body: "The parser".into(),
        card: CardSpec::delivery("Review the result", &targets, true), targets, is_final: true, nothing_to_review: false, checklist,
    })
}

fn first_point() -> Vec<ChecklistMark> {
    vec![ChecklistMark { item: "1".into(), evidence: vec![Evidence { kind: EvidenceKind::Scenario, value: PART.into(), detail: None }] }]
}

const LIB_WORKTREE: &str = "/worktrees/lib/t";

fn register_lib_with_worktree(s: &mut DomainState, worktree: &str) -> Result<CommandOutcome, DomainError> {
    exec(s, node("b"), Command::RegisterPr {
        task_id: "t".into(), pr_id: lib_pr(), host: "github.com".into(), repository: "owner/lib".into(), number: 2,
        head: LIB_HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: Some("parse-config".into()), worktree: Some(worktree.into()),
    })
}

/// What sends delivered work back: the user's changes, conflicts Alondra found, a merge it could
/// not make.
fn sent_back(how: Instruction) -> (Actor, Command) {
    let failure = (how == Instruction::Conflicts).then(|| MergeFailure { number: 7, reason: "review required".into() });
    let actor = if how == Instruction::Changes { user() } else { Actor::System };
    (actor, Command::SubmitFeedback { attachments: vec![], presentation_id: "result-1".into(), targets: vec![DeliveryTarget::Text { text: "Done".into() }],
        body: "Name the refund in the receipt".into(), instruction: how, merge_failure: failure })
}

#[test]
fn work_that_comes_back_to_the_implementer_that_delivered_it_goes_to_a_new_implementer() {
    for (how, merge_failure) in [(Instruction::Changes, false), (Instruction::Conflicts, false), (Instruction::Conflicts, true)] {
        let mut s = super::spec_tests::implementing();
        must(&mut s, Actor::System, reading(vec![]));
        must(&mut s, node("b"), present_checked("result-1", PART));
        assert!(handover(&s).is_none(), "the delivery ends the round");
        let (actor, mut command) = sent_back(how);
        if let Command::SubmitFeedback { merge_failure: failure, .. } = &mut command && !merge_failure { *failure = None; }
        must(&mut s, actor, command);
        let owed = handover(&s).expect("a new implementer takes the work that came back");
        assert_eq!((owed.to, owed.cause.clone()), (ExecutionRole::Implementer, HandoverCause::WorkReturned), "{how:?}");
        assert!(owed.owed_by(the(&s, "t").stages.role()), "the implementer that delivered it owes it: {how:?}");
        hand_over(&mut s, "c", 3);
        assert!(handover(&s).is_none());
        assert_eq!(the(&s, "t").stages.runs.last().map(|run| run.role), Some(Some(ExecutionRole::Implementer)));
        assert_aggregate_rules(&s);
    }
}

#[test]
fn delivered_work_that_comes_back_to_a_task_without_stages_owes_a_new_session_until_a_turn_starts() {
    let mut asked = unstaged();
    must(&mut asked, node("a"), present("result-1"));
    must(&mut asked, user(), Command::SubmitFeedback { attachments: vec![], presentation_id: "result-1".into(), targets: vec![DeliveryTarget::Text { text: "Done".into() }],
        body: "What does a refund of zero do?".into(), instruction: Instruction::Question, merge_failure: None });
    assert!(!the(&asked, "t").stages.returned, "a question about the result is answered in the same session");

    let mut s = unstaged();
    must(&mut s, node("a"), present("result-1"));
    let (actor, command) = sent_back(Instruction::Changes);
    must(&mut s, actor, command);
    assert!(the(&s, "t").stages.returned, "the changes start a new session");
    assert!(handover(&s).is_none(), "a task without stages changes no role");
    let stored: TaskStages = serde_json::from_str(&serde_json::to_string(&the(&s, "t").stages).unwrap()).unwrap();
    assert_eq!(stored, the(&s, "t").stages);
    let input = crate::replay(&"t".into(), &s.lifecycle_journal[&TaskId::from("t")]).unwrap().pending_inputs().last().unwrap().as_str().to_owned();
    must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation: 1, facts: vec![RuntimeObservation::ResourceAvailable, RuntimeObservation::TurnStarted { turn: "turn-2".into(), input }] });
    assert!(!the(&s, "t").stages.returned, "the turn that takes the changes ends it");
    must(&mut s, node("a"), present("result-2"));
    let (actor, mut command) = sent_back(Instruction::Changes);
    if let Command::SubmitFeedback { presentation_id, .. } = &mut command { *presentation_id = "result-2".into(); }
    must(&mut s, actor, command);
    assert!(the(&s, "t").stages.returned, "the work came back again");
    must(&mut s, node("a"), present("result-3"));
    assert!(!the(&s, "t").stages.returned, "a new delivery ends it");
    assert_aggregate_rules(&s);
}

// ---- A project whose specs Probata reads ----

const LEFT: &str = "billing/refund-what-is-left [unit]";
const REVIEW: &str = "billing/refund-what-is-left [agent]";
const LOOK: &str = "billing/refund-screen [capture]";

fn probata_items() -> Vec<ValidationItem> {
    vec![item(LEFT, ValidationKind::Check), item(REVIEW, ValidationKind::Judged), item(LOOK, ValidationKind::Person)]
}
/// A task in stages whose implementer `b` handed over commit `C1` of its pull request, and whose
/// validator `c` works on round 1, which lists what Probata reads there.
fn probata_validating() -> DomainState {
    let mut s = implementing();
    must(&mut s, node("b"), Command::RegisterPr { task_id: "t".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "owner/repo".into(),
        number: 1, head: C1.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
    must(&mut s, node("b"), ready_with(C1, probata_items(), &[]));
    next_stage(&mut s, "c", 3);
    s
}
/// What the validator `agent` sends to have `subject` judged, with the rule Alondra read of it.
fn ask_judgment(card: &str, subject: &str, read: bool) -> Command {
    let asked = read.then(|| crate::person_judgment::JudgedRule { subject: subject.into(), inputs: item(subject, ValidationKind::Person).inputs, title: "The refund screen shows what is left".into(),
        steps: vec!["Then it shows 12 EUR".into()], criteria: None, evidence: vec![] });
    Command::AskJudgment { interaction_id: card.into(), scope: Scope::Task { task_id: "t".into() }, judges: subject.into(), blocking: true, why: String::new(), language: None, replaces: None, asked, head: None }
}
fn asked() -> DomainState {
    let mut s = probata_validating();
    must(&mut s, node("c"), ask_judgment("judge-1", LOOK, true));
    s
}
fn state_of(s: &DomainState, subject: &str) -> ValidationState {
    validation(s).current().unwrap().items.iter().find(|item| item.subject == subject).unwrap().state
}
fn told_of(s: &DomainState, card: &str) -> String {
    s.judgment_told(&s.interactions[&InteractionId::from(card)]).expect("the agent is told what the answer was worth")
}

#[test]
fn a_checklist_cites_the_rules_probata_names() {
    let mut s = implementing();
    must(&mut s, node("b"), ready_with(C1, probata_items(), &[]));
    next_stage(&mut s, "c", 3);
    let mut refusal = |rule: &str| exec(&mut s, node("c"), present_checked("result-1", rule)).unwrap_err().code;
    for rule in ["billing/refund-what-is-left", "billing/refund-screen"] {
        assert_eq!(refusal(rule), "validation_pending", "{rule} is of the round, which still waits for its results");
    }
    assert_eq!(refusal("billing/refund-twice"), "evidence_unknown_scenario");
}

fn probata_map(rules: &[(&str, &str)]) -> Option<Box<alondra_domain_model::ProbataMap>> {
    let views: Vec<_> = rules.iter().map(|(rule, change)| serde_json::json!({ "view": "rule", "ref": rule, "change": change })).collect();
    Some(Box::new(alondra_domain_model::ProbataMap { views: serde_json::json!({ "views": views }), ..Default::default() }))
}

#[test]
fn a_checklist_cites_an_approved_rule_the_round_does_not_owe() {
    let mut s = implementing();
    must(&mut s, node("b"), ready_with(C1, probata_items(), &[]));
    next_stage(&mut s, "c", 3);
    let approved = s.tasks.get_mut(&TaskId::from("t")).unwrap().specs.approved.as_mut().unwrap();
    let mut read = |rules: &[(&str, &str)]| approved.merge(&Default::default(), &specs::SpecCheck { probata: probata_map(rules), ..Default::default() }, &Default::default());
    read(&[("billing/partial/at-once", "unchanged"), ("billing/partial/gone", "removed"), ("billing/partial/dropped", "new")]);
    read(&[("accounts/sign-in/once", "new"), ("billing/partial/dropped", "removed")]);
    let mut refusal = |rule: &str| exec(&mut s, node("c"), present_checked("result-1", rule)).unwrap_err().code;
    for cited in ["billing/partial/at-once", "billing.partial/at-once", "billing/partial/at-once [unit]", "accounts/sign-in/once"] {
        assert_eq!(refusal(cited), "validation_pending", "{cited} is a rule of the approved specs");
    }
    for cited in ["billing/partial/gone", "billing/partial/dropped", "billing/partial/never"] {
        assert_eq!(refusal(cited), "evidence_unknown_scenario", "{cited}");
    }
}

/// What Alondra read of `commit` of the pull request with Probata.
fn probata_reading(commit: &str, owed: Vec<ValidationItem>) -> Command {
    let Command::RecordCommitReading { task_id, mut reading } = pr_reading(commit, owed, vec![]) else { unreachable!() };
    reading.shared_ledger = Some(Default::default());
    Command::RecordCommitReading { task_id, reading }
}

// ---- A test that passes and does not prove its rule ----

const WHOLE_ORDER: &str = "It only refunds the whole order";

/// A task in stages whose validator `c` works on round 1 at `C1`, which lists only a judgment: the
/// ledger holds a pass of `LEFT`, as Alondra read of its pull request.
fn passing_test_validating() -> DomainState {
    let mut s = implementing();
    must(&mut s, node("b"), Command::RegisterPr { task_id: "t".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "owner/repo".into(),
        number: 1, head: C1.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
    must(&mut s, node("b"), ready_with(C1, vec![item(REVIEW, ValidationKind::Judged)], &[]));
    next_stage(&mut s, "c", 3);
    must(&mut s, Actor::System, probata_reading(C1, vec![]));
    s
}
fn of_the_test(verdict: ValidationVerdict, why: Option<&str>) -> Command {
    let Command::RecordValidation { task_id, subject, check, verdict, inputs, .. } = judged(LEFT, ValidationKind::Check, verdict) else { unreachable!() };
    Command::RecordValidation { task_id, subject, check, verdict, reasoning: why.map(Into::into), nearest_wrong: None, output: None, evidence: vec![], inputs, listed: None, head: None }
}
fn ends_round(findings: &str) -> Command {
    Command::EndValidation { task_id: "t".into(), findings: findings.into() }
}
/// The same project in a task without stages, whose agent `a` validates its own round at `HEAD`.
fn own_passing_test_validating() -> DomainState {
    let mut s = unstaged_with_pr(true, vec![item(REVIEW, ValidationKind::Judged)]);
    must(&mut s, node("a"), ready_with(HEAD, vec![item(REVIEW, ValidationKind::Judged)], &[]));
    must(&mut s, Actor::System, probata_reading(HEAD, vec![]));
    must(&mut s, node("a"), judged(REVIEW, ValidationKind::Judged, ValidationVerdict::Met));
    s
}

// ---- A card a task's node writes belongs to the task ----

const TOOLCHAIN: &str = "Go back to the previous toolchain?";

/// A question of `agent` on `task` to the user, `blocking` or not, replacing `replaces`.
fn toolchain_ask(id: &str, task: &str, title: &str, blocking: bool, replaces: Option<&str>) -> Command {
    let options = vec![QuestionOption { id: "yes".into(), label: "Go back".into(), description: Some("The task builds with the previous toolchain".into()) }];
    let mut card = CardSpec::question(title, &options);
    card.replaces = replaces.map(Into::into);
    Command::AskQuestion {
        attachments: vec![], interaction_id: id.into(), scope: Scope::Task { task_id: task.into() }, recipient: Recipient::User,
        body: title.into(), blocking, options, card,
    }
}
/// Task `t` without stages whose session `a` sent `ask`; then `a` ended without resuming and a new
/// session `b` holds `t` now.
fn continued_in_a_new_session(ask: Command) -> DomainState {
    let mut s = unstaged();
    must(&mut s, node("a"), ask);
    must(&mut s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 1, resumes: false, ended_work: vec![], by_alondra: true, end: None });
    must(&mut s, Actor::System, Command::AdmitExecution { provider: Default::default(), task_id: "t".into(), agent_id: "b".into(),
        conversation: "conversation-2".into(), instance: "instance-2".into(), host: "sdk-host".into(), model: None, account: None, leaves_limit: None });
    s
}
/// `continued_in_a_new_session` after `a` asked the user `TOOLCHAIN` as card "old". Task `t2` is at
/// work in session `c`.
fn taken_over(blocking: bool) -> DomainState {
    let mut s = continued_in_a_new_session(toolchain_ask("old", "t", TOOLCHAIN, blocking, None));
    assert_eq!(the(&s, "t").agent_id, Some(AgentId::from("b")), "session b holds the task now");
    task(&mut s, "t2", None);
    must(&mut s, Actor::System, Command::RegisterAgent { agent_id: "c".into(), name: "c".into(), at: 0 });
    must(&mut s, Actor::System, Command::AdmitExecution { provider: Default::default(), task_id: "t2".into(), agent_id: "c".into(),
        conversation: "conversation-t2".into(), instance: "instance-t2".into(), host: "sdk-host".into(), model: None, account: None, leaves_limit: None });
    assert!(s.open(&s.interactions[&InteractionId::from("old")]), "the card of session a is still open");
    s
}
fn open_ids(s: &DomainState, reader: Actor, task: &str) -> Vec<String> {
    s.open_cards(&reader, Some(&task.into())).iter().map(|i| i.id.0.clone()).collect()
}

// ---- A task whose delivered work is merged is never left in review unseen ----

const SECOND_PR: &str = "github.com/example/repo#8";
const SECOND_HEAD: &str = "2222222222222222222222222222222222222222";

/// Task `t`, whose delivery naming pull request #7 the user accepted and Alondra saw merged,
/// while its node `a` runs the work it declared for after the merge.
fn merged_delivery() -> DomainState {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    must(&mut s, node("a"), Command::RegisterPr {
        task_id: "t".into(), pr_id: PR.into(), host: "github.com".into(), repository: "example/repo".into(), number: 7,
        head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None,
    });
    must(&mut s, node("a"), Command::DeclarePostMergeWork { task_id: "t".into(), reason: Some("Bump the version".into()), waits_for: vec![] });
    let targets = vec![DeliveryTarget::PullRequest { pr_id: PR.into(), head: HEAD.into() }];
    must(&mut s, node("a"), Command::PresentResult {
        checklist: vec![], attachments: vec![], task_id: "t".into(), interaction_id: "final".into(), body: "Done".into(),
        targets: targets.clone(), is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the result", &[], true),
    });
    must(&mut s, user(), Command::AcceptDelivery { presentation_id: "final".into(), targets });
    must(&mut s, Actor::System, Command::ObservePrState {
        pr_id: PR.into(), head: HEAD.into(), base: "main".into(), state: PrState::Merged, merged_head: Some(HEAD.into()),
    });
    s
}
fn register_second(s: &mut DomainState) {
    must(s, node("a"), Command::RegisterPr {
        task_id: "t".into(), pr_id: SECOND_PR.into(), host: "github.com".into(), repository: "example/repo".into(), number: 8,
        head: SECOND_HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None,
    });
}

fn present_second(s: &mut DomainState) {
    let targets = vec![DeliveryTarget::PullRequest { pr_id: SECOND_PR.into(), head: SECOND_HEAD.into() }];
    must(s, node("a"), Command::PresentResult {
        checklist: vec![], attachments: vec![], task_id: "t".into(), interaction_id: "second".into(), body: "Version bumped".into(),
        card: CardSpec::delivery("Review the result", &targets, true), targets, is_final: true, nothing_to_review: false,
    });
}
/// The delivery cards of `t` the inbox shows.
fn shown_deliveries(s: &DomainState) -> Vec<InteractionId> {
    s.interactions.values().filter(|i| i.scope == Scope::Task { task_id: "t".into() } && s.delivery_shown(i)).map(|i| i.id.clone()).collect()
}
fn handed_back(s: &DomainState) -> Vec<Option<String>> {
    s.lifecycle_journal[&TaskId::from("t")].iter().filter_map(|record| match record {
        LifecycleRecord::HandedBack { text, .. } => Some(text.clone()),
        _ => None,
    }).collect()
}
/// The node of `t`, on execution `generation`, takes every input waiting for it: the turn it runs
/// on the last one, returned, has nothing left to read.
fn turn_with_nothing_waiting(s: &mut DomainState, generation: u64) -> String {
    for n in 1.. {
        let lifecycle = s.lifecycle_of(&"t".into()).unwrap();
        let running = lifecycle.turn().map(|turn| turn.as_str().to_owned());
        let waiting = !lifecycle.pending_inputs().is_empty();
        match (running, waiting) {
            (Some(turn), false) => return turn,
            (Some(turn), true) => {
                must(s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation, turn, failure: None, failed: None });
            }
            (None, true) => start_turn(s, generation, &format!("turn-w{n}")),
            (None, false) => panic!("the node of t rests with nothing to read: {:?}", last(s, "t")),
        }
    }
    unreachable!()
}
fn wake_text(s: &DomainState) -> String {
    let LifecycleRecord::TurnEnded { wake: Some(_), text: Some(text), .. } = last(s, "t") else { panic!("woken: {:?}", last(s, "t")) };
    text
}
fn end_empty(s: &mut DomainState, generation: u64) {
    let turn = turn_with_nothing_waiting(s, generation);
    must(s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation, turn, failure: None, failed: None });
}
const UNPRESENTED_SECOND: &str = "Your pull request example/repo#8 is open and not presented: present it with present_result, or ask the user with ask.";

/// What Alondra read of `commit` in a project with specs, the engine listing `owed` on it.
fn legacy_reading(commit: &str, owed: Vec<ValidationItem>) -> Command {
    Command::RecordCommitReading { task_id: "t".into(), reading: CommitReading {
        commit: commit.into(), worktree: false, specs: true, owed, problems: vec![], since: None, changed: vec![],
        base: Some(BASE.into()), tip: Some(BASE.into()), pr_base: Some("main".into()), default_branch: Some("main".into()), spec_changes: vec![], uncovered: vec![], uncovered_count: 0, rejected: vec![], repository: None, merged: None, shared_ledger: None,
    } }
}
fn own_round(head: &str) -> Command {
    Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: head.into(), items: vec![item(LEGACY, ValidationKind::Adequate)], scope: vec![], unpassed: vec![], own_decisions: None, language: None }
}
/// Task `t` without stages in a project with specs, whose agent `a` validated pull request #7
/// itself in round 1 and delivered it, and the user accepted that delivery.
fn own_round_delivered(post_merge: bool) -> DomainState {
    let mut s = unstaged();
    start_turn(&mut s, 1, "turn-1");
    must(&mut s, node("a"), Command::RegisterPr {
        task_id: "t".into(), pr_id: PR.into(), host: "github.com".into(), repository: "example/repo".into(), number: 7,
        head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None,
    });
    must(&mut s, Actor::System, legacy_reading(HEAD, vec![item(LEGACY, ValidationKind::Adequate)]));
    must(&mut s, node("a"), own_round(HEAD));
    must(&mut s, node("a"), Command::RecordValidation {
        task_id: "t".into(), subject: LEGACY.into(), check: ValidationKind::Adequate, verdict: ValidationVerdict::Met,
        reasoning: Some("The test asserts the owned file".into()), nearest_wrong: Some("A file nobody owns".into()),
        output: None, evidence: vec![], inputs: format!("sha256:{LEGACY}-adequate"), listed: None, head: None,
    });
    must(&mut s, Actor::System, legacy_reading(HEAD, vec![]));
    if post_merge {
        must(&mut s, node("a"), Command::DeclarePostMergeWork { task_id: "t".into(), reason: Some("Bump the version".into()), waits_for: vec![] });
    }
    let targets = vec![DeliveryTarget::PullRequest { pr_id: PR.into(), head: HEAD.into() }];
    must(&mut s, node("a"), Command::PresentResult {
        checklist: vec![], attachments: vec![], task_id: "t".into(), interaction_id: "final".into(), body: "Done".into(),
        card: CardSpec::delivery("Review the result", &targets, true), targets: targets.clone(), is_final: true, nothing_to_review: false,
    });
    must(&mut s, user(), Command::AcceptDelivery { presentation_id: "final".into(), targets });
    s
}

/// What version 0.3.90 left of `s` once pull request #7 of its accepted delivery merged and the
/// node registered #8: the acceptance withdrawn, the task in review on a delivery the inbox hides.
fn as_0_3_90_left_it(mut s: DomainState) -> DomainState {
    let resting = s.lifecycle_of(&"t".into()).unwrap();
    assert!(resting.turn().is_none() && resting.pending_inputs().is_empty(), "the node rests: {:?}", last(&s, "t"));
    let merged = s.pull_requests.get_mut(&PrId::from(PR)).unwrap();
    merged.state = PrState::Merged;
    merged.merged_head = Some(HEAD.into());
    crate::rules::adopt_pr(&mut s, PullRequest::registered(SECOND_PR.into(), "t".into(), "github.com".into(), "example/repo".into(), 8,
        SECOND_HEAD.into(), "main".into(), PrState::Open, None, vec![MergeMethod::Squash])).unwrap();
    s.invalidate(&"t".into());
    s.derive_states();
    let stored: DomainState = serde_json::from_str(&serde_json::to_string(&s).unwrap()).expect("the state stored by 0.3.90 still reads");
    assert_eq!(the(&stored, "t").state, TaskState::ForYourReview);
    assert_eq!(shown_deliveries(&stored), Vec::<InteractionId>::new(), "the inbox hides its delivery");
    stored
}
/// Task `t`, whose delivery naming #7 its node presented and then rested: the user accepted it
/// when `accepted`.
fn delivered_and_resting(accepted: bool) -> DomainState {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    must(&mut s, node("a"), Command::RegisterPr {
        task_id: "t".into(), pr_id: PR.into(), host: "github.com".into(), repository: "example/repo".into(), number: 7,
        head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None,
    });
    let targets = vec![DeliveryTarget::PullRequest { pr_id: PR.into(), head: HEAD.into() }];
    must(&mut s, node("a"), Command::PresentResult {
        checklist: vec![], attachments: vec![], task_id: "t".into(), interaction_id: "final".into(), body: "Done".into(),
        targets: targets.clone(), is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the result", &[], true),
    });
    if accepted {
        must(&mut s, user(), Command::AcceptDelivery { presentation_id: "final".into(), targets });
    }
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-1".into(), failure: None, failed: None });
    s
}
fn daemon_starts(s: &mut DomainState) {
    *s = serde_json::from_str(&serde_json::to_string(s).unwrap()).unwrap();
    let _ = exec(s, Actor::System, Command::ReviewWaits);
}

/// Task `t` in stages, whose validator `c` met every check of round 1 and delivered `owner/repo#1`
/// with work declared for after the merge; the user accepted it and Alondra saw it merged.
fn validated_and_merged() -> DomainState {
    let mut s = staged_validating();
    must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation: 3, facts: vec![RuntimeObservation::ResourceAvailable] });
    start_turn_with_every_input(&mut s, 3, "turn-c");
    meet_all(&mut s, "c");
    must(&mut s, Actor::System, pr_reading(C1, vec![], vec![]));
    must(&mut s, node("c"), Command::DeclarePostMergeWork { task_id: "t".into(), reason: Some("Prove the last point".into()), waits_for: vec![] });
    let targets = vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: C1.into() }];
    must(&mut s, node("c"), Command::PresentResult {
        checklist: vec![], attachments: vec![], task_id: "t".into(), interaction_id: "result-1".into(), body: "Partial refunds work".into(),
        card: CardSpec::delivery("Review the result", &targets, true), targets: targets.clone(), is_final: true, nothing_to_review: false,
    });
    must(&mut s, user(), Command::AcceptDelivery { presentation_id: "result-1".into(), targets });
    merge_first(&mut s);
    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Delivered);
    s
}
fn merge_first(s: &mut DomainState) {
    must(s, Actor::System, Command::ObservePrState { pr_id: "pr".into(), head: C1.into(), base: "main".into(), state: PrState::Merged, merged_head: Some(C1.into()) });
}
const UNTESTED: &str = "Nothing tests a refund after midnight";
fn end_with(findings: &str) -> Command {
    Command::EndValidation { task_id: "t".into(), findings: findings.into() }
}
/// The cards of `s` that wait for the user.
fn waiting_for_the_user(s: &DomainState) -> Vec<String> {
    inbox_items(s).into_iter().filter(|item| item.pending).map(|item| item.id).collect()
}

mod merged_delivery_sequences {
    use super::*;
    use proptest::prelude::*;

    #[derive(Clone, Debug)]
    enum Step { Register, Present, Accept, Merge, EmptyTurn, Start }

    fn step() -> impl Strategy<Value = Step> {
        prop_oneof![Just(Step::Register), Just(Step::Present), Just(Step::Accept), Just(Step::Merge), Just(Step::EmptyTurn), Just(Step::Start)]
    }
    fn open(s: &DomainState) -> Vec<(PrId, String)> {
        s.open_prs(&s.tasks[&TaskId::from("t")]).map(|pr| (pr.id.clone(), pr.head.clone())).collect()
    }
    fn run(s: &mut DomainState, step: &Step, registered: &mut u64, turns: &mut u32) {
        let t = TaskId::from("t");
        match step {
            Step::Register => {
                *registered += 1;
                let number = 6 + *registered;
                let _ = exec(s, node("a"), Command::RegisterPr {
                    task_id: "t".into(), pr_id: PrId(format!("github.com/example/repo#{number}")), host: "github.com".into(), repository: "example/repo".into(),
                    number, head: format!("{number:040x}"), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None,
                });
            }
            Step::Present => {
                *turns += 1;
                let open = open(s);
                let targets = if open.is_empty() { vec![DeliveryTarget::Text { text: "Done".into() }] }
                    else { open.into_iter().map(|(pr_id, head)| DeliveryTarget::PullRequest { pr_id, head }).collect() };
                let _ = exec(s, node("a"), Command::PresentResult {
                    checklist: vec![], attachments: vec![], task_id: "t".into(), interaction_id: format!("result-{turns}").into(), body: "Done".into(),
                    card: CardSpec::delivery("Review the result", &targets, true), targets, is_final: true, nothing_to_review: false,
                });
            }
            Step::Accept => {
                let Some(card) = s.tasks[&t].final_presentation.clone() else { return };
                let InteractionPayload::Delivery { targets, .. } = &s.interactions[&card].payload else { return };
                let targets = targets.clone();
                let _ = exec(s, user(), Command::AcceptDelivery { presentation_id: card, targets });
            }
            Step::Merge => {
                let Some((pr_id, head)) = open(s).into_iter().next() else { return };
                let _ = exec(s, Actor::System, Command::ObservePrState { pr_id, head: head.clone(), base: "main".into(), state: PrState::Merged, merged_head: Some(head) });
            }
            Step::EmptyTurn => {
                let Ok(lifecycle) = s.lifecycle_of(&t) else { return };
                let generation = lifecycle.execution().map_or(1, |execution| execution.generation());
                if let Some(turn) = lifecycle.turn().map(|turn| turn.as_str().to_owned()) {
                    let _ = exec(s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation, turn, failure: None, failed: None });
                } else if let Some(input) = lifecycle.pending_inputs().first().map(|input| input.as_str().to_owned()) {
                    *turns += 1;
                    let _ = exec(s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation, facts: vec![
                        RuntimeObservation::TurnStarted { turn: format!("turn-{turns}"), input: input.into() }] });
                }
            }
            Step::Start => daemon_starts(s),
        }
    }
    /// Why `t`, whose delivered pull requests are all merged, is neither done nor waiting on
    /// anything the user can see.
    fn stuck(s: &DomainState) -> Option<String> {
        let t = &s.tasks[&TaskId::from("t")];
        let p = t.final_presentation.as_ref().and_then(|p| s.interactions.get(p))?;
        if !s.merged_delivery(p) || t.state.terminal() || t.state == TaskState::Closing || s.finished(t) || s.post_merge_owed(t) {
            return None;
        }
        let lifecycle = s.lifecycle_of(&t.id).ok()?;
        let turn = lifecycle.turn().is_some() || !lifecycle.pending_inputs().is_empty();
        let machine = lifecycle.awaits() == Some(&alondra_domain::Await::Machine);
        let card = inbox_items(s).iter().any(|item| item.pending && item.task_id.as_ref() == Some(&t.id));
        (!turn && !machine && !card).then(|| format!("{:?}, {:?}, last {:?}", t.state, lifecycle.phase(), last(s, "t")))
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 256, failure_persistence: None, ..ProptestConfig::default() })]

        // spec: merged-delivery/merged-delivery/in-review-has-a-card-the-inbox-shows
        #[test]
        fn every_task_in_review_has_a_delivery_card_the_inbox_shows(steps in prop::collection::vec(step(), 1..=12)) {
            let mut s = world();
            sdk_turn(&mut s, "t", "a");
            let (mut registered, mut turns) = (0, 1);
            for step in &steps {
                run(&mut s, step, &mut registered, &mut turns);
                if the(&s, "t").state == TaskState::ForYourReview {
                    prop_assert!(!shown_deliveries(&s).is_empty(), "after {steps:?}: in review with no card the inbox shows");
                }
            }
        }

        // spec: merged-delivery/merged-delivery/merged-delivery-has-a-way-out
        #[test]
        fn a_task_whose_delivered_pull_requests_are_all_merged_is_done_or_waits_visibly(steps in prop::collection::vec(step(), 1..=12)) {
            let mut s = world();
            sdk_turn(&mut s, "t", "a");
            let (mut registered, mut turns) = (0, 1);
            for step in &steps {
                run(&mut s, step, &mut registered, &mut turns);
            }
            prop_assert!(stuck(&s).is_none(), "after {steps:?}: {}", stuck(&s).unwrap_or_default());
        }
    }
}
