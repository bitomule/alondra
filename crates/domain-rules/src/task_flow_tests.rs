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
fn ready() -> Command {
    Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items: vec![item(FULL, ValidationKind::Adequate)], scope: vec![], unpassed: vec![] }
}
fn record(verdict: ValidationVerdict) -> Command {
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

// spec: specs-without-stages/specs-without-stages/nothing-added-without-specs [unit]
#[test]
fn a_project_without_specs_adds_nothing_to_the_mission() {
    let off = "format = 1\n\n[specs]\nenabled = false\n";
    for settings in [Some(off.as_bytes()), None] {
        assert_eq!(unstaged_mission("Make full refunds pay 40 EUR", false, true, settings), "Make full refunds pay 40 EUR");
    }
}

// spec: specs-without-stages/specs-without-stages/proposes-without-stages [unit]
#[test]
fn the_agent_of_a_task_without_stages_proposes_specs_and_its_next_plan_carries_them() {
    let mut s = unstaged();
    must(&mut s, node("a"), proposal(&refunds()));
    let draft = the(&s, "t").specs.draft.expect("the task holds the proposal");
    assert_eq!(draft.level, SpecLevel::Light);
    assert_eq!(crate::specs_tests::text(&draft.files, REFUNDS_PATH), Some(refunds().as_str()));
    must(&mut s, Actor::System, plan_card());
    assert_eq!(s.open_plan_card(&"t".into()).map(|card| card.id.clone()), Some(plan_id()), "the specs wait on the plan's card");
}

// spec: specs-without-stages/specs-without-stages/refusal-names-the-way-out [unit]
#[test]
fn the_refusal_of_a_task_without_stages_tells_it_to_propose_the_file_and_present_a_plan() {
    let s = unstaged();
    let check = DeliveryCheck::SpecsDiffer { unapproved: vec![REFUNDS_PATH.into()], other: vec![], missing: vec![] };
    let refused = check.refusal_to(Deliverer::of(&s.tasks[&TaskId::from("t")])).expect("refused");
    assert_eq!(refused.code, "specs_differ");
    for wanted in [REFUNDS_PATH, "propose_specs", "present a plan"] {
        assert!(refused.message.contains(wanted), "the refusal says «{wanted}»: {}", refused.message);
    }
    assert_eq!(specs_differ_text(&[REFUNDS_PATH.into()], &[], &[], false), refused.message.trim_end(), "the daemon's refusal says the same");
    let staged = check.refusal(Some(ExecutionRole::Implementer)).unwrap();
    assert!(!staged.message.contains("propose_specs"), "an implementer asks for a change instead: {}", staged.message);
}

// spec: specs-without-stages/specs-without-stages/proposes-what-it-wrote [unit]
#[test]
fn specs_a_task_without_stages_already_wrote_are_approved_in_the_same_task() {
    let mut s = unstaged();
    let tasks = s.tasks.len();
    let refused = DeliveryCheck::SpecsDiffer { unapproved: vec![REFUNDS_PATH.into()], other: vec![], missing: vec![] }.refusal_to(Deliverer::of(&the(&s, "t"))).unwrap();
    assert_eq!(refused.code, "specs_differ");
    must(&mut s, node("a"), proposal(&refunds()));
    must(&mut s, Actor::System, plan_card());
    answer(&mut s, plan_id(), Hold::APPROVE, None).unwrap();
    let approved = the(&s, "t").specs.approved.expect("approved");
    assert_eq!(crate::specs_tests::text(&approved.files, REFUNDS_PATH), Some(refunds().as_str()));
    assert_eq!((the(&s, "t").agent_id, runs(&s), s.tasks.len()), (Some("a".into()), 1, tasks), "the same agent goes on and no task was created");
}

// spec: specs-without-stages/specs-without-stages/same-agent-goes-on [unit]
#[test]
fn approving_the_plan_of_a_task_without_stages_keeps_its_agent_and_tells_it_to_commit_the_specs() {
    let mut s = proposed();
    answer(&mut s, plan_id(), Hold::APPROVE, None).unwrap();
    let approved = the(&s, "t").specs.approved.expect("approved");
    assert_eq!(approved.files.keys().cloned().collect::<Vec<_>>(), vec![REFUNDS_PATH.to_owned()], "exactly the proposed files");
    assert_eq!(the(&s, "t").stages.handover, None, "no other agent takes the task");
    must(&mut s, Actor::System, Command::RecordDecisionSettled { task_id: "t".into(), generation: 1, epoch: 7 });
    assert!(!told(&s).iter().any(|text| text.contains("Commit them")), "nothing to commit before Alondra writes the specs: {:?}", told(&s));
    let due = the(&s, "t").specs.due();
    must(&mut s, Actor::System, Command::RecordSpecsWritten { task_id: "t".into(), written: due.iter().map(|(path, text)| (path.clone(), specs::fingerprint(text.as_ref()))).collect() });
    let said = told(&s);
    assert!(said.last().is_some_and(|text| text.contains("Commit them") && text.contains(REFUNDS_PATH)), "{said:?}");
    assert_eq!(runs(&s), 1);
}

// spec: specs-without-stages/specs-without-stages/validates-itself [unit]
#[test]
fn the_agent_of_a_task_without_stages_validates_its_own_work() {
    let mut s = approved();
    must(&mut s, node("a"), ready());
    let round = the(&s, "t").validation.current().cloned().expect("a round");
    assert_eq!((round.head.as_str(), round.state, round.generation), (HEAD, RoundState::Validating, Some(1)), "the round opens with the same agent as its validator");
    assert_eq!(the(&s, "t").stages.handover, None);
    must(&mut s, node("a"), record(ValidationVerdict::Met));
    let recorded = &the(&s, "t").validation.records[0];
    assert_eq!((recorded.subject.as_str(), recorded.round, recorded.generation), (FULL, 1, 1));
    assert_eq!(the(&s, "t").validation.current().unwrap().items[0].state, ValidationState::Met);
}

// spec: specs-without-stages/specs-without-stages/unmet-comes-back-to-itself [unit]
#[test]
fn work_a_task_without_stages_finds_unmet_comes_back_to_the_same_agent() {
    let mut s = approved();
    must(&mut s, node("a"), ready());
    must(&mut s, node("a"), record(ValidationVerdict::Unmet));
    must(&mut s, node("a"), Command::EndValidation { task_id: "t".into(), findings: "A full refund still pays 30 EUR".into() });
    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Failed);
    let said = told(&s);
    assert!(said.last().is_some_and(|text| text.contains(FULL) && text.contains("ready_for_validation")), "{said:?}");
    assert_eq!((the(&s, "t").stages.handover, runs(&s)), (None, 1));
}

// spec: specs-without-stages/specs-without-stages/delivery-waits-for-validation [unit]
#[test]
fn the_delivery_of_a_task_without_stages_waits_for_its_own_validation() {
    let mut s = approved();
    must(&mut s, Actor::System, reading(vec![item(FULL, ValidationKind::Adequate)]));
    let refused = exec(&mut s, node("a"), present("result-1")).unwrap_err();
    assert_eq!(refused.code, "validation_required");
    assert!(refused.message.contains("ready_for_validation") && refused.message.contains("yourself"), "{}", refused.message);
    assert_eq!(the(&s, "t").final_presentation, None);
}

// spec: specs-without-stages/specs-without-stages/no-specs-delivered-as-before [unit]
#[test]
fn a_task_without_stages_and_without_approved_specs_delivers_as_before() {
    let mut s = unstaged();
    must(&mut s, Actor::System, reading(vec![item(FULL, ValidationKind::Adequate)]));
    let presented = exec(&mut s, node("a"), present("result-1"));
    assert!(presented.is_ok(), "presented although the engine lists something, never refused with validation_required: {:?}", presented.err());
    assert_eq!(the(&s, "t").final_presentation, Some("result-1".into()));
    assert!(the(&s, "t").validation.rounds.is_empty(), "no validation round");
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

// spec: specs-without-stages/specs-without-stages/unvalidated-legacy-refused [unit]
#[test]
fn a_task_without_approved_specs_is_not_delivered_while_its_commit_lists_scenarios_as_not_validated() {
    let mut s = unstaged_with_pr(true, vec![item(LEGACY, ValidationKind::Adequate)]);
    let refused = exec(&mut s, node("a"), present_unstaged_pr("result-1")).unwrap_err();
    assert_eq!(refused.code, "validation_required");
    assert!(refused.message.contains(LEGACY) && refused.message.contains("ready_for_validation") && refused.message.contains("yourself"), "{}", refused.message);
    assert_eq!(the(&s, "t").final_presentation, None);
    assert!(the(&s, "t").specs.approved.is_none());
}

// spec: specs-without-stages/specs-without-stages/validates-without-approved-specs [unit]
#[test]
fn a_task_without_approved_specs_validates_what_the_engine_lists_itself() {
    let mut s = unstaged_with_pr(true, vec![item(LEGACY, ValidationKind::Adequate)]);
    exec(&mut s, node("a"), present_unstaged_pr("result-1")).unwrap_err();
    must(&mut s, node("a"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items: vec![item(LEGACY, ValidationKind::Adequate)], scope: vec![], unpassed: vec![] });
    let round = the(&s, "t").validation.current().cloned().expect("a round");
    assert_eq!((round.head.as_str(), round.state), (HEAD, RoundState::Validating), "the same agent validates it");
    assert_eq!(the(&s, "t").stages.handover, None);
}

// spec: specs-without-stages/specs-without-stages/validates-without-approved-specs [unit]
#[test]
fn a_task_without_approved_specs_keeps_validating_itself_when_its_readings_are_gone() {
    let mut s = unstaged_with_pr(true, vec![item(LEGACY, ValidationKind::Adequate)]);
    must(&mut s, node("a"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items: vec![item(LEGACY, ValidationKind::Adequate)], scope: vec![], unpassed: vec![] });
    s.tasks.get_mut(&TaskId::from("t")).unwrap().validation.readings.clear();
    assert!(the(&s, "t").validates_itself() && !the(&s, "t").gated(), "its own round keeps it validating itself");
}

/// The commit Alondra read of the pull request once the agent of `unstaged` committed its ledger.
const LEDGER: &str = "fedcba9876543210fedcba9876543210fedcba98";

// spec: specs-without-stages/specs-without-stages/validates-before-its-first-delivery [unit]
#[test]
fn a_task_without_approved_specs_validates_what_its_change_left_stale_before_its_first_delivery() {
    let mut s = unstaged();
    assert!(the(&s, "t").validation.readings.is_empty() && the(&s, "t").final_presentation.is_none(), "nothing of the task was read or presented yet");
    let stale = vec![item(LEGACY, ValidationKind::Judged), item(FULL, ValidationKind::Adequate)];
    must(&mut s, node("a"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items: stale, scope: vec![], unpassed: vec![] });
    let round = the(&s, "t").validation.current().cloned().expect("a round");
    assert_eq!((round.head.as_str(), round.state, round.generation), (HEAD, RoundState::Validating, Some(1)), "the round opens with the same agent as its validator");
    assert_eq!(the(&s, "t").stages.handover, None);
    must(&mut s, node("a"), record(ValidationVerdict::Met));
    must(&mut s, node("a"), Command::RecordValidation {
        task_id: "t".into(), subject: LEGACY.into(), check: ValidationKind::Judged, verdict: ValidationVerdict::Met,
        reasoning: Some("The owned file still does what the scenario says".into()), nearest_wrong: None,
        output: None, evidence: vec![], inputs: format!("sha256:{LEGACY}-judged"), listed: None, head: None,
    });
    let task = the(&s, "t");
    let mut recorded: Vec<(&str, u32)> = task.validation.records.iter().map(|r| (r.subject.as_str(), r.round)).collect();
    recorded.sort();
    assert_eq!(recorded, vec![(FULL, 1), (LEGACY, 1)], "both are recorded in the agent's own round");
    must(&mut s, node("a"), Command::RegisterPr { task_id: "t".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "owner/repo".into(),
        number: 1, head: LEDGER.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
    must(&mut s, Actor::System, Command::RecordCommitReading { task_id: "t".into(), reading: CommitReading {
        commit: LEDGER.into(), worktree: false, specs: true, owed: vec![], problems: vec![], since: None, changed: vec![],
        base: Some(BASE.into()), tip: Some(BASE.into()), pr_base: Some("main".into()), default_branch: Some("main".into()), spec_changes: vec![], uncovered: vec![], uncovered_count: 0, rejected: vec![], repository: None, merged: None, shared_ledger: None,
    } });
    let presented = match present_pr("result-1", LEDGER) {
        Command::PresentResult { task_id, interaction_id, body, card, targets, is_final, nothing_to_review, attachments, .. } =>
            Command::PresentResult { task_id, interaction_id, body, card, targets, is_final, nothing_to_review, attachments, checklist: vec![] },
        other => other,
    };
    must(&mut s, node("a"), presented);
    assert_eq!(the(&s, "t").final_presentation, Some("result-1".into()));
}

// spec: specs-without-stages/specs-without-stages/nothing-listed-delivers [unit]
#[test]
fn a_task_without_stages_whose_commit_lists_nothing_opens_no_round() {
    let mut s = unstaged();
    let refused = exec(&mut s, node("a"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items: vec![], scope: vec![], unpassed: vec![] }).unwrap_err();
    assert_eq!(refused.code, "nothing_to_validate");
    assert!(refused.message.contains("present_result"), "{}", refused.message);
    assert!(the(&s, "t").validation.rounds.is_empty(), "no validation round");
}

// spec: specs-without-stages/specs-without-stages/record-before-round-names-the-way-in [unit]
#[test]
fn recording_before_a_round_tells_the_agent_of_a_task_without_stages_to_open_its_own() {
    let mut s = unstaged();
    let refused = exec(&mut s, node("a"), record(ValidationVerdict::Met)).unwrap_err();
    assert_eq!(refused.code, "no_validation");
    assert!(refused.message.contains("call ready_for_validation first") && refused.message.contains("task without stages") && refused.message.contains("records inside the round it opens"), "{}", refused.message);
    assert!(the(&s, "t").validation.records.is_empty());
}

// spec: specs-without-stages/specs-without-stages/staged-only-implementer [unit]
#[test]
fn in_a_task_in_stages_only_the_implementer_asks_for_validation() {
    let mut s = world();
    task(&mut s, "t", None);
    let selections = TaskStages::role_selections(&alondra_core::model_selection::TaskSelection::automatic(alondra_core::model_selection::ModelProfile::Implementation));
    must(&mut s, Actor::System, Command::RecordTaskStages { task_id: "t".into(), staged: true, reason: "Large work".into(), selections });
    admit(&mut s, "a", 1);
    assert_eq!(the(&s, "t").stages.role(), Some(ExecutionRole::Author));
    let refused = exec(&mut s, node("a"), ready()).unwrap_err();
    assert_eq!(refused.code, "role_forbids_tool");
    assert!(refused.message.contains("author") && refused.message.contains("a new agent implements it"), "{}", refused.message);
    assert!(the(&s, "t").validation.rounds.is_empty(), "no validation round");
}

// spec: specs-without-stages/specs-without-stages/unvalidated-legacy-refused [unit]
#[test]
fn what_the_engine_lists_is_validated_by_the_agent_of_any_task_without_stages() {
    let listed = DeliveryCheck::Listed { commit: HEAD.into(), items: vec![item(LEGACY, ValidationKind::Adequate)], problems: vec![] };
    for shared_ledger in [false, true] {
        let unstaged = Deliverer { role: None, staged: false, itself: false, validating: false, shared_ledger };
        let refused = listed.refusal_to(unstaged).unwrap();
        assert_eq!(refused.code, "validation_required");
        assert!(refused.message.contains("yourself") && !refused.message.contains("a validator checks it"), "{}", refused.message);
    }
    let staged = listed.refusal(Some(ExecutionRole::Implementer)).unwrap();
    assert!(staged.message.contains("a validator checks it"), "{}", staged.message);
}

// spec: specs-without-stages/specs-without-stages/unvalidated-legacy-refused [unit]
#[test]
fn a_task_without_approved_specs_is_not_delivered_on_a_commit_alondra_has_not_read() {
    let mut s = unstaged_with_pr(true, vec![]);
    let pushed = "89abcdef0123456789abcdef0123456789abcdef";
    must(&mut s, Actor::System, Command::ObservePrState { pr_id: "pr".into(), head: pushed.into(), base: "main".into(), state: PrState::Open, merged_head: None });
    let targets = vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: pushed.into() }];
    assert_eq!(s.delivery_check(&"t".into(), &targets), DeliveryCheck::Unread(vec![pushed.into()]), "a commit of a project with specs is read before it is delivered");
}

// spec: specs-without-stages/specs-without-stages/no-specs-delivered-as-before [unit]
#[test]
fn a_task_without_approved_specs_whose_pull_request_commit_lists_nothing_delivers_as_before() {
    let mut s = unstaged_with_pr(true, vec![]);
    must(&mut s, node("a"), present_unstaged_pr("result-1"));
    assert_eq!(the(&s, "t").final_presentation, Some("result-1".into()));
    assert!(the(&s, "t").validation.rounds.is_empty(), "no validation round");
}

// spec: specs-without-stages/specs-without-stages/project-without-specs-unchanged [unit]
#[test]
fn a_project_without_specs_delivers_its_pull_request_as_before() {
    let mut s = unstaged_with_pr(false, vec![item(LEGACY, ValidationKind::Adequate)]);
    must(&mut s, node("a"), present_unstaged_pr("result-1"));
    assert_eq!(the(&s, "t").final_presentation, Some("result-1".into()));
    assert!(the(&s, "t").validation.rounds.is_empty(), "no validation round");
}

// spec: specs-without-stages/specs-without-stages/change-drafted-by-itself [unit]
#[test]
fn a_change_to_the_approved_specs_of_a_task_without_stages_is_drafted_by_its_own_agent() {
    let mut s = approved();
    must(&mut s, node("a"), Command::RequestSpecChange { task_id: "t".into(), reason: "A full refund also returns the shipping".into() });
    let said = told(&s);
    assert!(said.last().is_some_and(|text| text.contains("propose_amendment")), "{said:?}");
    assert_eq!(the(&s, "t").stages.handover, None);
    let text = refunds().replace("receives 40 EUR", "receives 45 EUR");
    let entries = [(REFUNDS_PATH, Some(text.as_str()))];
    let check = specs::check(&Mem::project(), &changes(&entries), &specs::NoImages);
    must(&mut s, node("a"), Command::ProposeAmendment { task_id: "t".into(), amendment_id: "a1".into(), files: vec![SpecFile::of(REFUNDS_PATH.into(), Some(text.as_str().into()))], check, summary: crate::specs_tests::plain_summary() });
    let card = InteractionId(format!("{AMENDMENT_PREFIX}t-a1"));
    assert!(s.interactions.get(&card).is_some_and(|card| s.open(card)), "the user decides it on the change's card");
    assert_eq!((the(&s, "t").stages.handover, runs(&s)), (None, 1));
}

// spec: specs-without-stages/specs-without-stages/old-tasks-still-read [unit]
#[test]
fn a_task_stored_before_this_change_reads_as_a_task_without_stages() {
    let s = unstaged();
    let mut stored = serde_json::to_value(the(&s, "t")).unwrap();
    for field in ["stages", "specs", "validation"] {
        stored.as_object_mut().unwrap().remove(field);
    }
    let read: Task = serde_json::from_value(stored).expect("a task stored by 0.3.72 still reads");
    assert!(!read.stages.staged && read.specs.draft.is_none() && read.specs.approved.is_none() && read.validation.rounds.is_empty());
    assert!(!read.validates_itself() && !read.gated());
}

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

// spec: spec-decisions/approval-notice/approved-told-after-write [unit]
// spec: spec-decisions/approval-notice/approved-told-after-write-2 [unit]
#[test]
fn a_change_approved_while_the_implementer_works_is_told_once_its_files_are_written() {
    let (mut s, card) = drafted_change();
    handover_started(&mut s);
    admit(&mut s, "d", 4);
    let before = told(&s).len();
    answer(&mut s, card, APPROVE, Some("Yes, refuse zero")).unwrap();
    assert_eq!(told(&s).len(), before, "nothing is told before the file is written");
    write_due(&mut s);
    let said = told(&s)[before..].to_vec();
    assert_eq!(said.len(), 1, "one message: {said:?}");
    assert!(said[0].contains(ZERO), "{}", said[0]);
    assert!(said[0].contains("Yes, refuse zero") && said[0].contains(PARTIAL_PATH) && said[0].contains("Commit them exactly as they are"), "{}", said[0]);
}

// spec: spec-decisions/approval-notice/approved-after-handover-started [unit]
#[test]
fn a_change_approved_once_its_change_of_role_started_reaches_the_new_implementer_once() {
    let (mut s, card) = drafted_change();
    handover_started(&mut s);
    let before = told(&s).len();
    answer(&mut s, card, APPROVE, Some("Yes, refuse zero")).unwrap();
    write_due(&mut s);
    let said = told(&s)[before..].to_vec();
    assert_eq!(said.len(), 1, "one message: {said:?}");
    assert!(said[0].contains(ZERO), "{}", said[0]);
    assert!(said[0].contains(PARTIAL_PATH) && said[0].contains("Commit them exactly as they are"), "{}", said[0]);
    admit(&mut s, "d", 4);
    let input = s.lifecycle_journal[&TaskId::from("t")].iter().find_map(|record| match record {
        LifecycleRecord::Told { input, text: Some(text), .. } if text.contains(ZERO) => Some(input.clone()),
        _ => None,
    }).unwrap();
    let lifecycle = s.lifecycle_of(&"t".into()).unwrap();
    assert!(lifecycle.pending_inputs().iter().any(|pending| pending.as_str() == input), "the message waits for the new implementer: {:?}", lifecycle.pending_inputs());
}

// spec: spec-decisions/approval-notice/approved-before-handover-started [unit]
#[test]
fn a_change_approved_before_its_change_of_role_starts_is_told_by_the_packet_alone() {
    let (mut s, card) = drafted_change();
    let before = told(&s).len();
    answer(&mut s, card, APPROVE, Some("Yes, refuse zero")).unwrap();
    write_due(&mut s);
    assert_eq!(told(&s).len(), before, "no message: the packet of the new implementer says it");
    let specs = the(&s, "t").specs;
    let amendment = specs.amendment("a1").unwrap();
    assert_eq!((amendment.state, amendment.words.as_deref()), (AmendmentState::Approved, Some("Yes, refuse zero")), "the packet reads it approved with the user's words");
    assert!(amendment.files.contains_key(PARTIAL_PATH) && specs.approved.unwrap().unwritten.is_empty(), "and its file written");
}

// spec: spec-decisions/approval-notice/rejected-told-once [unit]
#[test]
fn a_change_rejected_while_the_implementer_works_is_told_once_with_the_users_words() {
    let (mut s, card) = drafted_change();
    handover_started(&mut s);
    admit(&mut s, "d", 4);
    answer(&mut s, card, REJECT, Some("Zero never happens")).unwrap();
    let said = told_with(&s, "Zero never happens");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("not made"), "{}", said[0]);
    assert!(the(&s, "t").specs.due().is_empty(), "nothing is owed to the worktree");
}

// spec: spec-decisions/approval-notice/rejected-after-handover-started [unit]
#[test]
fn a_change_rejected_once_its_change_of_role_started_reaches_the_new_implementer_once() {
    let (mut s, card) = drafted_change();
    handover_started(&mut s);
    answer(&mut s, card, REJECT, Some("Zero never happens")).unwrap();
    assert_eq!(told_with(&s, "Zero never happens").len(), 1, "{:?}", told(&s));
    let (mut before, card) = drafted_change();
    answer(&mut before, card, REJECT, Some("Zero never happens")).unwrap();
    assert_eq!(told_with(&before, "Zero never happens"), Vec::<String>::new(), "before the change of role starts, its packet says it");
}

// spec: spec-decisions/approval-notice/decision-after-handover-started [unit]
#[test]
fn a_lasting_decision_accepted_once_a_change_of_role_started_reaches_the_new_implementer_once() {
    let (mut s, _) = drafted_change();
    let base = Mem::project();
    let fields = DecisionFields { id: "keep-refunds".into(), title: "Refunds stay simple".into(), context: "c".into(), decision: "d".into(), consequences: "e".into(), confirmation: "f".into(), supersedes: vec![] };
    let dirs = specs::check(&base, &SpecFiles::new(), &specs::NoImages).dirs;
    let files = specs::decision_files(&fields, "2026-12-01", &dirs, &base).unwrap();
    let check = specs::check(&base, &files, &specs::NoImages);
    must(&mut s, node("c"), Command::ProposeDecision { task_id: "t".into(), decision: fields, files, check, summary: crate::specs_tests::plain_summary() });
    let card = the(&s, "t").specs.proposed_decisions[0].card.clone();
    handover_started(&mut s);
    let before = told(&s).len();
    answer(&mut s, card, APPROVE, Some("Yes, keep them simple")).unwrap();
    assert_eq!(told(&s).len(), before, "nothing is told before the file is written");
    write_due(&mut s);
    let said = told(&s)[before..].to_vec();
    assert_eq!(said.len(), 1, "one message: {said:?}");
    assert!(said[0].contains("Refunds stay simple"), "{}", said[0]);
    assert!(said[0].contains("Yes, keep them simple") && said[0].contains("docs/decisions/keep-refunds.md") && said[0].contains("Commit them exactly as they are"), "{}", said[0]);
}

// spec: spec-decisions/approval-notice/plan-approved-during-turn [unit]
// spec: spec-decisions/approval-notice/plan-approved-during-turn-2 [unit]
#[test]
fn a_plan_with_specs_approved_during_the_turn_of_a_task_without_stages_is_told_once_written() {
    let mut s = proposed();
    let before = told(&s).len();
    answer(&mut s, plan_id(), Hold::APPROVE, None).unwrap();
    must(&mut s, Actor::System, Command::RecordDecisionSettled { task_id: "t".into(), generation: 1, epoch: 7 });
    assert_eq!(told(&s).len(), before, "nothing is told before the specs are written");
    write_due(&mut s);
    let said = told(&s)[before..].to_vec();
    assert_eq!(said.len(), 1, "one message: {said:?}");
    assert!(said[0].contains(REFUNDS_PATH), "{}", said[0]);
    assert!(said[0].contains("Commit them exactly as they are"), "{}", said[0]);
}

// spec: spec-decisions/approval-notice/refused-while-unwritten [unit]
#[test]
fn validation_and_a_new_change_wait_until_the_approved_files_are_written() {
    let mut s = proposed();
    answer(&mut s, plan_id(), Hold::APPROVE, None).unwrap();
    for command in [ready(), Command::RequestSpecChange { task_id: "t".into(), reason: "Refunds also return the shipping".into() }] {
        let refused = exec(&mut s, node("a"), command).unwrap_err();
        assert_eq!(refused.code, "specs_unwritten");
        assert!(refused.message.contains(REFUNDS_PATH) && refused.message.contains("End your turn") && refused.message.contains("commit them"), "{}", refused.message);
    }
    write_due(&mut s);
    must(&mut s, node("a"), ready());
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

// spec: task-ownership/continuation/takes-open-prs [unit]
#[test]
fn a_continuation_takes_the_open_pull_requests_of_its_original_with_their_history() {
    let mut s = with_pr();
    const PLAN: &str = "# Build it\n\nThe work below changes what happens today.\n\nThe user asked for it.\n\nNothing else changes.\n\n- [ ] Build it\n";
    must(&mut s, Actor::System, Command::HoldHook {
        interaction_id: "plan".into(), task_id: "t".into(), agent_id: "a".into(), hold: Hold::Plan,
        body: PLAN.into(), options: Hold::Plan.options(),
        card: CardSpec::new(CardKind::Review, "Build it").content(ContentKind::Plan, PLAN),
    });
    must(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: "plan".into(), option_id: Hold::APPROVE.into(), inputs: Default::default() });
    let checklist = s.checklists[&TaskId::from("t")].clone();
    must(&mut s, orchestrator(), continuation("r"));
    assert_eq!(owner(&s), TaskId::from("t2"));
    assert_eq!(s.checklists.get(&TaskId::from("t2")), Some(&checklist));
    assert!(!s.checklists.contains_key(&TaskId::from("t")), "the original holds no checklist");
    assert_eq!(the(&s, "t2").pr_id, Some(PR.into()));
    assert_eq!(the(&s, "t").pr_id, None);
    let inherited = &the(&s, "t2").worktrees[WORKTREE];
    assert_eq!((inherited.origin, inherited.branch.as_deref()), (WorktreeOrigin::Inherited, Some("worktree-t")));
    assert_eq!(s.pr_task_history[&PrId::from(PR)], BTreeSet::from([TaskId::from("t"), TaskId::from("t2")]));
}

// spec: task-ownership/continuation/refused-moves-nothing [unit]
#[test]
fn a_refused_continuation_moves_nothing() {
    let mut s = with_pr();
    must(&mut s, user(), Command::CreateRequest { request_id: "h".into(), body: "Other".into(), auto_merge: false, maintenance: false, message: false });
    must(&mut s, orchestrator(), Command::TitleRequest { request_id: "h".into(), title: "Other".into() });
    let before = s.clone();
    assert_eq!(exec(&mut s, orchestrator(), continuation("h")).unwrap_err().code, "continuation_request");
    assert_eq!(owner(&s), TaskId::from("t"));
    assert_eq!(s, before);
}

// spec: task-ownership/continuation/delivery-open-is-settled-first [unit]
#[test]
fn a_continuation_waits_until_the_user_settles_the_delivery_of_its_original() {
    let mut s = with_pr();
    let targets = vec![DeliveryTarget::PullRequest { pr_id: PR.into(), head: HEAD.into() }];
    must(&mut s, node("a"), Command::PresentResult {
        attachments: vec![], task_id: "t".into(), interaction_id: "result-t".into(), body: "Done".into(),
        card: CardSpec::delivery("Review the result", &targets, true), targets, is_final: true, nothing_to_review: false, checklist: vec![],
    });
    let refused = exec(&mut s, orchestrator(), continuation("r")).unwrap_err();
    assert_eq!(refused.code, "delivery_open");
    assert_eq!(owner(&s), TaskId::from("t"));
}

// spec: task-ownership/continuation/a-merged-delivery-with-work-left-says-who-takes-what-it-lacks [unit]
#[test]
fn a_continuation_of_merged_work_is_told_the_task_itself_takes_what_it_lacks() {
    let mut s = merged_delivery();
    let refused = exec(&mut s, orchestrator(), continuation("r")).unwrap_err();
    assert_eq!(refused.code, "delivery_open");
    for wanted in ["example/repo#7 is merged", "nothing waits for the user", "t itself takes it to a new pull request"] {
        assert!(refused.message.contains(wanted), "the refusal says «{wanted}»: {}", refused.message);
    }
    assert!(!refused.message.contains("waits for the user's review"), "{}", refused.message);
}

// spec: task-ownership/continuation/cancel-by-orchestrator [unit]
#[test]
fn the_orchestrator_cancels_the_original_and_no_card_is_raised() {
    let mut s = continued();
    let outcome = cancel(&mut s, orchestrator());
    assert_eq!(the(&s, "t").state, TaskState::Cancelled);
    assert!(outcome.created_ids.is_empty(), "no card is raised: {:?}", outcome.created_ids);
    assert_eq!((owner(&s), s.pull_requests[&PrId::from(PR)].state), (TaskId::from("t2"), PrState::Open));
}

// spec: task-ownership/continuation/cancel-by-user [unit]
#[test]
fn the_user_cancels_the_original_and_its_pull_request_stays_open_with_the_continuation() {
    let mut s = continued();
    cancel(&mut s, user());
    assert_eq!(the(&s, "t").state, TaskState::Cancelled);
    assert_eq!((owner(&s), s.pull_requests[&PrId::from(PR)].state), (TaskId::from("t2"), PrState::Open));
    assert!(s.tasks.values().all(|task| !matches!(task.open_pr, Some(OpenPrPending::Close { .. }))), "nothing asks to close it on GitHub");
}

// spec: task-ownership/continuation/never-starts-again [unit]
#[test]
fn the_original_never_gets_a_new_agent_while_its_continuation_is_not_finished() {
    let mut s = continued();
    must(&mut s, node("a"), present("result-t"));
    cancel(&mut s, user());
    let launched = exec(&mut s, orchestrator(), Command::AssignTask { task_id: "t".into(), agent_id: "b".into(), model: None }).unwrap_err();
    let changes = exec(&mut s, user(), Command::SubmitFeedback {
        presentation_id: "result-t".into(), targets: vec![], body: "Do it again".into(), instruction: Instruction::Changes, attachments: vec![], merge_failure: None,
    }).unwrap_err();
    for refused in [launched, changes] {
        assert_eq!(refused.code, "task_continued");
        assert!(refused.message.contains("t2"), "it names the task that continues it: {}", refused.message);
    }
    assert_ne!(the(&s, "t").agent_id, Some("b".into()), "no new agent takes it");
    assert!(s.lifecycle_of(&"t".into()).unwrap().execution().is_none(), "nothing runs it");
}

// spec: task-ownership/continuation/running-original-cannot-take-it-back [unit]
#[test]
fn a_running_original_cannot_register_the_pull_request_again() {
    let mut s = continued();
    let refused = exec(&mut s, node("a"), Command::RegisterPr {
        task_id: "t".into(), pr_id: PR.into(), host: "github.com".into(), repository: "example/repo".into(), number: 7,
        head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
    }).unwrap_err();
    assert_eq!(refused.code, "pr_owned_by_other_task");
    assert_eq!(owner(&s), TaskId::from("t2"));
}

// spec: task-ownership/continuation/sweep-sees-the-continuation [unit]
#[test]
fn the_sweep_counts_the_continuation_as_the_owner_of_the_branch_it_inherited() {
    let mut s = continued();
    cancel(&mut s, user());
    assert!(s.branch_has_live_task("worktree-t"));
    let status = OpenPrStatus { state: PrState::Open, head: HEAD.into(), base: "main".into(), mergeable: PrMergeable::Clean, checks: PrChecks::Passed };
    let before = s.clone();
    must(&mut s, Actor::System, Command::AdoptOpenPr { task_id: "t".into(), pr_id: PR.into(), branch: "worktree-t".into(), status });
    assert_eq!(s.tasks, before.tasks, "the pull request is neither adopted nor closed");
    assert_eq!((owner(&s), s.pull_requests[&PrId::from(PR)].state), (TaskId::from("t2"), PrState::Open));
}

// spec: task-ownership/continuation/older-continuation-moves-on-cancel [unit]
#[test]
fn a_continuation_an_older_version_recorded_takes_the_pull_request_when_the_original_is_cancelled() {
    for actor in [orchestrator(), user()] {
        let mut s = continued_by_an_older_version();
        assert_eq!(owner(&s), TaskId::from("t"));
        let outcome = cancel(&mut s, actor.clone());
        assert_eq!((owner(&s), s.pull_requests[&PrId::from(PR)].state), (TaskId::from("t2"), PrState::Open), "{actor:?}");
        assert_eq!(the(&s, "t").state, TaskState::Cancelled, "{actor:?}");
        assert!(outcome.created_ids.is_empty(), "{actor:?} raised {:?}", outcome.created_ids);
        assert!(the(&s, "t").open_pr.is_none(), "{actor:?}");
    }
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
// spec: task-ownership/continuation/validated-work-is-delivered [unit]
// spec: task-ownership/continuation/validated-work-is-delivered-2 [unit]
#[test]
fn work_the_original_validated_is_delivered_by_the_task_that_continues_it() {
    let mut s = approved();
    validated_task(&mut s, "t-a", None);
    continuing(&mut s, Some("t-a"));
    let ready = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items: vec![], scope: vec![], unpassed: vec![] };
    assert_eq!(exec(&mut s, node("a"), ready).unwrap_err().code, "nothing_to_validate");
    must(&mut s, node("a"), present_done("result-1"));
    delivered(&s);
}

// spec: task-ownership/continuation/whole-chain-counts [unit]
#[test]
fn validations_count_along_the_whole_chain_of_continuations() {
    let mut s = approved();
    validated_task(&mut s, "t-a", None);
    validated_task(&mut s, "t-b", Some("t-a"));
    s.tasks.get_mut(&TaskId::from("t-b")).unwrap().validation.records.clear();
    continuing(&mut s, Some("t-b"));
    must(&mut s, node("a"), present_done("result-1"));
    delivered(&s);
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

// spec: task-ownership/continuation/records-of-any-task-count [unit]
#[test]
fn a_valid_entry_a_task_it_does_not_continue_recorded_counts_too() {
    let mut s = approved();
    validated_task(&mut s, "t-x", None);
    assert_eq!(the(&s, "t-x").request_id, the(&s, "t").request_id, "a task of the same request");
    continuing(&mut s, None);
    must(&mut s, node("a"), present_done("result-1"));
    delivered(&s);
}

// spec: task-ownership/continuation/stored-continuation-delivers [unit]
#[test]
fn a_continuation_stored_by_version_0_3_72_delivers_what_its_original_validated() {
    let mut s = approved();
    validated_task(&mut s, "t-a", None);
    continuing(&mut s, Some("t-a"));
    let stored = serde_json::to_value(&s).unwrap();
    assert_eq!(stored["tasks"]["t"]["continues"], "t-a");
    assert!(stored["tasks"]["t"]["validation"].get("records").is_none_or(|records| records.as_array().is_some_and(Vec::is_empty)));
    assert_eq!(stored["tasks"]["t-a"]["validation"]["records"][0]["subject"], UNIT);
    let mut read: DomainState = serde_json::from_value(stored).expect("the state stored by 0.3.72 still reads");
    must(&mut read, node("a"), present_done("result-1"));
    delivered(&read);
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
    must(&mut s, node("b"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: C1.into(), items: round_items(), scope: vec![], unpassed: vec![] });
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

// spec: validation-rounds/blocked-delivery/met-round-hands-back [unit]
#[test]
fn a_validator_whose_round_is_all_met_hands_the_work_back_to_an_implementer() {
    let mut s = staged_validating();
    meet_all(&mut s, "c");
    must(&mut s, node("c"), Command::EndValidation { task_id: "t".into(), findings: CONFLICT.into() });
    let task = the(&s, "t");
    let round = task.validation.current().unwrap();
    assert_eq!((round.number, round.state.as_str(), round.findings.as_deref()), (1, "blocked", Some(CONFLICT)));
    for item in round_items() {
        assert_eq!(task.validation.record(&item.subject, item.kind, &item.inputs).map(|record| record.verdict), Some(ValidationVerdict::Met), "{} stays met", item.subject);
    }
    let handover = task.stages.handover.clone().expect("an implementer takes the work");
    assert_eq!((handover.to, handover.cause), (ExecutionRole::Implementer, HandoverCause::ValidationBlocked { round: 1 }));
    assert_eq!(task.validation.failed, 0);
}

// spec: validation-rounds/blocked-delivery/unrun-twice-returns-to-the-implementer [unit]
#[test]
fn work_two_validators_could_not_run_all_of_goes_to_an_implementer_without_a_card() {
    let mut s = staged_validating();
    must(&mut s, node("c"), judged(PART, ValidationKind::Adequate, ValidationVerdict::Met));
    must(&mut s, node("c"), judged(UNIT, ValidationKind::Suite, ValidationVerdict::Incomplete));
    must(&mut s, node("c"), Command::EndValidation { task_id: "t".into(), findings: "the repository's checks fail".into() });
    next_stage(&mut s, "d", 4);
    must(&mut s, node("d"), Command::EndValidation { task_id: "t".into(), findings: "the repository's checks still fail".into() });
    let task = the(&s, "t");
    assert_eq!(task.validation.current().unwrap().state.as_str(), "blocked");
    let handover = task.stages.handover.clone().expect("an implementer takes the work");
    assert_eq!((handover.to, handover.cause), (ExecutionRole::Implementer, HandoverCause::ValidationBlocked { round: 1 }));
    assert_eq!((task.validation.failed, task.validation.exhausted.clone()), (0, None));
    assert!(!s.interactions.keys().any(|id| id.0.ends_with("-stuck")), "no card asks the user");
}

// spec: validation-rounds/blocked-delivery/answer-twice [unit]
#[test]
fn a_second_end_of_a_blocked_round_is_refused() {
    let mut s = staged_validating();
    block(&mut s, "c");
    let before = the(&s, "t").stages.handover.clone();
    let told_implementer = |s: &DomainState| told(s).iter().filter(|text| **text == stage_input(ExecutionRole::Implementer)).count();
    let handed = told_implementer(&s);
    let again = exec(&mut s, node("c"), Command::EndValidation { task_id: "t".into(), findings: CONFLICT.into() }).unwrap_err();
    assert_eq!(again.code, "no_validation");
    assert_eq!(the(&s, "t").stages.handover, before, "the one handover stays as it was");
    assert_eq!(before.map(|handover| (handover.to, handover.cause)), Some((ExecutionRole::Implementer, HandoverCause::ValidationBlocked { round: 1 })));
    assert_eq!(told_implementer(&s), handed, "the refused end hands nothing over again");
}

// spec: validation-rounds/blocked-delivery/delivers-without-new-validator [unit]
#[test]
fn work_whose_validations_still_hold_after_the_update_is_delivered_by_the_implementer() {
    let mut s = staged_validating();
    block(&mut s, "c");
    next_stage(&mut s, "i", 4);
    assert_eq!(the(&s, "t").stages.role(), Some(ExecutionRole::Implementer));
    pushed(&mut s, C2);
    must(&mut s, Actor::System, pr_reading(C2, vec![], vec![LIB.into()]));
    must(&mut s, node("i"), present_pr("result-1", C2));
    assert_eq!(the(&s, "t").final_presentation, Some("result-1".into()), "the delivery is accepted");
    assert_eq!(the(&s, "t").validation.rounds.len(), 1, "no new round of validation");
}

// spec: validation-rounds/blocked-delivery/validates-only-what-changed [unit]
#[test]
fn after_the_update_only_what_the_spec_engine_lists_is_validated_again() {
    let mut s = staged_validating();
    block(&mut s, "c");
    next_stage(&mut s, "i", 4);
    let changed = ValidationItem { inputs: "sha256:unit-after-c2".into(), ..item(UNIT, ValidationKind::Suite) };
    must(&mut s, node("i"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: C2.into(), items: vec![changed.clone()], scope: vec![], unpassed: vec![] });
    let task = the(&s, "t");
    let round = task.validation.current().unwrap();
    assert_eq!((round.number, round.head.as_str()), (2, C2));
    assert_eq!(round.items.iter().map(|item| (item.subject.as_str(), item.kind, item.inputs.as_str())).collect::<Vec<_>>(), [(UNIT, ValidationKind::Suite, changed.inputs.as_str())]);
    let handover = task.stages.handover.expect("a validator takes it");
    assert_eq!((handover.to, handover.cause), (ExecutionRole::Validator, HandoverCause::ReadyForValidation { round: 2 }));
}

// spec: validation-rounds/blocked-delivery/blocked-not-counted [unit]
#[test]
fn blocked_rounds_do_not_count_toward_the_limit_of_failed_rounds() {
    let mut s = staged_validating();
    block(&mut s, "c");
    let mut generation = 3;
    for round in 2..=4u32 {
        generation += 1;
        next_stage(&mut s, &format!("i{round}"), generation);
        must(&mut s, node(&format!("i{round}")), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: C1.into(), items: round_items(), scope: vec![], unpassed: vec![] });
        generation += 1;
        next_stage(&mut s, &format!("v{round}"), generation);
        if round < 4 {
            block(&mut s, &format!("v{round}"));
        }
    }
    let states: Vec<&str> = the(&s, "t").validation.rounds.iter().map(|round| round.state.as_str()).collect();
    assert_eq!(states, ["blocked", "blocked", "blocked", "validating"]);
    must(&mut s, node("v4"), judged(PART, ValidationKind::Adequate, ValidationVerdict::Unmet));
    must(&mut s, node("v4"), judged(UNIT, ValidationKind::Suite, ValidationVerdict::Met));
    must(&mut s, node("v4"), Command::EndValidation { task_id: "t".into(), findings: "A refund of zero is accepted".into() });
    let task = the(&s, "t");
    assert_eq!(task.validation.current().unwrap().state, RoundState::Failed);
    assert_eq!(task.validation.failed, 1);
    assert_eq!(task.validation.exhausted, None, "no card asks the user how the task goes on");
    let handover = task.stages.handover.expect("an implementer takes the work");
    assert_eq!((handover.to, handover.cause), (ExecutionRole::Implementer, HandoverCause::ValidationFailed { round: 4 }));
}

// spec: validation-rounds/blocked-delivery/without-stages [unit]
#[test]
fn the_agent_of_a_task_without_stages_fixes_what_blocks_its_own_delivery() {
    let mut s = approved();
    must(&mut s, node("a"), ready());
    must(&mut s, node("a"), record(ValidationVerdict::Met));
    must(&mut s, node("a"), Command::EndValidation { task_id: "t".into(), findings: "The pull request conflicts with main".into() });
    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Blocked);
    let said = told(&s);
    let last = said.last().expect("the agent is told how to go on");
    let steps = ["Fix what blocks the delivery", "commit and push", "then call ready_for_validation", "When it answers nothing_to_validate, deliver with present_result"];
    for step in steps {
        assert!(last.contains(step), "it is told «{step}»: {last}");
    }
    assert_eq!((the(&s, "t").stages.handover, runs(&s)), (None, 1), "the task has no handover");
}

// spec: validation-rounds/blocked-delivery/open-round-refusal-names-the-exit [unit]
#[test]
fn the_agent_of_a_task_without_stages_that_changed_its_work_during_its_round_is_told_the_way_out() {
    let mut s = approved();
    must(&mut s, node("a"), ready());
    must(&mut s, node("a"), record(ValidationVerdict::Met));
    let fixed = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: C2.into(), items: vec![item(FULL, ValidationKind::Adequate)], scope: vec![], unpassed: vec![] };
    let refused = exec(&mut s, node("a"), fixed.clone()).unwrap_err();
    assert_eq!(refused.code, "validation_open");
    for wanted in ["If you changed your work after the commit this round validates, for a reason outside your specs",
        "end the round with end_validation saying what changed and why", "then call ready_for_validation on your new commit"] {
        assert!(refused.message.contains(wanted), "the refusal says «{wanted}»: {}", refused.message);
    }
    must(&mut s, node("a"), Command::EndValidation { task_id: "t".into(), findings: "The base branch removed a crate the build named; fixed in c2".into() });
    must(&mut s, node("a"), fixed);
    let round = the(&s, "t").validation.current().cloned().unwrap();
    assert_eq!((round.number, round.head.as_str(), round.state), (2, C2, RoundState::Validating), "the way out it names is accepted");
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

// spec: validation-rounds/blocked-delivery/a-valid-entry-needs-no-validation [unit]
#[test]
fn a_valid_ledger_entry_no_validator_recorded_needs_no_validation() {
    let mut s = approved();
    let full = item(FULL, ValidationKind::Adequate);
    let unit_c1 = ValidationItem { subject: UNIT.into(), kind: ValidationKind::Suite, inputs: "sha256:unit-c1".into() };
    must(&mut s, node("a"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: C1.into(), items: vec![full, unit_c1.clone()], scope: vec![], unpassed: vec![] });
    must(&mut s, node("a"), record(ValidationVerdict::Met));
    must(&mut s, node("a"), Command::RecordValidation {
        task_id: "t".into(), subject: UNIT.into(), check: ValidationKind::Suite, verdict: ValidationVerdict::Met, reasoning: None, nearest_wrong: None,
        output: Some("test result: ok".into()), evidence: vec![], inputs: unit_c1.inputs.clone(), listed: None, head: None,
    });
    must(&mut s, node("a"), Command::EndValidation { task_id: "t".into(), findings: "The build is broken on this commit".into() });
    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Blocked);
    must(&mut s, Actor::System, nothing_listed_at(C2, None));
    assert_eq!(the(&s, "t").validation.record(UNIT, ValidationKind::Suite, "sha256:unit-c2").map(|record| record.verdict), None, "no validator recorded billing/unit at its fingerprint on c2");

    let refused = exec(&mut s, node("a"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: C2.into(), items: vec![], scope: vec![], unpassed: vec![] }).unwrap_err();

    assert_eq!(refused.code, "nothing_to_validate");
    assert_eq!(the(&s, "t").validation.rounds.len(), 1, "no round opens");
    must(&mut s, node("a"), present_marked("result-1"));
    assert_eq!(the(&s, "t").final_presentation, Some("result-1".into()), "the delivery at c2 is accepted");
}

// spec: validation-rounds/blocked-delivery/round-and-delivery-agree [unit]
#[test]
fn recording_what_a_round_lists_lets_its_delivery_through() {
    let mut s = approved();
    must(&mut s, node("a"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: C1.into(), items: vec![item(FULL, ValidationKind::Adequate)], scope: vec![], unpassed: vec![] });
    must(&mut s, node("a"), record(ValidationVerdict::Met));
    must(&mut s, node("a"), Command::EndValidation { task_id: "t".into(), findings: "The build is broken on this commit".into() });
    let unit = ValidationItem { subject: UNIT.into(), kind: ValidationKind::Suite, inputs: "sha256:unit-c2".into() };
    must(&mut s, node("a"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: C2.into(), items: vec![unit.clone()], scope: vec![], unpassed: vec![] });
    let round = the(&s, "t").validation.current().cloned().unwrap();
    assert_eq!((round.number, round.head.as_str(), round.state), (2, C2, RoundState::Validating));
    assert_eq!(round.items.iter().map(|item| (item.subject.as_str(), item.kind, item.inputs.as_str())).collect::<Vec<_>>(), [(UNIT, ValidationKind::Suite, "sha256:unit-c2")]);

    must(&mut s, node("a"), Command::RecordValidation {
        task_id: "t".into(), subject: UNIT.into(), check: ValidationKind::Suite, verdict: ValidationVerdict::Met, reasoning: None, nearest_wrong: None,
        output: Some("test result: ok".into()), evidence: vec![], inputs: unit.inputs.clone(), listed: None, head: None,
    });
    let c3 = "c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3";
    must(&mut s, Actor::System, nothing_listed_at(c3, Some(C2)));
    must(&mut s, node("a"), present_marked("result-1"));

    assert_eq!(the(&s, "t").final_presentation, Some("result-1".into()), "the delivery at c3, which adds the ledger entry, is accepted");
}

// spec: validation-rounds/blocked-delivery/conflict-refusal-names-the-exit [unit]
#[test]
fn the_refusal_of_a_validators_conflicting_pull_request_names_the_exit() {
    let mut s = staged_validating();
    meet_all(&mut s, "c");
    let mut implementer = s.clone();
    implementer.tasks.get_mut(&TaskId::from("t")).unwrap().stages.runs.retain(|run| run.role != Some(ExecutionRole::Validator));
    let theirs = presentation_conflicts(&implementer, &"t".into(), "https://github.com/owner/repo/pull/1", "main");
    assert!(theirs.message.contains("rebase") && !theirs.message.contains("end_validation"), "anyone but the validator updates its branch: {}", theirs.message);
    let refusal = presentation_conflicts(&s, &"t".into(), "https://github.com/owner/repo/pull/1", "main");
    assert_eq!(refusal.code, "pr_conflicts", "the result is refused with pr_conflicts");
    let refused = refusal.message;
    for wanted in ["conflicts with its base branch main", "End your round with end_validation", "saying in your findings what blocks the delivery",
        "every validation you recorded stays recorded", "an implementer resolves the conflicts", "never rebases"] {
        assert!(refused.contains(wanted), "the refusal says «{wanted}»: {refused}");
    }
    assert!(!refused.contains("git rebase") && !refused.contains("git merge"), "{refused}");
    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Validating, "the refusal leaves the round open for end_validation");
    must(&mut s, node("c"), Command::EndValidation { task_id: "t".into(), findings: CONFLICT.into() });
    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Blocked, "the exit it names is accepted");
}

// spec: validation-rounds/blocked-delivery/changed-refusal-names-the-exit [unit]
#[test]
fn the_refusal_of_a_validators_own_changes_names_the_exit() {
    let mut s = staged_validating();
    meet_all(&mut s, "c");
    pushed(&mut s, C2);
    must(&mut s, Actor::System, pr_reading(C2, vec![], vec![LIB.into()]));
    let refused = exec(&mut s, node("c"), present_pr("result-1", C2)).unwrap_err();
    assert_eq!(refused.code, "changed_after_validation");
    for wanted in [LIB, "take those changes out", &format!("only the ledger differs from {C1}"), "end your round with end_validation", "lies outside your specs"] {
        assert!(refused.message.contains(wanted), "the refusal says «{wanted}»: {}", refused.message);
    }
    assert_eq!(the(&s, "t").final_presentation, None);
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
    must(&mut s, node("b"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items: staged_items(), scope: vec!["README.md".into()], unpassed: vec![] });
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

// spec: task-cancel/cancel/cancel-in-validation [unit]
#[test]
fn the_orchestrators_cancel_of_a_staged_task_in_validation_ends_it_and_closes_its_pull_request() {
    let mut s = in_validation();
    let cards = user_cards(&s);
    let outcome = cancel_t(&mut s).unwrap();
    closes_the_pr(&s);
    assert!(outcome.effect.iter().any(|line| line == CLOSED_LINE), "{:?}", outcome.effect);
    assert!(the(&s, "t").wrap_up.close_cancelled, "Alondra closes the validator's node");
    assert!(outcome.effects.iter().any(|effect| matches!(effect, DomainEffect::NotifyAgent { agent_id, .. } if agent_id.0 == "c")), "{:?}", outcome.effects);
    assert_eq!(the(&s, "t").stages.handover, None, "no validator is owed");
    assert_eq!(user_cards(&s), cards, "no card reaches the user");
}

// spec: task-cancel/cancel/validated-pr-closed [unit]
#[test]
fn an_open_pull_request_already_validated_is_closed_and_never_delivered_by_a_cancel() {
    let mut s = validated();
    cancel_t(&mut s).unwrap();
    closes_the_pr(&s);
    assert_eq!(delivery_cards(&s), 0);
}

// spec: task-cancel/cancel/owed-change-dropped [unit]
#[test]
fn a_cancel_drops_the_change_of_role_the_task_owes_or_started() {
    for started in [false, true] {
        let mut s = owes_validator();
        if started {
            begin(&mut s, "stage-3").unwrap();
        }
        let before = runs(&s);
        cancel_t(&mut s).unwrap();
        let t = the(&s, "t");
        assert_eq!((t.stages.handover, t.pending_selection), (None, None), "started: {started}");
        assert_eq!(begin(&mut s, "stage-4").unwrap_err().code, "task_ending", "Alondra starts no change of role");
        assert_eq!(runs(&s), before);
    }
}

// spec: task-cancel/cancel/second-cancel-refused [unit]
#[test]
fn a_second_cancel_while_the_node_closes_is_refused_and_changes_nothing() {
    let mut s = in_validation();
    cancel_t(&mut s).unwrap();
    let cancelled = s.clone();
    assert_eq!(cancel_t(&mut s).unwrap_err().code, "task_not_active");
    assert_eq!(s, cancelled);
}

// spec: task-cancel/cancel/delivered-pr-refused [unit]
#[test]
fn a_cancel_of_a_task_whose_pull_request_waits_for_the_user_is_refused() {
    let mut s = delivered_staged();
    let delivered = s.clone();
    assert_eq!(cancel_t(&mut s).unwrap_err().code, "open_pr_delivered");
    assert_eq!(s, delivered);
}

// spec: task-cancel/cancel/unanswered-user-message-refused [unit]
#[test]
fn a_cancel_with_a_message_of_the_user_unanswered_is_refused() {
    let mut s = in_validation();
    must(&mut s, Actor::System, Command::TellNode { task_id: "t".into(), text: "Check the partial refunds too".into(), from_user: true, answers: None });
    let told = s.clone();
    assert_eq!(cancel_t(&mut s).unwrap_err().code, "pending_user_message");
    assert_eq!(s, told, "no change of role is owed that was not before");
}

// spec: task-cancel/cancel/stored-delivery-cancelled [unit]
#[test]
fn a_close_an_older_version_left_delivering_is_cancelled() {
    let mut s = in_validation();
    s.tasks.get_mut(&TaskId::from("t")).unwrap().open_pr = Some(OpenPrPending::Deliver { result: Some("The validator was closed".into()), unvalidated: false });
    let stored = serde_json::to_value(&s).unwrap();
    let mut read: DomainState = serde_json::from_value(stored).expect("the state stored by 0.3.72 still reads");
    cancel_t(&mut read).unwrap();
    closes_the_pr(&read);
}

// spec: task-cancel/cancel/stall-close-in-validation [unit]
#[test]
fn closing_the_case_of_a_stopped_validator_is_refused_and_changes_nothing() {
    let mut s = in_validation();
    let case = stall(&mut s, 3, "turn-v");
    let before = s.clone();
    let refused = exec(&mut s, orchestrator(), Command::SettleStall { case_id: case.clone(), task_id: "t".into(),
        outcome: StallOutcome::Close { result: "The validator cannot run the suites".into() } }).unwrap_err();
    assert_eq!(refused.code, "stall_never_closes");
    assert!(refused.message.contains("cancel_task"), "it says a task is cancelled on purpose: {}", refused.message);
    assert_eq!(s, before, "the task, its pull request and the case are unchanged");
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

// spec: task-cancel/cancel/alondra-closes-past-limit [unit]
#[test]
fn past_the_limit_of_stops_alondra_cancels_nothing_and_the_task_waits_for_the_user() {
    let (s, card) = validator_stopped_past_the_limit();
    let t = the(&s, "t");
    assert!(!t.over() && t.ending.is_none(), "the task is not cancelled");
    assert_eq!((t.open_pr.clone(), t.final_presentation.clone(), delivery_cards(&s)), (None, None, 0), "the pull request is neither closed nor delivered");
    assert_eq!(s.pull_requests[&PrId::from(PR)].state, PrState::Open);
    assert!(s.host_releasable(&"t".into()), "the validator rests on the card, so its host ends");
    assert_eq!((t.stages.handover.clone(), t.pending_selection.clone()), (None, None), "no change of role is owed and no new agent starts");
    assert_eq!(s.interactions.values().filter(|i| i.recipient == Recipient::User && s.open(i)).map(|i| i.id.clone()).collect::<Vec<_>>(), [card.clone()],
        "one card for the user");
    assert_eq!(options(&s, &card), [STOPPED_GO_ON, STOPPED_REVIEW_AS_IS, STOPPED_CANCEL]);
    let body = &s.interactions[&card].card.content.as_ref().expect("what it lacks").body;
    assert!(body.contains("has recorded no result") && body.contains(LAST_WORDS), "{body}");

    let mut stored = in_validation();
    let case = stall(&mut stored, 3, "turn-v");
    stored.tasks.get_mut(&TaskId::from("t")).unwrap().stalls = STALL_ATTEMPTS + 1;
    must(&mut stored, Actor::System, Command::SettleStall { case_id: case.clone(), task_id: "t".into(), outcome: StallOutcome::Unsettled });
    assert!(matches!(last(&stored, "t"), LifecycleRecord::Answered { text: Some(text), .. } if text == UNSETTLED_INSTRUCT),
        "a case an older version opened past the limit cancels nothing either: the node goes on, and its next stop waits for the user");
    assert!(!the(&stored, "t").over() && the(&stored, "t").open_pr.is_none());
}

// spec: task-cancel/cancel/stall-close-after-delivery [unit]
#[test]
fn a_node_that_stops_past_the_limit_while_its_delivery_waits_leaves_that_card_alone() {
    let mut s = delivered_staged();
    let delivery = the(&s, "t").final_presentation.clone().expect("the delivery card");
    must(&mut s, Actor::System, Command::TellNode { task_id: "t".into(), text: "Check the base of your pull request".into(), from_user: true, answers: None });
    start_turn(&mut s, 3, "turn-d");
    s.tasks.get_mut(&TaskId::from("t")).unwrap().stalls = STALL_ATTEMPTS;
    let cards = user_cards(&s);
    let case = stall(&mut s, 3, "turn-d");
    must(&mut s, Actor::System, Command::SettleStall { case_id: case.clone(), task_id: "t".into(), outcome: StallOutcome::Unsettled });
    assert!(!s.open(&s.interactions[&case]), "Alondra settled its last case");
    let t = the(&s, "t");
    assert_eq!((t.ending, t.open_pr.clone(), t.final_presentation.as_ref()), (None, None, Some(&delivery)));
    assert!(s.open(&s.interactions[&delivery]), "the delivery still waits for the user");
    assert_eq!(user_cards(&s), cards, "no other card is raised");
}

fn choose(s: &mut DomainState, card: &InteractionId, option: &str, text: Option<&str>) {
    let inputs = text.map(|text| BTreeMap::from([(ANSWER_TEXT.to_owned(), InputValue::Text(text.into()))])).unwrap_or_default();
    must(s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card.clone(), option_id: option.into(), inputs });
}

// spec: node-stall/stall/user-goes-on [unit]
#[test]
fn the_user_lets_a_stopped_task_go_on_with_a_note() {
    let (mut s, card) = validator_stopped_past_the_limit();
    let before = runs(&s);
    choose(&mut s, &card, STOPPED_GO_ON, Some("Free space in the build cache first"));
    assert!(matches!(last(&s, "t"), LifecycleRecord::Answered { text: Some(text), .. } if text.contains("Free space in the build cache first")), "{:?}", last(&s, "t"));
    assert!(!s.lifecycle_of(&"t".into()).unwrap().pending_inputs().is_empty(), "the validator starts again with the note");
    assert_eq!((the(&s, "t").stages.role(), runs(&s)), (Some(ExecutionRole::Validator), before), "the stage it was in");
    assert_eq!(the(&s, "t").stalls, 0, "its count of stops starts again");
}

// spec: node-stall/stall/user-reviews-as-is [unit]
#[test]
fn the_user_reviews_the_pull_request_of_a_stopped_task_as_it_is() {
    let (mut s, card) = validator_stopped_past_the_limit();
    choose(&mut s, &card, STOPPED_REVIEW_AS_IS, None);
    assert_eq!(the(&s, "t").open_pr, Some(OpenPrPending::Deliver { result: Some(NOT_VALIDATED_RESULT.into()), unvalidated: true }));
    must(&mut s, Actor::System, Command::SettleOpenPr { task_id: "t".into(), status: OpenPrStatus {
        state: PrState::Open, head: PR_HEAD.into(), base: "main".into(), mergeable: PrMergeable::Clean, checks: PrChecks::Passed } });
    assert_eq!(delivery_cards(&s), 1, "the delivery card reaches the user");
    let delivery = s.interactions.values().find(|i| i.system_card == Some(SystemCard::OpenPrDelivery)).unwrap();
    assert!(delivery.card.content.as_ref().is_some_and(|content| content.body.contains("was not validated")), "{:?}", delivery.card.content);
    assert_eq!(the(&s, "t").stages.handover, None, "no validator starts");
}

// spec: node-stall/stall/user-cancels [unit]
#[test]
fn the_user_cancels_a_stopped_task_from_its_card() {
    let (mut s, card) = validator_stopped_past_the_limit();
    choose(&mut s, &card, STOPPED_CANCEL, None);
    closes_the_pr(&s);
}

// spec: node-stall/stall/wake-names-unpresented-pr [unit]
#[test]
fn a_node_that_registered_its_pull_request_and_stopped_is_told_to_present_it() {
    let mut s = with_pr();
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-1".into(), failure: None, failed: None });
    let LifecycleRecord::TurnEnded { wake: Some(_), text: Some(text), .. } = last(&s, "t") else { panic!("woken: {:?}", last(&s, "t")) };
    assert!(text.contains("Your pull request example/repo#7 is open and not presented: present it with present_result, or ask the user with ask."), "{text}");
    assert!(!s.interactions.values().any(is_stall_case), "no stall case is opened");
}

// spec: node-stall/stall/wake-names-missing-validation [unit]
#[test]
fn a_validator_that_stopped_before_recording_is_told_to_record_its_results() {
    let (mut s, turn) = validator_with_nothing_waiting();
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 3, turn, failure: None, failed: None });
    let LifecycleRecord::TurnEnded { wake: Some(_), text: Some(text), .. } = last(&s, "t") else { panic!("woken: {:?}", last(&s, "t")) };
    assert!(text.contains("You validate round 1 of task t and have recorded no result: record each one with record_validation, then deliver or send the work back with end_validation."), "{text}");
}

// spec: node-stall/stall/wake-ignores-what-the-node-wrote [unit]
#[test]
fn the_wake_depends_on_the_tasks_state_alone() {
    let wake = |said: &str| {
        let mut s = with_pr();
        must(&mut s, Actor::System, Command::RecordLastWords { agent_id: "a".into(), text: said.into() });
        must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-1".into(), failure: None, failed: None });
        let LifecycleRecord::TurnEnded { text: Some(text), .. } = last(&s, "t") else { panic!("woken: {:?}", last(&s, "t")) };
        text
    };
    assert_eq!(wake("I am done, everything is delivered"), wake("The disk is full and nothing runs"));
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

// spec: node-stall/stall/short-disk-wakes-at-once [unit]
#[test]
fn a_validator_whose_turn_ends_while_the_disk_is_short_is_woken_at_once_and_counted() {
    let s = validator_stopped_with_a_short_disk();
    let text = woken_with(&s);
    assert!(s.disk_short, "the disk is still short");
    assert!(text.contains("You validate round 1 of task t and have recorded no result"), "{text}");
    assert!(text.lines().any(|line| line == "The disk has less room than one more build needs. If that stopped you, call wait_for_machine with resource disk and end your turn. If you wait for the user, send them a card: they do not read what you write here."), "{text}");
    let lifecycle = s.lifecycle_of(&"t".into()).unwrap();
    assert_eq!((lifecycle.pending_inputs().len(), lifecycle.empty_turns()), (1, 1), "the wake waits to reach it and the stop is counted");
    assert_ne!(the(&s, "t").running_reason, Some(RunningReason::Disk));
}

// spec: node-stall/stall/room-leaves-out-the-disk-line [unit]
#[test]
fn with_room_on_the_disk_the_wake_does_not_mention_it() {
    let (mut s, turn) = validator_with_nothing_waiting();
    must(&mut s, Actor::System, Command::RecordDiskRoom { short: true });
    must(&mut s, Actor::System, Command::RecordDiskRoom { short: false });
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 3, turn, failure: None, failed: None });
    let text = woken_with(&s);
    assert!(!text.lines().any(|line| line.starts_with("The disk has less room")), "{text}");
}

// spec: node-stall/stall/short-disk-reaches-the-orchestrator [unit]
#[test]
fn a_node_that_keeps_stopping_while_the_disk_is_short_reaches_the_orchestrator() {
    let (mut s, turn) = validator_with_nothing_waiting();
    must(&mut s, Actor::System, Command::RecordDiskRoom { short: true });
    let case = stall(&mut s, 3, &turn);
    assert!(s.disk_short && s.open(&s.interactions[&case]));
    let wakes = s.lifecycle_journal[&TaskId::from("t")].iter()
        .filter(|record| matches!(record, LifecycleRecord::TurnEnded { text: Some(text), .. } if text.contains(SHORT_DISK_WAKE))).count();
    assert_eq!(wakes, usize::from(alondra_domain::EMPTY_TURN_WAKES));
}

// spec: node-stall/stall/wake-names-plan-sent-back [unit]
#[test]
fn a_node_whose_plan_was_sent_back_and_stopped_is_told_to_present_it_again() {
    let mut s = unstaged();
    start_turn(&mut s, 1, "turn-a");
    must(&mut s, Actor::System, plan_card());
    answer(&mut s, plan_id(), Hold::REQUEST_CHANGES, Some("Write it to a file first")).unwrap();
    must(&mut s, Actor::System, Command::RecordDecisionSettled { task_id: "t".into(), generation: 1, epoch: 7 });
    assert_eq!(s.empty_turn(&"t".into()), EmptyTurn::PlanSentBack);
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-a".into(), failure: None, failed: None });
    let text = woken_with(&s);
    assert!(text.contains("The user sent your plan back with changes and has no new one in front of them: present it again through plan mode, or ask for what you need with ask."), "{text}");
    assert!(!s.interactions.values().any(is_stall_case), "no stall case is opened");
}

/// What 0.3.104 recorded when a turn ended empty with the disk short: a wait for the machine.
// spec: node-stall/stall/stored-assumed-disk-wait [unit]
#[test]
fn a_node_an_older_version_left_waiting_for_the_disk_by_assumption_is_woken_once() {
    let mut value = serde_json::to_value(validator_stopped_with_a_short_disk()).unwrap();
    let journal = value["lifecycle_journal"]["t"].as_array_mut().expect("the journal of the task");
    let ended = journal.last_mut().unwrap().as_object_mut().unwrap();
    let ended = if ended.contains_key("data") { ended["data"].as_object_mut().unwrap() } else { ended };
    ended.remove("wake");
    ended.remove("text");
    ended.insert("awaits".into(), serde_json::json!({ "on": "machine" }));
    let mut s: DomainState = serde_json::from_value(value).unwrap();
    s.derive_loaded_states();
    assert_eq!(s.lifecycle_of(&"t".into()).unwrap().awaits(), Some(&alondra_domain::Await::Machine));
    for _ in 0..3 {
        must(&mut s, Actor::System, Command::RecordDiskRoom { short: true });
    }
    let woken: Vec<String> = s.lifecycle_journal[&TaskId::from("t")].iter()
        .filter_map(|record| match record { LifecycleRecord::AwaitEnded { wake: Some(_), text, .. } => text.clone(), _ => None }).collect();
    assert_eq!(woken.len(), 1, "{woken:?}");
    assert!(woken[0].contains("You validate round 1 of task t"), "{woken:?}");
    assert_eq!(s.lifecycle_of(&"t".into()).unwrap().pending_inputs().len(), 1);
}

// spec: node-stall/stall/delivered-node-owing-nothing-is-not-paused [unit]
#[test]
fn a_node_that_delivered_and_ends_its_turn_is_not_paused_for_the_disk() {
    let mut s = delivered_staged_mid_turn();
    must(&mut s, Actor::System, Command::RecordDiskRoom { short: true });
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 3, turn: "turn-v".into(), failure: None, failed: None });
    assert!(matches!(last(&s, "t"), LifecycleRecord::TurnEnded { awaits: None, .. }), "the delivered node waits for no room: {:?}", last(&s, "t"));
    let pending = s.lifecycle_of(&"t".into()).unwrap().pending_inputs().len();
    must(&mut s, Actor::System, Command::RecordDiskRoom { short: false });
    assert!(!matches!(last(&s, "t"), LifecycleRecord::Told { text: Some(text), .. } if text == DISK_ROOM_AGAIN), "{:?}", last(&s, "t"));
    assert_eq!(s.lifecycle_of(&"t".into()).unwrap().pending_inputs().len(), pending, "nobody is told the disk has room");
}

// spec: node-stall/stall/delivery-owing-work-is-woken [unit]
#[test]
fn a_delivery_the_user_sent_back_is_woken_when_its_turn_ends_while_the_disk_is_short() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    deliver(&mut s, "t", "a", "result");
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-1".into(), failure: None, failed: None });
    let instruction = Instruction::Changes;
    must(&mut s, user(), Command::SubmitFeedback { merge_failure: None, attachments: vec![], presentation_id: "result".into(),
        targets: vec![DeliveryTarget::Text { text: "Done".into() }], body: "Pass the MCP variables too".into(), instruction });
    must(&mut s, Actor::System, Command::TellNode { task_id: "t".into(), text: instruction.message("Pass the MCP variables too"), from_user: false, answers: None });
    start_turn(&mut s, 1, "turn-2");
    must(&mut s, Actor::System, Command::RecordDiskRoom { short: true });
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-2".into(), failure: None, failed: None });
    let lifecycle = s.lifecycle_of(&"t".into()).unwrap();
    assert!(s.disk_short && lifecycle.awaits().is_none(), "{:?}", last(&s, "t"));
    assert_eq!((lifecycle.pending_inputs().len(), lifecycle.empty_turns()), (1, 1), "it is woken and the stop is counted: {:?}", last(&s, "t"));
    assert_aggregate_rules(&s);
}

// spec: task-ownership/continuation/pr-registered-after-continuation-moves-on-cancel [unit]
#[test]
fn a_pull_request_the_original_registered_after_it_was_continued_moves_on_cancel() {
    for canceller in [orchestrator(), user()] {
        let mut s = continued();
        const LATE: &str = "github.com/example/repo#9";
        must(&mut s, node("a"), Command::RegisterPr {
            task_id: "t".into(), pr_id: LATE.into(), host: "github.com".into(), repository: "example/repo".into(), number: 9,
            head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
        });
        assert_eq!(s.pull_requests[&PrId::from(LATE)].task_id, TaskId::from("t"));
        let cards = user_cards(&s);
        cancel(&mut s, canceller.clone());
        assert!(the(&s, "t").cancelled(), "{canceller:?}");
        assert_eq!(user_cards(&s), cards, "{canceller:?}: no card is raised for it");
        for pr in [PR, LATE] {
            let held = &s.pull_requests[&PrId::from(pr)];
            assert_eq!((held.task_id.clone(), held.state), (TaskId::from("t2"), PrState::Open), "{canceller:?}: {pr} goes to the continuation, open");
        }
        assert_eq!(the(&s, "t").open_pr, None, "{canceller:?}: nothing closes them on GitHub");
        must(&mut s, Actor::System, Command::RegisterAgent { agent_id: "d".into(), name: "d".into(), at: 0 });
        must(&mut s, Actor::System, Command::AdmitExecution { provider: alondra_core::accounts::Provider::Claude,
            task_id: "t2".into(), agent_id: "d".into(), conversation: "conversation-t2".into(), instance: "instance-t2".into(), host: "sdk-host".into(), model: None,
            account: None, leaves_limit: None,
        });
        let registered = exec(&mut s, node("d"), Command::RegisterPr {
            task_id: "t2".into(), pr_id: LATE.into(), host: "github.com".into(), repository: "example/repo".into(), number: 9,
            head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
        });
        assert!(registered.as_ref().is_ok() || registered.as_ref().is_err_and(|error| error.code == "no_effect"),
            "{canceller:?}: the agent of t2 registering it is accepted: it is already t2's: {registered:?}");
    }
}

// spec: task-ownership/continuation/no-change-of-role-while-continued [unit]
#[test]
fn a_staged_original_never_changes_role_while_a_task_continues_it() {
    let mut s = owes_validator();
    must(&mut s, orchestrator(), continuation("r"));
    let refused = begin(&mut s, "stage-3").unwrap_err();
    assert_eq!(refused.code, "task_continued");
    assert!(refused.message.contains("t2"), "{}", refused.message);
    assert_eq!(the(&s, "t").pending_selection, None);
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
// spec: task-flow/boundary/rules-reach-nothing-outside [unit]
#[test]
fn the_rules_of_the_task_flow_never_reach_the_disk_the_network_a_program_or_a_thread() {
    for (path, source) in OWNED {
        for reached in ["std::fs", "std::process", "std::net", "std::thread"] {
            assert!(!source.contains(reached), "{path} uses {reached}");
        }
    }
}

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

// spec: delivery-coverage/uncovered-files/uncovered-refused [unit]
#[test]
fn a_delivery_that_changes_a_file_no_spec_covers_is_refused_naming_it_and_the_way_out() {
    let mut s = with_pr();
    let (paths, count) = without_spec(&["tools/report.py"]);
    must(&mut s, Actor::System, covering(HEAD, true, paths, count, vec![]));

    let refused = exec(&mut s, node("a"), present_pull_request("result-1", PR, HEAD)).unwrap_err();

    assert_eq!(refused.code, "files_without_spec");
    assert!(refused.message.contains("tools/report.py"), "{}", refused.message);
    for way_out in ["boundary.toml", "`ignore`", "alondra.toml", "changes of specs the user approves"] {
        assert!(refused.message.contains(way_out), "the refusal lacks «{way_out}»: {}", refused.message);
    }
    assert!(!is_presented(&s, "result-1"), "nothing is presented");
}

// spec: delivery-coverage/uncovered-files/every-task-of-the-project [unit]
#[test]
fn every_kind_of_task_of_a_project_with_specs_is_held_for_a_file_no_spec_covers() {
    let (paths, count) = without_spec(&["tools/report.py"]);

    let mut staged = staged_validating();
    must(&mut staged, Actor::System, covering(C1, true, paths.clone(), count, vec![]));
    let staged_targets = vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: C1.into() }];

    let mut own_specs = approved();
    must(&mut own_specs, node("a"), Command::RegisterPr {
        task_id: "t".into(), pr_id: PR.into(), host: "github.com".into(), repository: "example/repo".into(), number: 7,
        head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
    });
    must(&mut own_specs, Actor::System, covering(HEAD, true, paths.clone(), count, vec![]));

    let mut no_specs = with_pr();
    must(&mut no_specs, Actor::System, covering(HEAD, true, paths.clone(), count, vec![]));

    let targets = vec![DeliveryTarget::PullRequest { pr_id: PR.into(), head: HEAD.into() }];
    assert!(the(&own_specs, "t").validates_itself() && !the(&no_specs, "t").gated() && the(&staged, "t").stages.staged);
    for (kind, check) in [
        ("a task in stages", staged.delivery_check(&"t".into(), &staged_targets)),
        ("a task without stages whose specs were approved", own_specs.delivery_check(&"t".into(), &targets)),
        ("a task without stages and without specs", no_specs.delivery_check(&"t".into(), &targets)),
    ] {
        assert_eq!(files_without_spec(check), (paths.clone(), count), "{kind}");
    }
}

// spec: delivery-coverage/uncovered-files/covered-by-another-component [unit]
#[test]
fn a_delivery_whose_files_are_all_covered_is_presented() {
    let mut s = with_pr();
    must(&mut s, Actor::System, covering(HEAD, true, vec![], 0, vec![]));

    must(&mut s, node("a"), present_pull_request("result-1", PR, HEAD));

    assert!(is_presented(&s, "result-1"));
}

// spec: delivery-coverage/uncovered-files/ignored-files-pass-and-count [unit]
#[test]
fn files_the_specs_ignore_never_hold_a_delivery() {
    let mut s = with_pr();
    must(&mut s, Actor::System, covering(HEAD, true, vec![], 0, vec![]));

    must(&mut s, node("a"), present_pull_request("result-1", PR, HEAD));

    assert!(is_presented(&s, "result-1"), "a reading counts no ignored file as uncovered");
}

// spec: delivery-coverage/uncovered-files/ignoring-needs-approval [unit]
#[test]
fn adding_an_ignore_pattern_without_the_users_approval_is_refused_as_a_change_of_specs() {
    let mut s = approved();
    must(&mut s, node("a"), Command::RegisterPr {
        task_id: "t".into(), pr_id: PR.into(), host: "github.com".into(), repository: "example/repo".into(), number: 7,
        head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
    });
    must(&mut s, Actor::System, covering(HEAD, true, vec![], 0, vec![alondra_domain_model::SpecFileChange { path: "alondra.toml".into(), approved: false, missing: false }]));

    let refused = exec(&mut s, node("a"), present_pull_request("result-1", PR, HEAD)).unwrap_err();

    assert_eq!(refused.code, "specs_differ");
    assert!(refused.message.contains("alondra.toml"), "{}", refused.message);
}

// spec: delivery-coverage/uncovered-files/ignoring-needs-approval [unit]
#[test]
fn an_ignore_pattern_added_to_the_settings_is_read_as_an_unapproved_change_and_refuses_the_delivery() {
    let base = Mem::project();
    let head = base.clone().with(specs::SETTINGS_PATH, &SETTINGS.replace("enabled = true\n\n[decisions]", "enabled = true\nignore = [\"tools/**\"]\n\n[decisions]"));
    let drift = specs::drift(&head, &base, &BTreeMap::new()).unwrap();
    assert_eq!(drift, [specs::SpecDrift { path: specs::SETTINGS_PATH.into(), approved: false }], "the ignore list is part of the settings the user approves");

    let mut s = approved();
    must(&mut s, node("a"), Command::RegisterPr {
        task_id: "t".into(), pr_id: PR.into(), host: "github.com".into(), repository: "example/repo".into(), number: 7,
        head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
    });
    let changed = drift.into_iter().map(|file| alondra_domain_model::SpecFileChange { path: file.path, approved: file.approved, missing: false }).collect();
    must(&mut s, Actor::System, covering(HEAD, true, vec![], 0, changed));

    let refused = exec(&mut s, node("a"), present_pull_request("result-1", PR, HEAD)).unwrap_err();

    assert_eq!(refused.code, "specs_differ");
    assert!(refused.message.contains("alondra.toml"), "{}", refused.message);
}

// spec: delivery-coverage/uncovered-files/project-without-specs [unit]
#[test]
fn a_project_without_specs_is_not_checked_for_files_without_a_spec() {
    let mut s = with_pr();
    must(&mut s, Actor::System, covering(HEAD, false, vec![], 0, vec![]));

    must(&mut s, node("a"), present_pull_request("result-1", PR, HEAD));

    assert!(is_presented(&s, "result-1"));
}

// spec: delivery-coverage/uncovered-files/many-uncovered [unit]
#[test]
fn a_refusal_names_the_first_twenty_files_and_counts_the_rest() {
    let all: Vec<String> = (0..45).map(|n| format!("tools/file-{n:02}.py")).collect();
    let mut s = with_pr();
    must(&mut s, Actor::System, covering(HEAD, true, all.clone(), 45, vec![]));

    let refused = exec(&mut s, node("a"), present_pull_request("result-1", PR, HEAD)).unwrap_err();

    assert_eq!(refused.code, "files_without_spec");
    assert!(refused.message.contains(&all[..20].join(", ")), "{}", refused.message);
    assert!(refused.message.contains("and 25 more") && !refused.message.contains("tools/file-20.py"), "{}", refused.message);
    assert_eq!(the(&s, "t").validation.reading_of(HEAD, false).map(|reading| reading.uncovered_count), Some(45), "the reading keeps the count");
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

// spec: approved-specs/approved-reference-sections/other-lines-from-main [unit]
#[test]
fn the_base_branch_adding_an_input_does_not_refuse_the_boundary_with_the_approved_owned_file() {
    let before = billing_boundary(&["crates/billing/src/invoices.rs"], &["docs/invoices.md"]);
    let approved = billing_boundary(&["crates/billing/src/invoices.rs", REFUNDS_FILE], &["docs/invoices.md"]);
    let s = file_approved(BILLING_BOUNDARY, Some(&approved), Some(&before));
    let base = billing_boundary(&["crates/billing/src/invoices.rs"], &["docs/invoices.md", "docs/billing.md"]);
    let head = billing_boundary(&["crates/billing/src/invoices.rs", REFUNDS_FILE], &["docs/invoices.md", "docs/billing.md"]);
    assert_eq!(delivered_file(&s, BILLING_BOUNDARY, Some(&head), Some(&base)), None);
    assert!(s.tasks.get(&TaskId::from("t")).unwrap().specs.requested().is_none(), "no change of specs is asked");
}

// spec: approved-specs/approved-reference-sections/bringing-main-in-twice [unit]
#[test]
fn bringing_the_base_branch_in_twice_asks_for_no_new_approval() {
    let before = billing_boundary(&["crates/billing/src/invoices.rs"], &["docs/invoices.md"]);
    let approved = billing_boundary(&["crates/billing/src/invoices.rs", REFUNDS_FILE], &["docs/invoices.md"]);
    let s = file_approved(BILLING_BOUNDARY, Some(&approved), Some(&before));
    let first = billing_boundary(&["crates/billing/src/invoices.rs"], &["docs/invoices.md", "docs/billing.md"]);
    let merged_once = billing_boundary(&["crates/billing/src/invoices.rs", REFUNDS_FILE], &["docs/invoices.md", "docs/billing.md"]);
    assert_eq!(delivered_file(&s, BILLING_BOUNDARY, Some(&merged_once), Some(&first)), None);
    let second = billing_boundary(&["crates/billing/src/invoices.rs"], &["docs/invoices.md", "docs/billing.md", "docs/credits.md"]);
    let merged_twice = billing_boundary(&["crates/billing/src/invoices.rs", REFUNDS_FILE], &["docs/invoices.md", "docs/billing.md", "docs/credits.md"]);
    assert_eq!(delivered_file(&s, BILLING_BOUNDARY, Some(&merged_twice), Some(&second)), None);
    assert!(s.tasks.get(&TaskId::from("t")).unwrap().specs.requested().is_none(), "no change of specs is asked");
}

// spec: approved-specs/approved-reference-sections/approved-change-already-on-main [unit]
#[test]
fn the_base_branch_already_holding_the_approved_boundary_does_not_refuse_the_delivery() {
    let before = billing_boundary(&["crates/billing/src/invoices.rs"], &["docs/invoices.md"]);
    let approved = billing_boundary(&["crates/billing/src/invoices.rs", REFUNDS_FILE], &["docs/invoices.md"]);
    let s = file_approved(BILLING_BOUNDARY, Some(&approved), Some(&before));
    assert_eq!(delivered_file(&s, BILLING_BOUNDARY, Some(&approved), Some(&approved)), None);
}

// spec: approved-specs/approved-reference-sections/same-lines-changed-on-main [unit]
#[test]
fn the_base_branch_changing_the_approved_boundary_line_is_refused_naming_it() {
    let before = billing_boundary(&[REFUNDS_FILE], &["docs/invoices.md"]);
    let approved = billing_boundary(&["crates/billing/src/refunds/mod.rs"], &["docs/invoices.md"]);
    let s = file_approved(BILLING_BOUNDARY, Some(&approved), Some(&before));
    let base = billing_boundary(&["crates/billing/src/refund.rs"], &["docs/invoices.md"]);
    refused_naming(BILLING_BOUNDARY, delivered_file(&s, BILLING_BOUNDARY, Some(&approved), Some(&base)),
        &["crates/billing/src/refund.rs", "crates/billing/src/refunds/mod.rs", BASE_CHANGED, "a change of specs approves them again"]);
}

// spec: approved-specs/approved-reference-sections/unapproved-change-by-the-task [unit]
#[test]
fn a_line_the_task_added_to_an_approved_boundary_without_approval_is_named() {
    let before = billing_boundary(&["crates/billing/src/invoices.rs"], &["docs/invoices.md"]);
    let approved = billing_boundary(&["crates/billing/src/invoices.rs", REFUNDS_FILE], &["docs/invoices.md"]);
    let s = file_approved(BILLING_BOUNDARY, Some(&approved), Some(&before));
    let head = billing_boundary(&["crates/billing/src/invoices.rs", REFUNDS_FILE, "crates/billing/src/credits.rs"], &["docs/invoices.md"]);
    refused_naming(BILLING_BOUNDARY, delivered_file(&s, BILLING_BOUNDARY, Some(&head), Some(&before)), &["crates/billing/src/credits.rs"]);
}

// spec: approved-specs/approved-reference-sections/removed-file-changed-on-main [unit]
#[test]
fn the_base_branch_changing_a_file_the_task_removes_is_refused_naming_it() {
    let credits = feature("billing.credits", "Credits", 1);
    let s = file_approved(CREDITS_FEATURE, None, Some(&credits));
    let changed = feature("billing.credits", "Credits and more", 1);
    refused_naming(CREDITS_FEATURE, delivered_file(&s, CREDITS_FEATURE, None, Some(&changed)), &[BASE_CHANGED]);
    assert_eq!(delivered_file(&s, CREDITS_FEATURE, None, Some(&credits)), None);
}

// spec: approved-specs/approved-reference-sections/removed-file-already-gone-on-main [unit]
#[test]
fn the_base_branch_already_without_the_file_the_task_removes_does_not_refuse_the_delivery() {
    let s = file_approved(CREDITS_FEATURE, None, Some(&feature("billing.credits", "Credits", 1)));
    assert_eq!(delivered_file(&s, CREDITS_FEATURE, None, None), None);
}

// spec: approved-specs/approved-reference-sections/other-section-from-main [unit]
#[test]
fn the_base_branch_changing_another_section_and_the_title_does_not_refuse_the_approved_page() {
    let s = page_approved(&page("Billing", NEW_OVERVIEW), &page("Billing", BEFORE));
    let base = page("Billing page", &[("billing.refunds-overview", "Old."), ("billing.invoices", "Invoices changed on main."), ("billing.credits", "Credits.")]);
    let head = page("Billing page", &[("billing.refunds-overview", "New."), ("billing.invoices", "Invoices changed on main."), ("billing.credits", "Credits.")]);
    assert_eq!(delivered_tree(&s, repository(&head), repository(&base)), None);
}

// spec: approved-specs/approved-reference-sections/other-section-from-main [unit]
#[test]
fn a_task_stacked_on_the_one_that_approved_a_section_is_compared_by_its_lines_too() {
    let mut s = page_approved(&page("Billing", NEW_OVERVIEW), &page("Billing", BEFORE));
    task(&mut s, "upper", None);
    s.tasks.get_mut(&TaskId::from("upper")).unwrap().stack = Some(StackDependency { upstream_task: "t".into(), presentation_id: "result-t".into(), pr_id: PR.into(), head: HEAD.into() });
    let base = page("Billing page", BEFORE);
    let head = page("Billing page", NEW_OVERVIEW);
    let tree = alondra_domain_model::DeliveredTree { head: Box::new(repository(&head)), base: Box::new(repository(&base)), pull_request: None };
    assert_eq!(s.specs_delivery_refusal(&the(&s, "upper"), [Ok(tree)], &|_, _| true), None);
}

// spec: approved-specs/approved-reference-sections/approved-section-not-as-approved [unit]
#[test]
fn a_section_the_task_changed_that_is_not_as_approved_is_named_with_its_page_and_line() {
    let before = page("Billing", BEFORE);
    let s = page_approved(&page("Billing", NEW_OVERVIEW), &before);
    let head = page("Billing", &[("billing.refunds-overview", "New.\nOne more line."), ("billing.invoices", "Invoices."), ("billing.credits", "Credits.")]);
    refused_naming(PAGE, delivered_tree(&s, repository(&head), repository(&before)), &["One more line."]);
}

// spec: approved-specs/approved-reference-sections/unapproved-change-elsewhere-on-the-page [unit]
#[test]
fn a_section_the_task_changed_without_proposing_it_is_named_with_its_page_and_line() {
    let before = page("Billing", BEFORE);
    let s = page_approved(&page("Billing", NEW_OVERVIEW), &before);
    let head = page("Billing", &[("billing.refunds-overview", "New."), ("billing.invoices", "Sneaked in."), ("billing.credits", "Credits.")]);
    refused_naming(PAGE, delivered_tree(&s, repository(&head), repository(&before)), &["Sneaked in."]);
}

// spec: approved-specs/approved-reference-sections/removed-and-added-sections [unit]
#[test]
fn sections_the_task_removed_or_added_are_held_as_approved_whatever_the_base_branch_changed_elsewhere() {
    let approved = page("Billing", &[("billing.refunds-overview", "Old."), ("billing.invoices", "Invoices."), ("billing.disputes", "Disputes.")]);
    let s = page_approved(&approved, &page("Billing", BEFORE));
    let base = page("Billing", &[("billing.refunds-overview", "Old."), ("billing.invoices", "Invoices changed on main."), ("billing.credits", "Credits.")]);
    let delivery = |sections: &[(&str, &str)]| delivered_tree(&s, repository(&page("Billing", sections)), repository(&base));
    let (overview, invoices) = (("billing.refunds-overview", "Old."), ("billing.invoices", "Invoices changed on main."));
    let (credits, disputes) = (("billing.credits", "Credits."), ("billing.disputes", "Disputes."));
    assert_eq!(delivery(&[overview, invoices, disputes]), None);
    refused_naming(PAGE, delivery(&[overview, invoices, credits, disputes]), &["Credits."]);
    refused_naming(PAGE, delivery(&[overview, invoices, credits]), &["Disputes."]);
}

// spec: approved-specs/approved-reference-sections/same-section-already-as-approved-on-main [unit]
#[test]
fn the_base_branch_already_holding_the_approved_section_does_not_refuse_the_delivery() {
    let approved = page("Billing", NEW_OVERVIEW);
    let s = page_approved(&approved, &page("Billing", BEFORE));
    assert_eq!(delivered_tree(&s, repository(&approved), repository(&approved)), None);
    refused_naming(PAGE, delivered_tree(&s, repository(&page("Billing", BEFORE)), repository(&approved)), &["Old."]);
}

// spec: approved-specs/approved-reference-sections/removed-section-already-gone-on-main [unit]
#[test]
fn the_base_branch_no_longer_holding_a_section_the_task_removed_does_not_refuse_the_delivery() {
    let without_credits = page("Billing", &BEFORE[..2]);
    let s = page_approved(&without_credits, &page("Billing", BEFORE));
    assert_eq!(delivered_tree(&s, repository(&without_credits), repository(&without_credits)), None);
    refused_naming(PAGE, delivered_tree(&s, repository(&page("Billing", BEFORE)), repository(&without_credits)), &["Credits."]);
}

// spec: approved-specs/approved-reference-sections/same-section-changed-on-main [unit]
#[test]
fn the_base_branch_changing_the_approved_section_is_refused_asking_for_an_amendment() {
    let approved = page("Billing", NEW_OVERVIEW);
    let s = page_approved(&approved, &page("Billing", BEFORE));
    let base = page("Billing", &[("billing.refunds-overview", "Changed on main."), ("billing.invoices", "Invoices."), ("billing.credits", "Credits.")]);
    refused_naming(PAGE, delivered_tree(&s, repository(&approved), repository(&base)),
        &["New.", "Changed on main.", BASE_CHANGED, "a change of specs approves them again"]);
}

/// The user approves `text` for the page as a change of specs, drafted while the base branch held `base`.
fn page_approved_again(s: &mut DomainState, id: &str, text: &str, base: &str) {
    write_due(s);
    must(s, node("a"), Command::RequestSpecChange { task_id: "t".into(), reason: "The base branch changed the page".into() });
    let entries = [(PAGE, Some(text))];
    let check = specs::check(&repository(base), &changes(&entries), &specs::NoImages);
    must(s, node("a"), Command::ProposeAmendment { task_id: "t".into(), amendment_id: id.into(), files: vec![SpecFile::of(PAGE.into(), Some(text.into()))], check, summary: crate::specs_tests::plain_summary() });
    answer(s, InteractionId(format!("{AMENDMENT_PREFIX}t-{id}")), Hold::APPROVE, None).unwrap();
}

// spec: approved-specs/approved-reference-sections/same-lines-changed-on-main [unit]
#[test]
fn a_change_of_specs_approves_again_the_lines_the_base_branch_changed() {
    let mut s = page_approved(&page("Billing", NEW_OVERVIEW), &page("Billing", BEFORE));
    let base = page("Billing", &[("billing.refunds-overview", "Changed on main."), ("billing.invoices", "Invoices changed on main."), ("billing.credits", "Credits.")]);
    let merged = page("Billing", &[("billing.refunds-overview", "Both."), ("billing.invoices", "Invoices changed on main."), ("billing.credits", "Credits.")]);
    page_approved_again(&mut s, "a1", &merged, &base);
    assert_eq!(delivered_tree(&s, repository(&merged), repository(&base)), None);
    let later = page("Billing", &[("billing.refunds-overview", "Changed on main."), ("billing.invoices", "Invoices changed again."), ("billing.credits", "Credits.")]);
    let head = page("Billing", &[("billing.refunds-overview", "Both."), ("billing.invoices", "Invoices changed again."), ("billing.credits", "Credits.")]);
    assert_eq!(delivered_tree(&s, repository(&head), repository(&later)), None, "what the base branch holds now is not the task's");
}

// spec: approved-specs/approved-reference-sections/unapproved-change-elsewhere-on-the-page [unit]
#[test]
fn a_change_of_specs_keeps_what_earlier_approvals_changed() {
    let first = page("Billing", &[("billing.refunds-overview", "New."), ("billing.invoices", "Invoices."), ("billing.disputes", "Disputes.")]);
    let mut s = page_approved(&first, &page("Billing", BEFORE));
    let second = page("Billing", &[("billing.refunds-overview", "New."), ("billing.invoices", "Invoices, reworded."), ("billing.disputes", "Disputes.")]);
    let base = page("Billing", BEFORE);
    page_approved_again(&mut s, "a1", &second, &base);
    assert_eq!(delivered_tree(&s, repository(&second), repository(&base)), None);
    refused_naming(PAGE, delivered_tree(&s, repository(&base), repository(&base)), &["Old.", "New."]);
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

// spec: kept-components/kept-components/kept-when-proposed [unit]
#[test]
fn proposing_specs_keeps_each_component_they_touch() {
    let mut s = unstaged();
    let partial = feature("billing.partial", "Partial refunds", 3);
    let proposed = changes(&[(PARTIAL_PATH, Some(&partial)), (REFUNDS_PATH, Some(&refunds()))]);
    let files = proposed.iter().map(|(path, content)| SpecFile::of(path.clone(), content.clone())).collect();
    let check = specs::check(&billing_project(), &proposed, &specs::NoImages);
    must(&mut s, node("a"), Command::ProposeSpecs { task_id: "t".into(), level: SpecLevel::Light, files, check, summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) });
    let kept = the(&s, "t").specs.draft.expect("the task holds the proposal").check.kept;
    let billing = &kept["billing"];
    assert!(billing.boundary.contains("src/billing/**") && billing.boundary.contains("depends_on = [\"payments\"]"), "{}", billing.boundary);
    let others: Vec<(&str, &str, usize)> = billing.specs.iter().map(|spec| (spec.id.as_str(), spec.title.as_str(), spec.scenarios)).collect();
    assert_eq!(others, [("billing.receipts", "Refund receipts", 4), ("billing.reports", "Refund reports", 2)]);
    assert!(!kept.contains_key("payments"));
}

// spec: kept-components/kept-components/kept-boundary-is-the-proposed-one [unit]
#[test]
fn a_proposal_that_changes_a_boundary_keeps_the_boundary_it_proposes() {
    let boundary = "id = \"billing\"\nowns = [\"src/billing/**\"]\nregenerates = [\"src/billing/gen/**\"]\ndepends_on = [\"payments\"]\n";
    let check = specs::check(&billing_project(), &changes(&[("specs/billing/boundary.toml", Some(boundary))]), &specs::NoImages);
    assert!(check.clean(), "{}", check.summary());
    assert!(check.kept["billing"].boundary.contains("src/billing/gen/**"));
}

// spec: kept-components/kept-components/edit-keeps-the-new-component [unit]
#[test]
fn an_edit_that_touches_another_component_keeps_it_too() {
    let mut s = unstaged();
    let partial = feature("billing.partial", "Partial refunds", 3);
    let proposed = changes(&[(PARTIAL_PATH, Some(&partial))]);
    let check = specs::check(&billing_project(), &proposed, &specs::NoImages);
    must(&mut s, node("a"), Command::ProposeSpecs { task_id: "t".into(), level: SpecLevel::Light, files: vec![SpecFile::of(PARTIAL_PATH.into(), Some(partial.clone().into()))], check, summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) });
    must(&mut s, Actor::System, plan_card());
    let draft = the(&s, "t").specs.draft.clone().expect("a draft waits for approval");
    assert!(draft.check.kept.contains_key("billing") && !draft.check.kept.contains_key("payments"));
    let holds = feature("payments.holds", "Holds", 1);
    let mut edited = proposed;
    edited.insert("specs/payments/holds.feature".into(), Some(specs::SpecContent::Text(holds.clone())));
    let files = vec![SpecFile::of(PARTIAL_PATH.into(), Some(partial.into())), SpecFile::of("specs/payments/holds.feature".into(), Some(holds.into()))];
    let check = specs::check(&billing_project(), &edited, &specs::NoImages);
    must(&mut s, user(), Command::ReviseSpecs { task_id: "t".into(), expected: draft.revision, level: SpecLevel::Light, files, check });
    let draft = the(&s, "t").specs.draft.clone().expect("the edited draft");
    assert!(draft.edited);
    assert!(draft.check.kept.contains_key("billing"), "the component the proposal touched stays kept");
    assert!(draft.check.kept["payments"].specs.iter().any(|spec| spec.id == "payments.balances"), "the edit keeps the component it touches, read from the worktree");
}

// spec: kept-components/kept-components/edit-keeps-the-new-component [unit]
#[test]
fn what_the_user_edits_on_the_card_is_the_check_the_approval_keeps() {
    let mut s = unstaged();
    let partial = feature("billing.partial", "Partial refunds", 3);
    let proposed = changes(&[(PARTIAL_PATH, Some(&partial))]);
    let files = proposed.iter().map(|(path, content)| SpecFile::of(path.clone(), content.clone())).collect();
    must(&mut s, node("a"), Command::ProposeSpecs { task_id: "t".into(), level: SpecLevel::Light, files, check: specs::check(&billing_project(), &proposed, &specs::NoImages), summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) });
    must(&mut s, Actor::System, plan_card());
    let draft = the(&s, "t").specs.draft.expect("proposed");
    assert!(!draft.check.kept.contains_key("payments"));
    let mut edited = proposed;
    edited.insert("specs/payments/holds.feature".into(), Some(specs::SpecContent::Text(feature("payments.holds", "Holds", 1))));
    let files = edited.iter().map(|(path, content)| SpecFile::of(path.clone(), content.clone())).collect();
    let check = specs::check(&billing_project(), &edited, &specs::NoImages);
    must(&mut s, Actor::User { user_id: "u".into() }, Command::ReviseSpecs { task_id: "t".into(), expected: draft.revision, level: SpecLevel::Light, files, check });
    answer(&mut s, plan_id(), Hold::APPROVE, None).unwrap();
    let approved = the(&s, "t").specs.approved.expect("approved");
    assert!(approved.kept.contains_key("billing") && approved.kept["payments"].specs.iter().any(|spec| spec.id == "payments.balances"));
}

// spec: kept-components/kept-components/approval-keeps-them [unit]
#[test]
fn approving_keeps_the_components_with_the_approved_specs() {
    let mut s = unstaged();
    let entries = [(REFUNDS_PATH, Some(refunds()))];
    let files = entries.iter().map(|(path, text)| SpecFile::of((*path).into(), text.clone().map(specs::SpecContent::Text))).collect();
    let check = specs::check(&billing_project(), &changes(&[(REFUNDS_PATH, Some(&refunds()))]), &specs::NoImages);
    must(&mut s, node("a"), Command::ProposeSpecs { task_id: "t".into(), level: SpecLevel::Light, files, check, summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) });
    must(&mut s, Actor::System, plan_card());
    answer(&mut s, plan_id(), Hold::APPROVE, None).unwrap();
    let approved = the(&s, "t").specs.approved.expect("approved");
    assert!(approved.kept["billing"].boundary.contains("src/billing/**"));
    assert_eq!(approved.kept["billing"].specs.len(), 2);
}

// spec: kept-components/kept-components/older-task-reads [unit]
#[test]
fn a_task_stored_before_components_were_kept_reads_as_it_was() {
    let mut approved = approved().tasks[&TaskId::from("t")].specs.approved.clone().expect("approved");
    approved.kept.clear();
    let stored = serde_json::to_value(&approved).unwrap();
    assert!(stored.get("kept").is_none(), "an approved task without kept components stores no field");
    let read: specs::ApprovedSpecs = serde_json::from_value(stored).unwrap();
    assert_eq!(read, approved);
    assert!(read.kept.is_empty());
}

// spec: kept-components/kept-components/at-most-fifty [unit]
#[test]
fn a_component_keeps_at_most_fifty_of_its_other_specs() {
    let mut project = billing_project();
    for n in 0..67 {
        let file = format!("specs/billing/file{:02}.feature", 66 - n);
        project = project.with(&file, &feature(&format!("billing.more{n:02}"), &format!("More {n}"), 1));
    }
    let partial = feature("billing.partial", "Partial refunds", 1);
    let check = specs::check(&project, &changes(&[(PARTIAL_PATH, Some(&partial))]), &specs::NoImages);
    let billing = &check.kept["billing"];
    assert_eq!(billing.specs.len(), 50);
    assert_eq!(billing.more, 20, "70 other specs: 67 added here and the 3 the project already had, 50 kept");
    let ids: Vec<String> = billing.specs.iter().map(|spec| spec.id.clone()).collect();
    let first: Vec<String> = (0..50).map(|n| format!("billing.more{n:02}")).collect();
    assert_eq!(ids, first, "the first 50 in the order of their identifiers");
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
fn register_pr(s: &mut DomainState, agent: &str) {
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

// spec: spec-decisions/spec-decision-wait/waits-for-the-user [unit]
#[test]
fn the_agent_of_a_task_without_stages_that_ends_its_turn_after_drafting_a_change_of_its_specs_waits_for_the_user() {
    let mut s = amending();
    let ended = turn(&mut s, 1, "turn-1");
    waits_for(&s, &ended, &amendment_card());
}

// spec: spec-decisions/spec-decision-wait/waits-for-the-user [unit]
#[test]
fn an_implementer_that_ends_its_turn_while_the_change_its_author_drafted_waits_for_the_user_waits_for_it() {
    let mut s = asked_for_a_change();
    draft(&mut s);
    begin(&mut s, "stage-3").unwrap();
    must(&mut s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 3, resumes: false, ended_work: vec![], by_alondra: true, end: None });
    admit(&mut s, "d", 4);
    let ended = turn(&mut s, 4, "turn-1");
    waits_for(&s, &ended, &amendment_card());
}

// spec: spec-decisions/spec-decision-wait/author-hands-over [unit]
#[test]
fn the_author_that_ends_its_turn_after_drafting_the_change_hands_the_task_over_without_being_woken() {
    let mut s = asked_for_a_change();
    start_turn_with_every_input(&mut s, 3, "turn-1");
    draft(&mut s);
    let ended = end_turn(&mut s, 3, "turn-1");
    assert!(matches!(last(&s, "t"), LifecycleRecord::TurnEnded { wake: None, .. }), "{:?}", last(&s, "t"));
    assert!(stall_cases(&s).is_empty() && !ended.effects.iter().any(|e| matches!(e, DomainEffect::NotifyOrchestrator { .. })), "no case for the orchestrator");
    assert!(told(&s).last().is_some_and(|text| *text == stage_input(ExecutionRole::Implementer)), "only the implementer's input waits, never a reminder: {:?}", told(&s));
    assert_eq!(lifecycle(&s).pending_inputs().len(), 1, "nothing else waits for the author");
    assert_eq!(lifecycle(&s).awaits(), None, "the implementer's input waits for the next stage, so the author's turn records no wait of its own");
    assert_eq!(s.open_spec_decision(&"t".into()), Some(&amendment_card()), "the change's card is what the task waits for");
    assert_eq!(the(&s, "t").state, TaskState::NeedsYou, "the task reads as waiting for the user");
    begin(&mut s, "stage-3").unwrap();
    must(&mut s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 3, resumes: false, ended_work: vec![], by_alondra: true, end: None });
    assert_eq!(the(&s, "t").state, TaskState::NeedsYou, "the handover closes the author's host and the task still waits for the user");
    assert_aggregate_rules(&s);
}

// spec: spec-decisions/spec-decision-wait/waits-for-the-user [unit]
#[test]
fn the_agent_that_ends_its_turn_after_proposing_a_decision_waits_for_the_user() {
    let mut s = approved();
    register_pr(&mut s, "a");
    let base = Mem::project();
    let fields = DecisionFields { id: "refunds-in-euros".into(), title: "Refunds are paid in euros".into(), context: "c".into(), decision: "d".into(), consequences: "e".into(), confirmation: "f".into(), supersedes: vec![] };
    let dirs = specs::check(&base, &SpecFiles::new(), &specs::NoImages).dirs;
    let files = specs::decision_files(&fields, "2026-12-01", &dirs, &base).unwrap();
    let check = specs::check(&base, &files, &specs::NoImages);
    must(&mut s, node("a"), Command::ProposeDecision { task_id: "t".into(), decision: fields, files, check, summary: crate::specs_tests::plain_summary() });
    let card = the(&s, "t").specs.proposed_decisions[0].card.clone();
    let ended = turn(&mut s, 1, "turn-1");
    waits_for(&s, &ended, &card);
}

// spec: spec-decisions/spec-decision-wait/waits-for-the-user [unit]
#[test]
fn the_agent_that_ends_its_turn_after_its_validation_ran_out_waits_for_the_user() {
    let mut s = approved();
    register_pr(&mut s, "a");
    for round in 0..crate::validation::MAX_VALIDATION_ROUNDS {
        if round == 2 {
            must(&mut s, node("a"), blocking_question("q-refund", false));
            answer(&mut s, "q-refund".into(), "ok", Some("Keep the full refund")).unwrap();
        }
        must(&mut s, node("a"), ready());
        must(&mut s, node("a"), record(ValidationVerdict::Unmet));
        must(&mut s, node("a"), Command::EndValidation { task_id: "t".into(), findings: "A full refund still pays 30 EUR".into() });
    }
    let card = the(&s, "t").validation.exhausted.clone().expect("the user decides how the task goes on");
    let ended = turn(&mut s, 1, "turn-1");
    waits_for(&s, &ended, &card);
}

// spec: spec-decisions/spec-decision-wait/decided-goes-on [unit]
#[test]
fn the_rejection_reaches_the_agent_and_it_goes_on_with_its_margin_back() {
    let mut s = waiting();
    s.tasks.get_mut(&TaskId::from("t")).unwrap().stalls = 2;
    answer(&mut s, amendment_card(), crate::spec_card::REJECT, Some("Shipping is never refunded")).unwrap();
    goes_on(&s, "Shipping is never refunded");
    assert!(told(&s).last().unwrap().contains("not made"), "{:?}", told(&s));
    assert_eq!(the(&s, "t").stalls, 0);
}

// spec: spec-decisions/spec-decision-wait/decided-goes-on [unit]
#[test]
fn the_approval_reaches_the_agent_once_its_files_are_written_and_it_goes_on_with_its_margin_back() {
    let mut s = waiting();
    s.tasks.get_mut(&TaskId::from("t")).unwrap().stalls = 2;
    let before = told(&s).len();
    answer(&mut s, amendment_card(), crate::spec_card::APPROVE, None).unwrap();
    assert_eq!(the(&s, "t").stalls, 0);
    assert!(!told(&s)[before..].iter().any(|text| text.contains("Commit them")), "nothing to commit before Alondra writes the files: {:?}", told(&s));
    let due = the(&s, "t").specs.due();
    must(&mut s, Actor::System, Command::RecordSpecsWritten { task_id: "t".into(), written: due.iter().map(|(path, text)| (path.clone(), specs::fingerprint(text.as_ref()))).collect() });
    goes_on(&s, "Commit them");
}

fn blocking_question(id: &str, blocking: bool) -> Command {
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

// spec: spec-decisions/spec-decision-wait/refused-at-origin [unit]
// spec: spec-decisions/spec-decision-wait/refused-at-origin-2 [unit]
// spec: spec-decisions/spec-decision-wait/refused-at-origin-3 [unit]
#[test]
fn while_a_change_of_the_specs_waits_no_second_card_is_sent_for_that_wait() {
    let mut s = amending();
    let cards = s.interactions.len();
    let refused = exec(&mut s, node("a"), blocking_question("again", true)).unwrap_err();
    assert_eq!(refused.code, "spec_decision_open");
    assert!(refused.message.contains("already waits for the user's decision on its specs") && refused.message.contains("blocking false"), "{}", refused.message);
    let action = Command::RequestAction {
        attachments: vec![], interaction_id: "do".into(), scope: Scope::Task { task_id: "t".into() }, recipient: Recipient::User,
        body: "Approve the change".into(), blocking: true, options: vec![QuestionOption { id: "done".into(), label: "Done".into(), description: None }],
        card: CardSpec { verify: Some("The card is answered".into()), ..CardSpec::new(CardKind::Do, "Approve the change of the specs").why("The task waits for it") },
    };
    assert_eq!(exec(&mut s, node("a"), action).unwrap_err().code, "spec_decision_open");
    let refused = exec(&mut s, orchestrator(), problem("closing")).unwrap_err();
    assert_eq!(refused.code, "spec_decision_open");
    assert!(refused.message.contains("not stopped"), "{}", refused.message);
    assert_eq!(s.interactions.len(), cards, "nothing reaches the user");
    must(&mut s, node("a"), blocking_question("other", false));
    assert!(s.open(&s.interactions[&InteractionId::from("other")]), "a question that does not block reaches the user as usual");
    assert!(s.interactions.values().all(|i| !i.withdrawn), "no card about the task is withdrawn");
    answer(&mut s, amendment_card(), crate::spec_card::REJECT, None).unwrap();
    must(&mut s, node("a"), blocking_question("after", true));
    must(&mut s, orchestrator(), problem("later"));
}

// spec: spec-decisions/spec-decision-wait/withdrawn-lapses [unit]
#[test]
fn a_card_on_the_specs_withdrawn_unanswered_wakes_the_agent_as_an_empty_turn() {
    let mut s = waiting();
    s.retire(&amendment_card());
    must(&mut s, Actor::System, Command::RecordSpecSettings { task_id: "t".into(), problem: None });
    let LifecycleRecord::AwaitEnded { wake: Some(_), text: Some(text), stalled: true, .. } = last(&s, "t") else { panic!("the agent is woken: {:?}", last(&s, "t")) };
    assert_eq!(text, EmptyTurn::UnpresentedPr { pr: "example/repo#7".into() }.wake_text());
    assert_eq!(lifecycle(&s).awaits(), None);
}

// spec: spec-decisions/spec-decision-wait/stored-duplicate [unit]
// spec: spec-decisions/spec-decision-wait/stored-duplicate-2 [unit]
#[test]
fn a_task_that_already_holds_a_question_repeating_the_wait_waits_and_goes_on_once_the_user_decides() {
    let mut s = approved();
    register_pr(&mut s, "a");
    must(&mut s, node("a"), blocking_question("again", true));
    amend(&mut s);
    let card = amendment_card();
    let ended = turn(&mut s, 1, "turn-1");
    assert!(matches!(last(&s, "t"), LifecycleRecord::TurnEnded { wake: None, awaits: Some(_), .. }), "{:?}", last(&s, "t"));
    assert!(stall_cases(&s).is_empty() && !ended.effects.iter().any(|e| matches!(e, DomainEffect::NotifyOrchestrator { .. })));
    assert_eq!(the(&s, "t").state, TaskState::NeedsYou);
    assert!(s.open(&s.interactions[&card]) && s.open(&s.interactions[&InteractionId::from("again")]), "both stay open");
    answer(&mut s, card, crate::spec_card::REJECT, Some("Shipping is never refunded")).unwrap();
    goes_on(&s, "Shipping is never refunded");
    assert!(s.open(&s.interactions[&InteractionId::from("again")]), "nothing is withdrawn");
}

// spec: spec-decisions/spec-decision-wait/no-delivery-while-waiting [unit]
// spec: spec-decisions/spec-decision-wait/no-delivery-while-waiting-2 [unit]
#[test]
fn while_a_change_of_the_specs_waits_its_open_pull_request_is_neither_delivered_nor_sent_back() {
    let mut s = waiting();
    must(&mut s, Actor::System, covering(HEAD, true, vec![], 0, vec![alondra_domain_model::SpecFileChange { path: REFUNDS_PATH.into(), approved: false, missing: false }]));
    let cards = s.interactions.len();

    let refused = exec(&mut s, node("a"), present_pull_request("result-1", PR, HEAD)).unwrap_err();
    assert_eq!(refused.code, "spec_change_open", "{}", refused.message);

    s.tasks.get_mut(&TaskId::from("t")).unwrap().open_pr = Some(OpenPrPending::Deliver { result: None, unvalidated: false });
    let status = OpenPrStatus { state: PrState::Open, head: HEAD.into(), base: "main".into(), mergeable: PrMergeable::Clean, checks: PrChecks::Passed };
    must(&mut s, Actor::System, Command::SettleOpenPr { task_id: "t".into(), status });
    assert!(the(&s, "t").final_presentation.is_none(), "Alondra delivers nothing for the agent while the change waits");
    assert_eq!(s.interactions.len(), cards, "nothing reaches the user");
    assert!(lifecycle(&s).pending_inputs().is_empty(), "the agent is told nothing: {:?}", told(&s));
    assert!(stall_cases(&s).is_empty(), "no case for the orchestrator");
    assert_eq!(lifecycle(&s).awaits(), Some(&alondra_domain::Await::User(amendment_card())), "the task still waits for the user on the change's card");
    assert_eq!(the(&s, "t").state, TaskState::NeedsYou);
    assert_aggregate_rules(&s);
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

// spec: requested-changes/changes-requested/leaves-review [unit]
#[test]
fn requesting_changes_takes_the_task_out_of_review() {
    let mut s = delivered_for_review();
    assert_eq!(overview(&s), (TaskState::ForYourReview, Some("waiting_user".into())));
    let input = changes_requested(&mut s);
    runtime(&mut s, vec![RuntimeObservation::TurnStarted { turn: "turn-2".into(), input }]);
    assert_eq!(overview(&s), (TaskState::Running, Some("working".into())));
    assert_eq!(s.live_state(&"t".into()), Some(alondra_domain::LiveState::Working(alondra_domain::Worker::Turn)));
    assert_ne!(s.obligation_of(&"t".into()).map(|obligation| obligation.owed), Some(alondra_domain::Owed::User), "the review waits for nobody");
    assert_aggregate_rules(&s);
}

// spec: requested-changes/changes-requested/works-behind-its-own-command [unit]
#[test]
fn a_command_the_node_left_running_for_the_changes_keeps_the_task_working() {
    let mut s = delivered_for_review();
    let input = changes_requested(&mut s);
    runtime(&mut s, vec![
        RuntimeObservation::TurnStarted { turn: "turn-2".into(), input },
        RuntimeObservation::WorkStarted { turn: "turn-2".into(), work: "claude-task:bazel-test".into() },
    ]);
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-2".into(), failure: None, failed: None });
    assert_eq!(overview(&s), (TaskState::Running, Some("own_work".into())), "its turn ended and its command goes on");
    assert_eq!(s.live_state(&"t".into()), Some(alondra_domain::LiveState::Working(alondra_domain::Worker::OwnWork)));
    let obligation = s.obligation_of(&"t".into()).expect("a live task owes its next step");
    assert_eq!((obligation.party, obligation.owed), (alondra_domain::Party::Provider, alondra_domain::Owed::OwnWork));
    let read = alondra_domain_model::ReadIndex::build(&s);
    assert_eq!(read.task(&"t".into()).expect("a reading").situation, alondra_domain_model::Situation::Working(alondra_domain_model::Doing::OwnWork));
    assert_aggregate_rules(&s);
}

// spec: requested-changes/changes-requested/presents-again-returns-to-review [unit]
#[test]
fn presenting_again_puts_the_task_back_in_review_with_the_new_delivery() {
    let mut s = delivered_for_review();
    let input = changes_requested(&mut s);
    runtime(&mut s, vec![RuntimeObservation::TurnStarted { turn: "turn-2".into(), input }]);
    deliver(&mut s, "t", "a", "d2");
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-2".into(), failure: None, failed: None });
    assert_eq!(overview(&s).0, TaskState::ForYourReview);
    assert_eq!(s.tasks[&TaskId::from("t")].final_presentation, Some("d2".into()));
    assert_eq!(overview(&s).1, Some("waiting_user".into()));
    assert_aggregate_rules(&s);
}

// ---- Work reaches a validator only with its suites passed ----

fn ready_with(head: &str, items: Vec<ValidationItem>, unpassed: &[&str]) -> Command {
    Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: head.into(), items, scope: vec![], unpassed: unpassed.iter().map(|suite| (*suite).to_owned()).collect() }
}

// spec: specs-without-stages/suites-before-validation/refused-while-a-suite-has-no-pass [unit]
// spec: specs-without-stages/suites-before-validation/stale-run-is-refused [unit]
#[test]
fn a_suite_without_a_pass_on_the_commit_holds_the_round_back() {
    let mut s = implementing();

    let refused = exec(&mut s, node("b"), ready_with(C1, round_items(), &[UNIT])).unwrap_err();

    assert_eq!(refused.code, "suites_not_passed");
    assert!(refused.message.contains("\n- billing/unit"), "{}", refused.message);
    assert!(refused.message.contains("Call spec_run without a component on this commit"), "{}", refused.message);
    let task = the(&s, "t");
    assert_eq!((task.validation.rounds.len(), task.validation.failed), (0, 0));
    assert_eq!(task.stages.handover, None, "no validator takes it");
}

// spec: specs-without-stages/suites-before-validation/every-suite-named-at-once [unit]
#[test]
fn every_suite_without_a_pass_is_named_in_one_refusal() {
    let mut s = implementing();

    let refused = exec(&mut s, node("b"), ready_with(C1, round_items(), &[UNIT, "legacy/all-tests"])).unwrap_err();

    assert_eq!(refused.code, "suites_not_passed");
    for wanted in ["\n- billing/unit", "\n- legacy/all-tests", &format!("on {C1}"), "Call spec_run without a component on this commit", "it runs every suite not validated",
        "a command several suites share only once", "Commit the ledger entries it writes", "A suite that fails writes no entry"] {
        assert!(refused.message.contains(wanted), "the refusal says «{wanted}»: {}", refused.message);
    }
    assert!(!refused.message.contains("--suite"), "no command per suite: {}", refused.message);
}

// spec: specs-without-stages/suites-before-validation/accepted-with-every-suite-passed [unit]
#[test]
fn with_every_suite_passed_the_round_opens_and_still_lists_the_suite() {
    let mut s = implementing();

    must(&mut s, node("b"), ready_with(C1, round_items(), &[]));

    let round = the(&s, "t").validation.current().cloned().expect("round 1 opens");
    assert_eq!((round.number, round.head.as_str()), (1, C1));
    let listed: Vec<(&str, ValidationKind)> = round.items.iter().map(|item| (item.subject.as_str(), item.kind)).collect();
    assert_eq!(listed, [(PART, ValidationKind::Adequate), (UNIT, ValidationKind::Suite)], "the validator runs the suite again");
}

// spec: specs-without-stages/suites-before-validation/task-without-stages-too [unit]
#[test]
fn an_agent_that_validates_its_own_work_is_held_back_the_same_way() {
    let mut s = approved();

    let refused = exec(&mut s, node("a"), ready_with(HEAD, vec![item(FULL, ValidationKind::Adequate)], &[UNIT])).unwrap_err();

    assert_eq!(refused.code, "suites_not_passed");
    assert!(refused.message.contains("billing/unit"), "{}", refused.message);
    assert!(the(&s, "t").validation.rounds.is_empty());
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

// spec: validation-verdicts/repeated-failure/refused-after-two-failed-rounds [unit]
#[test]
fn the_same_scenario_unmet_in_two_rounds_holds_the_next_round_back() {
    let mut s = failed_twice(PART, PART, |_| {});

    let refused = ready_again(&mut s, "i3").unwrap_err();

    assert_eq!(refused.code, "repeated_failure");
    for wanted in [PART, "rounds 1 and 2", "request_spec_change", "ask"] {
        assert!(refused.message.contains(wanted), "the refusal names «{wanted}»: {}", refused.message);
    }
    assert_eq!(the(&s, "t").validation.rounds.len(), 2);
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

// spec: validation-verdicts/repeated-failure/decided-spec-change-lets-it-through [unit]
#[test]
fn a_change_of_specs_the_user_decided_lets_the_work_go_back() {
    for option in [APPROVE, REJECT] {
        let mut s = decided_change(option);

        ready_again(&mut s, "i4").unwrap_or_else(|refused| panic!("{option}: {refused:?}"));

        let round = the(&s, "t").validation.current().cloned().unwrap();
        assert_eq!((round.number, round.state), (3, RoundState::Requested), "{option}");
    }
}

// spec: validation-verdicts/repeated-failure/answered-question-lets-it-through [unit]
#[test]
fn an_answer_of_the_user_lets_the_work_go_back() {
    let mut s = failed_twice(PART, PART, |_| {});
    ask_user(&mut s, "i3", "q-after");
    answer(&mut s, "q-after".into(), "ok", Some("Test it through the domain")).unwrap();

    ready_again(&mut s, "i3").unwrap();

    assert_eq!(the(&s, "t").validation.current().unwrap().number, 3);
}

// spec: validation-verdicts/repeated-failure/unanswered-question-holds [unit]
#[test]
fn a_question_the_user_has_not_answered_yet_does_not() {
    let mut s = failed_twice(PART, PART, |_| {});
    ask_user(&mut s, "i3", "q-open");

    let refused = ready_again(&mut s, "i3").unwrap_err();

    assert_eq!(refused.code, "repeated_failure");
    assert!(refused.message.contains(PART), "{}", refused.message);
}

// spec: validation-verdicts/repeated-failure/answer-before-the-second-failure-does-not-count [unit]
#[test]
fn an_answer_given_before_the_second_failure_does_not_count() {
    let mut s = failed_twice(PART, PART, |s| {
        ask_user(s, "i2", "q-before");
        answer(s, "q-before".into(), "ok", None).unwrap();
    });

    let refused = ready_again(&mut s, "i3").unwrap_err();

    assert_eq!(refused.code, "repeated_failure");
    assert!(refused.message.contains(PART), "{}", refused.message);
}

// spec: validation-verdicts/repeated-failure/different-scenarios-do-not-add-up [unit]
#[test]
fn two_different_scenarios_that_each_failed_once_do_not_hold_the_round() {
    let mut s = failed_twice(PART, FULL, |_| {});

    ready_again(&mut s, "i3").unwrap();

    assert_eq!(the(&s, "t").validation.current().unwrap().number, 3);
}

// spec: validation-verdicts/repeated-failure/rounds-saved-before-count [unit]
#[test]
fn rounds_saved_by_an_earlier_build_count_the_same() {
    let mut s = failed_twice(PART, PART, |_| {});
    let adequate = format!("sha256:{PART}-adequate");
    let suite = format!("sha256:{UNIT}-suite");
    let items = serde_json::json!([
        { "subject": PART, "kind": "adequate", "inputs": adequate, "state": "unmet" },
        { "subject": UNIT, "kind": "suite", "inputs": suite, "state": "met" },
    ]);
    let ended = the(&s, "t").validation.records.iter().filter(|record| record.round == 2).map(|record| record.revision).max().expect("round 2 recorded");
    let record = |subject: &str, kind: &str, inputs: &str, verdict: &str, round: u32, generation: u64, revision: u64| serde_json::json!(
        { "subject": subject, "kind": kind, "inputs": inputs, "verdict": verdict, "round": round, "generation": generation, "revision": revision });
    let column = serde_json::json!({
        "rounds": [
            { "number": 1, "head": C1, "implemented": C1, "items": items, "state": "failed", "generation": 3, "findings": "Not met" },
            { "number": 2, "head": C2, "implemented": C2, "items": items, "state": "failed", "generation": 5, "findings": "Not met" },
        ],
        "records": [
            record(PART, "adequate", &adequate, "unmet", 2, 5, ended), record(UNIT, "suite", &suite, "met", 2, 5, ended),
        ],
        "failed": 2,
    });
    s.tasks.get_mut(&TaskId::from("t")).unwrap().validation = serde_json::from_value(column).expect("the validation column as an earlier build stored it");
    let mut started: DomainState = serde_json::from_value(serde_json::to_value(&s).unwrap()).expect("the state Alondra loads when it starts");

    let refused = ready_again(&mut started, "i3").unwrap_err();

    assert_eq!(refused.code, "repeated_failure");
    assert!(refused.message.contains(PART), "{}", refused.message);
}

// spec: validation-rounds/validation-ways-out/answered-card-does-not-hold [unit]
#[test]
fn a_card_the_user_already_answered_does_not_refuse_the_next_end_of_the_round() {
    let mut s = validating();
    s.tasks.get_mut(&TaskId::from("t")).unwrap().validation.current_mut().unwrap().returned = true;
    must(&mut s, node("c"), Command::EndValidation { task_id: "t".into(), findings: "bazelisk is not installed".into() });
    hand_over(&mut s, "d", 4);
    must(&mut s, node("d"), Command::EndValidation { task_id: "t".into(), findings: "bazelisk is still missing".into() });
    let card = validation(&s).exhausted.clone().expect("the stuck task asks the user");
    answer(&mut s, card, VALIDATE_AGAIN, None).unwrap();
    hand_over(&mut s, "e", 5);
    must(&mut s, node("e"), Command::EndValidation { task_id: "t".into(), findings: "bazelisk is missing again".into() });
    assert_eq!(handover(&s).unwrap().cause, HandoverCause::ValidatorRetry { round: 1 });
    hand_over(&mut s, "f", 6);
    let cards = s.interactions.len();
    let findings = "The suite needs a database this Mac lacks";
    must(&mut s, node("f"), Command::EndValidation { task_id: "t".into(), findings: findings.into() });
    let round = validation(&s).current().unwrap();
    assert_eq!((round.number, round.state, round.findings.as_deref()), (1, RoundState::Blocked, Some(findings)));
    let next = handover(&s).unwrap();
    assert_eq!((next.to, next.cause), (ExecutionRole::Implementer, HandoverCause::ValidationBlocked { round: 1 }));
    assert_eq!((s.interactions.len(), validation(&s).exhausted.clone()), (cards, None), "no new card asks the user how the task goes on");
    assert_aggregate_rules(&s);
}

const VALIDATED_ELSEWHERE: &str = "2222222222222222222222222222222222222222";

// spec: validation-rounds/validation-ways-out/follows-a-merge-of-the-base [unit]
#[test]
fn a_record_read_on_the_commit_the_round_follows_moves_the_round_there_and_keeps_what_was_handed_over() {
    let mut s = validating();
    let mut followed = super::validation_tests::record("billing/unit", ValidationKind::Suite, ValidationVerdict::Met);
    if let Command::RecordValidation { head, .. } = &mut followed { *head = Some(VALIDATED_ELSEWHERE.into()); }
    must(&mut s, node("c"), followed);
    let round = validation(&s).current().unwrap();
    assert_eq!((round.head.as_str(), round.implemented.as_str()), (VALIDATED_ELSEWHERE, HEAD));
    assert_aggregate_rules(&s);
}

/// What the agent says when nothing is left to validate on its commit.
fn ready_with_nothing() -> Command {
    Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items: vec![], scope: vec![], unpassed: vec![] }
}
fn present_checked(id: &str, scenario: &str) -> Command {
    let targets = vec![DeliveryTarget::Text { text: "Done".into() }];
    Command::PresentResult {
        attachments: vec![], task_id: "t".into(), interaction_id: id.into(), body: "Full refunds pay 40 EUR".into(),
        card: CardSpec::delivery("Review the result", &targets, true), targets, is_final: true, nothing_to_review: false,
        checklist: vec![ChecklistMark { item: "1".into(), evidence: vec![Evidence { kind: EvidenceKind::Scenario, value: scenario.into(), detail: None }] }],
    }
}

// spec: validation-rounds/validation-ways-out/own-round-left-unfinished [unit]
#[test]
fn a_round_its_own_agent_ended_unfinished_does_not_hold_the_delivery() {
    let mut s = approved();
    must(&mut s, node("a"), ready());
    must(&mut s, node("a"), Command::EndValidation { task_id: "t".into(), findings: "The suite needs a database this Mac lacks".into() });
    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Interrupted);
    assert_eq!(exec(&mut s, node("a"), ready_with_nothing()).unwrap_err().code, "nothing_to_validate");
    assert_eq!(exec(&mut s, node("a"), Command::EndValidation { task_id: "t".into(), findings: "Nothing left".into() }).unwrap_err().code, "no_validation");
    must(&mut s, Actor::System, reading(vec![]));

    let presented = exec(&mut s, node("a"), present_checked("result-1", FULL));

    assert!(presented.is_ok(), "nothing is left to validate and no validator will take the round: {:?}", presented.err());
    assert_eq!(the(&s, "t").final_presentation, Some("result-1".into()));
    assert_aggregate_rules(&s);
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

// spec: pr-records/round-of-a-closed-pr/round-ends [unit]
#[test]
fn the_round_of_a_pull_request_closed_without_merging_ends_and_holds_no_later_delivery() {
    let mut s = approved();
    let first = registers(&mut s, "a", 4, C1);
    ends(&mut s, &first, PrState::Merged);
    let closed = registers(&mut s, "a", 8, HEAD);
    must(&mut s, node("a"), ready());
    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Validating);

    ends(&mut s, &closed, PrState::Closed);

    let round = the(&s, "t").validation.current().cloned().unwrap();
    assert_eq!(round.state, RoundState::Blocked);
    assert!(round.findings.as_deref().is_some_and(|findings| findings.contains("owner/repo#8")), "{:?}", round.findings);
    must(&mut s, Actor::System, reading(vec![]));
    let presented = exec(&mut s, node("a"), present_checked("result-1", FULL));
    assert!(presented.is_ok(), "{:?}", presented.err());
    assert_aggregate_rules(&s);
}

// spec: pr-records/round-of-a-closed-pr/round-ends [unit]
#[test]
fn the_round_on_an_earlier_commit_of_the_last_open_pull_request_ends_when_it_closes() {
    let mut s = approved();
    let closed = registers(&mut s, "a", 8, HEAD);
    must(&mut s, node("a"), ready());
    s.pull_requests.get_mut(&closed).unwrap().head = C2.into();
    ends(&mut s, &closed, PrState::Closed);
    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Blocked);
}

// spec: pr-records/round-of-a-closed-pr/validator-hands-back [unit]
#[test]
fn a_validator_of_a_closed_pull_request_hands_the_work_to_an_implementer() {
    let mut s = staged_validating();
    let merged = hosted_pr_id("github.com", "owner/repo", 4);
    let mut first = s.pull_requests[&PrId::from("pr")].clone();
    (first.id, first.number, first.state, first.head, first.merged_head) = (merged.clone(), 4, PrState::Merged, C2.into(), Some(C2.into()));
    s.pull_requests.insert(merged.clone(), first);
    s.tasks.get_mut(&TaskId::from("t")).unwrap().later_prs.push(merged);

    ends(&mut s, &"pr".into(), PrState::Closed);

    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Blocked);
    let owed = handover(&s).expect("a new implementer takes over");
    assert_eq!((owed.to, owed.cause), (ExecutionRole::Implementer, HandoverCause::ValidationBlocked { round: 1 }));
}

// spec: pr-records/round-of-a-closed-pr/validator-hands-back [unit]
#[test]
fn a_round_whose_validator_has_not_started_ends_and_brings_an_implementer_instead() {
    let mut s = implementing();
    must(&mut s, node("b"), Command::RegisterPr { task_id: "t".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "owner/repo".into(),
        number: 1, head: C1.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
    must(&mut s, node("b"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: C1.into(), items: round_items(), scope: vec![], unpassed: vec![] });
    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Requested);

    ends(&mut s, &"pr".into(), PrState::Closed);

    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Blocked);
    assert_eq!(handover(&s).expect("a new implementer takes over").to, ExecutionRole::Implementer);
}

// spec: pr-records/round-of-a-closed-pr/round-ends [unit]
#[test]
fn the_round_that_names_a_pull_request_ends_when_it_closes_though_another_stays_open() {
    let mut s = approved();
    registers(&mut s, "a", 8, C2);
    let closed = registers(&mut s, "a", 9, C1);
    let Command::ReadyForValidation { task_id, head, items, scope, unpassed, .. } = ready() else { unreachable!() };
    must(&mut s, node("a"), Command::ReadyForValidation { pull_request: Some("owner/repo#9".into()), task_id, head, items, scope, unpassed });

    ends(&mut s, &closed, PrState::Closed);

    let round = the(&s, "t").validation.current().cloned().unwrap();
    assert_eq!((round.pr, round.state), (Some(closed), RoundState::Blocked));
}

// spec: pr-records/round-of-a-closed-pr/another-round-goes-on [unit]
#[test]
fn closing_another_pull_request_leaves_the_round_open() {
    let mut s = approved();
    registers(&mut s, "a", 8, HEAD);
    let other = registers(&mut s, "a", 9, C2);
    must(&mut s, node("a"), ready());
    ends(&mut s, &other, PrState::Closed);
    let round = the(&s, "t").validation.current().cloned().unwrap();
    assert_eq!((round.state, round.head.as_str()), (RoundState::Validating, HEAD));
}

// spec: validation-rounds/validation-ways-out/used-delivery-id [unit]
#[test]
fn a_delivery_sent_with_the_id_of_a_stored_card_is_refused_at_once_not_as_unread() {
    let mut s = approved();
    must(&mut s, Actor::System, reading(vec![]));
    must(&mut s, node("a"), present_checked("result-1", FULL));
    must(&mut s, node("a"), Command::Withdraw { interaction_id: "result-1".into() });
    s.tasks.get_mut(&TaskId::from("t")).unwrap().validation.readings.clear();

    let refused = exec(&mut s, node("a"), present_checked("result-1", FULL)).unwrap_err();

    assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("invalid_input", Some("interaction_id")), "{refused:?}");
    assert!(refused.message.contains("result-1") && refused.message.contains("interaction_id you have not used"), "{}", refused.message);
}

// spec: validation-rounds/validation-ways-out/round-no-validator-takes [unit]
#[test]
fn a_stored_round_whose_validator_never_started_does_not_hold_the_implementers_delivery() {
    let mut s = super::spec_tests::implementing();
    must(&mut s, node("b"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items: vec![item(PART, ValidationKind::Adequate)], scope: vec![], unpassed: vec![] });
    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Requested);
    s.tasks.get_mut(&TaskId::from("t")).unwrap().stages.handover = None;
    let mut started: DomainState = serde_json::from_value(serde_json::to_value(&s).unwrap()).expect("the state Alondra loads when it starts");
    must(&mut started, Actor::System, reading(vec![]));

    let presented = exec(&mut started, node("b"), present_checked("result-1", PART));

    assert!(presented.is_ok(), "no validator is coming for the round: {:?}", presented.err());
    assert_eq!(the(&started, "t").final_presentation, Some("result-1".into()));
}

// spec: validation-rounds/validation-ways-out/coming-validator-holds [unit]
#[test]
fn a_round_a_validator_is_coming_for_still_holds_the_implementers_delivery() {
    let mut s = super::spec_tests::implementing();
    must(&mut s, node("b"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items: vec![item(PART, ValidationKind::Adequate)], scope: vec![], unpassed: vec![] });
    must(&mut s, Actor::System, reading(vec![]));

    let refused = exec(&mut s, node("b"), present_checked("result-1", PART)).unwrap_err();

    assert_eq!(refused.code, "validation_open");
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

// spec: delivered-prs/other-repository-prs/blocked-train-is-delivered [unit]
#[test]
fn the_pull_request_another_task_cannot_take_is_delivered_by_the_task_that_owns_it() {
    let mut s = train();
    assert_eq!(register_for_t2(&mut s).unwrap_err().code, "pr_owned_by_other_task");
    must(&mut s, Actor::System, train_reading(APP_HEAD, None, true, vec![]));
    must(&mut s, Actor::System, train_reading(LIB_HEAD, Some("owner/lib"), false, vec![]));

    present_train(&mut s).unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));

    assert_eq!(the(&s, "t").final_presentation, Some("train".into()));
    let mut cards = pr_cards(&s);
    cards.sort();
    let mut expected = vec![app_pr(), lib_pr()];
    expected.sort();
    assert_eq!(cards, expected, "one card for each pull request");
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

// spec: delivered-prs/own-stack/whole-stack [unit]
#[test]
fn a_task_in_stages_delivers_the_whole_stack_with_one_card_for_each() {
    let mut s = own_stack();
    must(&mut s, Actor::System, stacked_reading(LIB_HEAD, "parser", vec![]));
    present_stacked(&mut s, &[(5, APP_HEAD), (6, LIB_HEAD)], first_point()).unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));
    let mut cards = pr_cards(&s);
    cards.sort();
    assert_eq!(cards, [app_pr(), hosted_pr_id("github.com", "owner/app", 6)]);
}

// spec: delivered-prs/own-stack/registered-on-its-own-branch [unit]
#[test]
fn a_pull_request_on_the_branch_of_another_one_of_the_task_is_registered() {
    let mut s = own_stack();
    register_stacked(&mut s, 7, HEAD, "formatter", "printer").unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));
    assert_eq!(s.pull_requests[&hosted_pr_id("github.com", "owner/app", 7)].task_id, TaskId::from("t"));
}

// spec: delivered-prs/own-stack/another-branch-is-refused [unit]
#[test]
fn a_pull_request_on_any_other_branch_is_still_refused() {
    let mut s = own_stack();
    must(&mut s, Actor::System, Command::RegisterAgent { agent_id: "c".into(), name: "c".into(), at: 0 });
    task(&mut s, "t2", Some("c"));
    must(&mut s, node("c"), Command::RegisterPr {
        task_id: "t2".into(), pr_id: hosted_pr_id("github.com", "owner/app", 9), host: "github.com".into(), repository: "owner/app".into(),
        number: 9, head: BASE.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: Some("theirs".into()), worktree: None
    });
    for branch in ["unknown", "theirs"] {
        assert_eq!(register_stacked(&mut s, 7, HEAD, "formatter", branch).unwrap_err().code, "pr_base_unexpected", "{branch}");
    }
    s.pull_requests.get_mut(&hosted_pr_id("github.com", "owner/app", 6)).unwrap().state = PrState::Closed;
    assert_eq!(register_stacked(&mut s, 7, HEAD, "formatter", "printer").unwrap_err().code, "pr_base_unexpected", "closed without merging");
}

// spec: delivered-prs/own-stack/only-the-lowest [unit]
#[test]
fn a_task_in_stages_delivers_only_the_lowest_with_the_one_above_not_even_read() {
    let mut s = own_stack();
    present_stacked(&mut s, &[(5, APP_HEAD)], vec![]).unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));
    let InteractionPayload::Delivery { targets, .. } = &s.interactions[&"stack".into()].payload else { panic!("a delivery") };
    assert_eq!(*targets, [DeliveryTarget::PullRequest { pr_id: app_pr(), head: APP_HEAD.into() }], "and the points of the plan left to the one above stay pending");
    assert_eq!(ReadIndex::build(&s).cards().len(), 1, "one card, for owner/app#5");
    let mut s = own_stack();
    assert_eq!(present_stacked(&mut s, &[(5, "")], first_point()).unwrap_err().code, "validation_unread", "asked for all, the one above has to be read");
}

// spec: delivered-prs/other-repository-prs/refusal-names-the-owner [unit]
#[test]
fn registering_a_pull_request_a_live_task_owns_names_that_task() {
    let mut s = train();
    s.tasks.get_mut(&TaskId::from("t")).unwrap().title = "Replace the spec engine".into();

    let refused = register_for_t2(&mut s).unwrap_err();

    assert_eq!(refused.code, "pr_owned_by_other_task");
    assert!(refused.message.contains("«Replace the spec engine»") && refused.message.contains("delivers it"), "{}", refused.message);
    assert_eq!(s.pull_requests[&lib_pr()].task_id, TaskId::from("t"));
}

const LIB_WORKTREE: &str = "/worktrees/lib/t";

fn register_lib_with_worktree(s: &mut DomainState, worktree: &str) -> Result<CommandOutcome, DomainError> {
    exec(s, node("b"), Command::RegisterPr {
        task_id: "t".into(), pr_id: lib_pr(), host: "github.com".into(), repository: "owner/lib".into(), number: 2,
        head: LIB_HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: Some("parse-config".into()), worktree: Some(worktree.into()),
    })
}

// spec: delivered-prs/other-repository-prs/worktree-named-at-registration [unit]
// spec: delivered-prs/other-repository-prs/worktree-named-at-registration-2 [unit]
#[test]
fn registering_a_pull_request_with_the_worktree_the_node_made_records_it_as_the_tasks() {
    let mut s = train();
    assert!(!the(&s, "t").worktrees.contains_key(LIB_WORKTREE));

    register_lib_with_worktree(&mut s, LIB_WORKTREE).unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));

    assert_eq!(s.pull_requests[&lib_pr()].task_id, TaskId::from("t"));
    let recorded = &the(&s, "t").worktrees[LIB_WORKTREE];
    assert_eq!((recorded.origin, recorded.branch.as_deref(), recorded.end), (WorktreeOrigin::Entered, Some("parse-config"), None));
    assert!(the(&s, "t").open_worktrees().any(|(path, _)| path == LIB_WORKTREE), "the delivery reads the task's open worktrees");

    must(&mut s, Actor::System, train_reading(APP_HEAD, None, true, vec![]));
    must(&mut s, Actor::System, train_reading(LIB_HEAD, Some("owner/lib"), false, vec![]));
    present_train(&mut s).unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));
    assert_eq!(pr_cards(&s).iter().filter(|pr| **pr == lib_pr()).count(), 1, "one card for owner/lib#2");
}

// spec: delivered-prs/other-repository-prs/closed-pull-request-worktree-not-read [unit]
#[test]
fn a_worktree_of_another_repository_whose_pull_request_closed_stays_the_tasks_and_the_delivery_goes_on_without_it() {
    let mut s = train();
    register_lib_with_worktree(&mut s, LIB_WORKTREE).unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));
    must(&mut s, Actor::System, Command::ObservePrState { pr_id: lib_pr(), head: LIB_HEAD.into(), base: "main".into(), state: PrState::Closed, merged_head: None });
    must(&mut s, Actor::System, train_reading(APP_HEAD, None, true, vec![]));

    let targets = vec![DeliveryTarget::PullRequest { pr_id: app_pr(), head: APP_HEAD.into() }];
    exec(&mut s, node("b"), Command::PresentResult {
        attachments: vec![], task_id: "t".into(), interaction_id: "app-only".into(), body: "The caller".into(),
        card: CardSpec::delivery("Review the result", &targets, true), targets, is_final: true, nothing_to_review: false,
        checklist: vec![ChecklistMark { item: "1".into(), evidence: vec![Evidence { kind: EvidenceKind::Scenario, value: "billing.partial/part".into(), detail: None }] }],
    }).unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));

    assert_eq!(the(&s, "t").final_presentation, Some("app-only".into()));
    assert!(the(&s, "t").open_worktrees().any(|(path, _)| path == LIB_WORKTREE), "it stays the task's until the task closes");
}

// spec: delivered-prs/other-repository-prs/named-worktree-refused [unit]
#[test]
fn a_named_worktree_another_task_holds_is_refused_and_nothing_changes() {
    let mut s = train();
    s.tasks.get_mut(&TaskId::from("t2")).unwrap().worktrees.insert(LIB_WORKTREE.into(), TaskWorktree {
        origin: WorktreeOrigin::Entered, branch: None, discard: false, end: None });
    let before = s.clone();

    let refused = register_lib_with_worktree(&mut s, LIB_WORKTREE).unwrap_err();

    assert_eq!(refused.code, "pr_worktree_refused");
    assert!(refused.message.contains("task t2 holds it"), "{}", refused.message);
    assert_eq!(s, before, "neither the pull request nor any worktree changed");
    assert_eq!(register_lib_with_worktree(&mut s, "worktrees/lib/t").unwrap_err().code, "pr_worktree_refused", "a relative path is refused too");
}

// spec: delivered-prs/other-repository-prs/other-repository-with-specs-passes [unit]
#[test]
fn a_pull_request_of_another_repository_whose_suites_passed_is_delivered() {
    let mut s = train();
    must(&mut s, Actor::System, train_reading(APP_HEAD, None, true, vec![]));
    must(&mut s, Actor::System, train_reading(LIB_HEAD, Some("owner/lib"), true, vec![]));

    present_train(&mut s).unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));

    assert_eq!(the(&s, "t").final_presentation, Some("train".into()));
}

// spec: delivered-prs/other-repository-prs/other-repository-with-specs-not-passed [unit]
#[test]
fn a_pull_request_of_another_repository_whose_suites_did_not_pass_is_refused() {
    let mut s = train();
    must(&mut s, Actor::System, train_reading(APP_HEAD, None, true, vec![]));
    must(&mut s, Actor::System, train_reading(LIB_HEAD, Some("owner/lib"), true, vec![item("lib/unit", ValidationKind::Suite)]));

    let refused = present_train(&mut s).unwrap_err();

    assert_eq!(refused.code, "suites_not_passed");
    assert!(refused.message.contains("owner/lib#2") && refused.message.contains("lib/unit"), "{}", refused.message);
    assert_eq!(the(&s, "t").final_presentation, None);
    assert!(pr_cards(&s).is_empty(), "no card is created");
}

// spec: delivered-prs/other-repository-prs/other-repository-with-specs-judgment-owed [unit]
#[test]
fn a_pull_request_of_another_repository_with_a_judgment_not_recorded_is_refused() {
    let mut s = train();
    must(&mut s, Actor::System, train_reading(APP_HEAD, None, true, vec![]));
    must(&mut s, Actor::System, train_reading(LIB_HEAD, Some("owner/lib"), true, vec![item("lib/looks-right", ValidationKind::Judged)]));

    let refused = present_train(&mut s).unwrap_err();

    assert_eq!(refused.code, "validation_pending");
    assert!(refused.message.contains("owner/lib#2") && refused.message.contains("lib/looks-right"), "{}", refused.message);
    assert_eq!(the(&s, "t").final_presentation, None);
    assert!(pr_cards(&s).is_empty(), "no card is created");
}

// spec: delivered-prs/other-repository-prs/own-repository-unchanged [unit]
#[test]
fn the_pull_request_of_the_tasks_own_repository_still_needs_its_suites() {
    let mut s = train();
    must(&mut s, Actor::System, train_reading(APP_HEAD, None, true, vec![item("app/unit", ValidationKind::Suite)]));
    must(&mut s, Actor::System, train_reading(LIB_HEAD, Some("owner/lib"), false, vec![]));

    let refused = present_train(&mut s).unwrap_err();

    assert_eq!(refused.code, "suites_not_passed");
    assert!(refused.message.contains("owner/app#5") && refused.message.contains("app/unit"), "{}", refused.message);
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
const REVIEW: &str = "billing/refund-what-is-left [review]";
const LOOK: &str = "billing/refund-screen [look]";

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

// spec: validation-verdicts/person-judgment/an-agent-cannot-judge-it [unit]
#[test]
fn the_verdict_of_an_agent_is_refused_for_what_a_person_judges() {
    let mut s = probata_validating();
    let result = |subject: &str, kind: ValidationKind| ValidationResult { subject: subject.into(), kind, verdict: ValidationVerdict::Met, reasoning: Some("It looks right".into()),
        nearest_wrong: None, output: None, evidence: vec![], inputs: item(subject, kind).inputs };
    for command in [judged(LOOK, ValidationKind::Person, ValidationVerdict::Met),
        Command::RecordValidations { task_id: "t".into(), results: vec![result(LEFT, ValidationKind::Check), result(LOOK, ValidationKind::Person)], listed: None, head: None }] {
        let refused = exec(&mut s, node("c"), command).unwrap_err();
        assert_eq!(refused.code, "person_judges");
        assert!(refused.message.contains("ask") && refused.message.contains(&format!("judges \"{LOOK}\"")), "{}", refused.message);
    }
    assert_eq!((state_of(&s, LOOK), state_of(&s, LEFT)), (ValidationState::Running, ValidationState::Running), "nothing of either call is recorded");
}

// spec: validation-verdicts/person-judgment/the-answer-is-the-record [unit]
#[test]
fn the_option_the_user_presses_is_the_record_of_the_validation() {
    for (option, verdict, state) in [("holds", ValidationVerdict::Met, ValidationState::Met), ("does_not_hold", ValidationVerdict::Unmet, ValidationState::Unmet)] {
        let mut s = asked();
        let card = &s.interactions[&InteractionId::from("judge-1")];
        assert_eq!((card.recipient.clone(), card.card.title.as_deref()), (Recipient::User, Some("The refund screen shows what is left")));

        answer(&mut s, "judge-1".into(), option, Some("The total is cut")).unwrap();

        assert_eq!(state_of(&s, LOOK), state);
        let inputs = item(LOOK, ValidationKind::Person).inputs;
        let record = validation(&s).record(LOOK, ValidationKind::Person, &inputs).expect("the answer is recorded");
        assert_eq!((record.verdict, record.reasoning.as_deref()), (verdict, Some("The total is cut")));
        let told = told_of(&s, "judge-1");
        assert!(told.contains("judged by the user"), "{told}");
        assert!(told.contains("writes it to the ledger itself") && !told.contains("alondra spec"), "{told}");
        assert_aggregate_rules(&s);
    }
}

// spec: validation-verdicts/person-judgment/words-alone-record-nothing [unit]
#[test]
fn words_without_an_option_record_nothing() {
    let mut s = asked();

    answer(&mut s, "judge-1".into(), "", Some("Which phone is this?")).unwrap();

    assert_eq!(state_of(&s, LOOK), ValidationState::Running);
    assert!(validation(&s).records.is_empty());
    let InteractionPayload::Question { answer: Some(given), .. } = &s.interactions[&InteractionId::from("judge-1")].payload else { panic!("answered") };
    assert_eq!(given.inputs[ANSWER_TEXT], InputValue::Text("Which phone is this?".into()), "the agent gets the words");
    assert!(told_of(&s, "judge-1").contains("still pending"));
    must(&mut s, node("c"), ask_judgment("judge-2", LOOK, true));
}

// spec: validation-verdicts/person-judgment/an-answer-about-an-older-commit [unit]
#[test]
fn an_answer_about_an_older_capture_records_nothing_in_the_new_round() {
    let mut s = asked();
    must(&mut s, node("c"), judged(REVIEW, ValidationKind::Judged, ValidationVerdict::Unmet));
    must(&mut s, node("c"), Command::EndValidation { task_id: "t".into(), findings: "The refunded amount is wrong".into() });
    next_stage(&mut s, "i", 4);
    let changed = ValidationItem { inputs: "sha256:another-capture".into(), ..item(LOOK, ValidationKind::Person) };
    must(&mut s, node("i"), ready_with(C2, vec![item(REVIEW, ValidationKind::Judged), changed], &[]));
    next_stage(&mut s, "v", 5);

    answer(&mut s, "judge-1".into(), "holds", None).unwrap();

    assert_eq!(state_of(&s, LOOK), ValidationState::Running);
    assert!(validation(&s).records.iter().all(|record| record.kind != ValidationKind::Person));
    assert!(told_of(&s, "judge-1").contains("about an earlier version"), "{}", told_of(&s, "judge-1"));
}

// spec: validation-verdicts/person-judgment/only-what-a-person-judges [unit]
#[test]
fn a_card_judges_only_a_pending_check_that_asks_for_a_person() {
    let mut s = probata_validating();
    let before = s.interactions.len();
    for (check, read) in [(LEFT, true), ("billing/no-such-rule [look]", false)] {
        let refused = exec(&mut s, node("c"), ask_judgment("judge-1", check, read)).unwrap_err();
        assert_eq!(refused.code, "not_a_person_judgment");
        assert!(refused.message.contains(check), "{}", refused.message);
    }
    assert_eq!(s.interactions.len(), before, "no card is created");
    must(&mut s, node("c"), ask_judgment("judge-1", LOOK, true));
    answer(&mut s, "judge-1".into(), "holds", None).unwrap();
    assert_eq!(exec(&mut s, node("c"), ask_judgment("judge-2", LOOK, true)).unwrap_err().code, "not_a_person_judgment", "it is judged already");
}

/// What Alondra read of `commit` of the pull request with Probata.
fn probata_reading(commit: &str, owed: Vec<ValidationItem>) -> Command {
    let Command::RecordCommitReading { task_id, mut reading } = pr_reading(commit, owed, vec![]) else { unreachable!() };
    reading.shared_ledger = Some(Default::default());
    Command::RecordCommitReading { task_id, reading }
}

// spec: probata-delivery/probata-delivery/an-update-that-reopens-checks [unit]
#[test]
fn a_delivery_whose_update_reopened_a_check_goes_back_naming_it() {
    let mut s = asked();
    answer(&mut s, "judge-1".into(), "holds", None).unwrap();
    must(&mut s, node("c"), judged(REVIEW, ValidationKind::Judged, ValidationVerdict::Met));
    must(&mut s, Actor::System, probata_reading(C1, vec![]));
    let mut present = present_pr("result-1", C1);
    if let Command::PresentResult { checklist, .. } = &mut present { checklist[0].evidence[0] = Evidence { kind: EvidenceKind::Scenario, value: PART.into(), detail: None }; }
    must(&mut s, node("c"), present);

    let what = alondra_domain_model::expired_entries(&[LEFT.to_owned()]);
    let text = alondra_domain_model::refreshed_but_expired_text(1, "https://github.com/owner/repo/pull/1", "main", C2, &what, the(&s, "t").validation.by_probata());
    must(&mut s, Actor::System, Command::SubmitFeedback { attachments: vec![], presentation_id: "result-1".into(), targets: vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: C1.into() }],
        body: text.clone(), instruction: Instruction::Conflicts, merge_failure: Some(MergeFailure { number: 1, reason: alondra_domain_model::refreshed_but_expired_reason("main", &what) }) });

    assert!(text.contains(LEFT) && !text.contains(REVIEW) && text.contains("nothing to commit") && !text.contains("commit the ledger"), "{text}");
    assert!(told(&s).iter().any(|told| told.contains(LEFT)) || handover(&s).is_some_and(|owed| owed.cause == HandoverCause::WorkReturned), "the task goes back to its work");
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

// spec: validation-verdicts/rejected-test/nobody-records-a-pass [unit]
#[test]
fn the_pass_of_a_test_is_never_recorded() {
    let mut s = passing_test_validating();
    let review = ValidationResult { subject: REVIEW.into(), kind: ValidationKind::Judged, verdict: ValidationVerdict::Met, reasoning: Some("It shows what is left".into()),
        nearest_wrong: None, output: None, evidence: vec![], inputs: item(REVIEW, ValidationKind::Judged).inputs };
    let passed = ValidationResult { subject: LEFT.into(), kind: ValidationKind::Check, inputs: item(LEFT, ValidationKind::Check).inputs, ..review.clone() };
    for (command, code) in [
        (of_the_test(ValidationVerdict::Met, Some("It passed")), "pass_from_the_ledger"),
        (of_the_test(ValidationVerdict::Incomplete, Some("It did not run")), "pass_from_the_ledger"),
        (Command::RecordValidations { task_id: "t".into(), results: vec![review, passed], listed: None, head: None }, "invalid_batch"),
    ] {
        let refused = exec(&mut s, node("c"), command).unwrap_err();
        assert_eq!(refused.code, code);
        let told = format!("{} {}", refused.code, refused.message);
        for said in [LEFT, "pass_from_the_ledger", "comes from Probata's ledger", "Record only a test that does not prove its rule, as unmet"] {
            assert!(told.contains(said), "«{said}»: {told}");
        }
        assert!(validation(&s).records.is_empty(), "{:?}", validation(&s).records);
        assert_eq!(state_of(&s, REVIEW), ValidationState::Running);
    }
}

// spec: validation-verdicts/rejected-test/a-rejection-says-why [unit]
#[test]
fn a_test_is_not_rejected_without_saying_why() {
    let mut s = passing_test_validating();

    let refused = exec(&mut s, node("c"), of_the_test(ValidationVerdict::Unmet, None)).unwrap_err();

    assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("invalid_input", Some("reasoning")));
    assert!(validation(&s).records.is_empty());
}

// spec: validation-verdicts/rejected-test/a-rejected-test-sends-the-work-back [unit]
#[test]
fn a_rejected_test_the_round_did_not_list_sends_the_work_back() {
    let mut s = passing_test_validating();
    must(&mut s, node("c"), judged(REVIEW, ValidationKind::Judged, ValidationVerdict::Met));

    must(&mut s, node("c"), of_the_test(ValidationVerdict::Unmet, Some(WHOLE_ORDER)));

    assert_eq!(state_of(&s, LEFT), ValidationState::Unmet);
    let refused = exec(&mut s, node("c"), present_pr("result-1", C1)).unwrap_err();
    assert_eq!(refused.code, "validation_unmet");
    assert!(refused.message.contains(LEFT), "{}", refused.message);
    must(&mut s, node("c"), ends_round("The test is too weak"));
    assert_eq!(validation(&s).current().unwrap().state, RoundState::Failed);
    let failing = crate::spec_card::failing(validation(&s), 1, alondra_core::text::Lang::En);
    assert!(failing.contains(LEFT) && failing.contains("does not prove its rule") && failing.contains(WHOLE_ORDER), "{failing}");
    assert_aggregate_rules(&s);
}

// spec: validation-verdicts/rejected-test/a-rejected-test-sends-the-work-back [unit]
#[test]
fn the_agent_that_rejects_a_test_of_its_own_work_is_told_why() {
    let mut s = own_passing_test_validating();
    must(&mut s, node("a"), of_the_test(ValidationVerdict::Unmet, Some(WHOLE_ORDER)));
    let refused = exec(&mut s, node("a"), present_unstaged_pr("result-1")).unwrap_err();
    assert_eq!(refused.code, "validation_unmet");
    assert!(refused.message.contains(LEFT), "{}", refused.message);

    must(&mut s, node("a"), ends_round("The test is too weak"));

    assert_eq!(validation(&s).current().unwrap().state, RoundState::Failed);
    let told = told(&s);
    assert!(told.iter().any(|told| told.contains(LEFT) && told.contains(WHOLE_ORDER)), "{told:?}");
}

// spec: validation-verdicts/rejected-test/a-rejected-test-is-listed-again [unit]
#[test]
fn the_next_round_waits_for_the_rejected_test() {
    for commit in [C1, C2] {
        let mut s = passing_test_validating();
        must(&mut s, node("c"), judged(REVIEW, ValidationKind::Judged, ValidationVerdict::Met));
        must(&mut s, node("c"), of_the_test(ValidationVerdict::Unmet, Some(WHOLE_ORDER)));
        must(&mut s, node("c"), ends_round("The test is too weak"));
        next_stage(&mut s, "i", 4);

        must(&mut s, node("i"), ready_with(commit, vec![item(LEFT, ValidationKind::Check)], &[]));

        let round = validation(&s).current().unwrap();
        assert_eq!((round.number, round.head.as_str()), (2, commit));
        assert_eq!(round.owed().map(|item| item.subject.as_str()).collect::<Vec<_>>(), [LEFT]);
    }
}

// spec: validation-verdicts/rejected-test/a-rejected-test-holds-the-delivery [unit]
#[test]
fn a_rejected_test_holds_the_delivery_although_the_commit_read_clean_before() {
    let mut s = own_passing_test_validating();
    must(&mut s, node("a"), of_the_test(ValidationVerdict::Unmet, Some(WHOLE_ORDER)));
    must(&mut s, node("a"), ends_round("The test is too weak"));

    let refused = exec(&mut s, node("a"), present_unstaged_pr("result-1")).unwrap_err();

    assert_eq!(refused.code, "validation_required");
    assert!(refused.message.contains(LEFT) && refused.message.contains("ready_for_validation") && refused.message.contains("was rejected"), "{}", refused.message);
    assert!(validation(&s).awaits_reading(HEAD), "Alondra reads the commit again before it delivers by itself");
}

// spec: validation-verdicts/rejected-test/judged-good-with-its-reasoning [unit]
#[test]
fn a_rejected_test_is_judged_good_only_with_its_reasoning() {
    for later_round in [true, false] {
        let mut s = own_passing_test_validating();
        must(&mut s, node("a"), of_the_test(ValidationVerdict::Unmet, Some(WHOLE_ORDER)));
        if later_round {
            must(&mut s, node("a"), ends_round("The test is too weak"));
            must(&mut s, node("a"), ready_with(HEAD, vec![item(LEFT, ValidationKind::Check)], &[]));
        }

        let refused = exec(&mut s, node("a"), of_the_test(ValidationVerdict::Met, None)).unwrap_err();
        assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("invalid_input", Some("reasoning")));
        must(&mut s, node("a"), of_the_test(ValidationVerdict::Met, Some("It now refunds more than what is left")));

        assert_eq!(state_of(&s, LEFT), ValidationState::Met);
        assert!(validation(&s).rejected_tests().is_empty(), "the next round does not list it");
        must(&mut s, node("a"), present_unstaged_pr("result-1"));
        assert_eq!(the(&s, "t").final_presentation, Some("result-1".into()));
        assert_aggregate_rules(&s);
    }
}

// spec: validation-verdicts/rejected-test/a-round-of-an-earlier-version [unit]
#[test]
fn a_round_stored_with_its_tests_pending_waits_only_for_their_pass_in_the_ledger() {
    let validating = || {
        let mut s = implementing();
        must(&mut s, node("b"), Command::RegisterPr { task_id: "t".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "owner/repo".into(),
            number: 1, head: C1.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
        must(&mut s, node("b"), ready_with(C1, vec![item(LEFT, ValidationKind::Check), item(REVIEW, ValidationKind::Judged)], &[]));
        next_stage(&mut s, "c", 3);
        let stored = serde_json::to_value(&s).unwrap();
        assert!(!stored["tasks"]["t"]["validation"].to_string().contains("rejected"), "as 0.3.105 stored it");
        let mut s: DomainState = serde_json::from_value(stored).expect("the state stored by 0.3.105 still reads");
        assert_eq!(state_of(&s, LEFT), ValidationState::Running);
        must(&mut s, node("c"), judged(REVIEW, ValidationKind::Judged, ValidationVerdict::Met));
        s
    };

    let mut passed = validating();
    must(&mut passed, Actor::System, probata_reading(C1, vec![]));
    must(&mut passed, node("c"), present_pr("result-1", C1));

    let mut without = validating();
    must(&mut without, Actor::System, probata_reading(C1, vec![item(LEFT, ValidationKind::Check)]));
    let refused = exec(&mut without, node("c"), present_pr("result-1", C1)).unwrap_err();
    assert_eq!(refused.code, "validation_pending");
    assert!(refused.message.contains(LEFT) && refused.message.contains("spec_run"), "{}", refused.message);
}

// spec: probata-delivery/probata-delivery/older-tasks-still-read [unit]
#[test]
fn validations_stored_by_version_0_3_97_read_with_the_same_kind_state_and_fingerprint() {
    let kinds = [("suite", ValidationKind::Suite), ("adequate", ValidationKind::Adequate), ("judged", ValidationKind::Judged), ("reference", ValidationKind::Reference)];
    let mut stored = serde_json::to_value(unstaged()).unwrap();
    stored["tasks"]["t"]["validation"] = serde_json::json!({ "rounds": [{
        "number": 1, "head": C1, "implemented": C1, "state": "validating", "generation": 3,
        "items": kinds.map(|(kind, _)| serde_json::json!({ "subject": format!("billing/{kind}"), "kind": kind, "inputs": format!("sha256:{kind}"), "state": "met" })),
    }] });

    let read: DomainState = serde_json::from_value(stored).expect("the state stored by 0.3.97 still reads");

    let items: Vec<_> = validation(&read).current().unwrap().items.iter().map(|item| (item.subject.clone(), item.kind, item.state, item.inputs.clone())).collect();
    assert_eq!(items, kinds.map(|(name, kind)| (format!("billing/{name}"), kind, ValidationState::Met, format!("sha256:{name}"))));
    assert!(!validation(&read).by_probata());
}

// spec: kept-components/probata-map/older-tasks-read [unit]
#[test]
fn a_task_stored_before_the_probata_map_reads_with_its_files_and_is_approved_and_accepted() {
    let read = |state: &DomainState| {
        let stored = serde_json::to_value(state).unwrap();
        let specs = stored["tasks"]["t"]["specs"].to_string();
        for field in ["\"probata\":{", "probata_joined", "requested"] {
            assert!(!specs.contains(field), "{field} is not part of what 0.3.109 stored: {specs}");
        }
        let read: DomainState = serde_json::from_value(stored).expect("the state stored by 0.3.109 still reads");
        assert_eq!(the(&read, "t").specs, the(state, "t").specs);
        read
    };
    let mut waiting = read(&proposed());
    let draft = the(&waiting, "t").specs.draft.expect("proposed specs");
    assert!(!draft.files.is_empty() && draft.check.probata.is_none());
    answer(&mut waiting, plan_id(), Hold::APPROVE, None).expect("the plan can be approved");

    let mut delivering = world();
    task(&mut delivering, "t", Some("a"));
    deliver(&mut delivering, "t", "a", "d1");
    delivering.tasks.get_mut(&TaskId::from("t")).unwrap().specs = approved().tasks[&TaskId::from("t")].specs.clone();
    let mut delivering = read(&delivering);
    let kept = the(&delivering, "t").specs.approved.expect("approved specs");
    assert!(!kept.files.is_empty() && kept.probata.is_none());
    must(&mut delivering, user(), Command::AcceptDelivery { presentation_id: "d1".into(), targets: vec![DeliveryTarget::Text { text: "Done".into() }] });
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

// spec: task-ownership/card-owner/listed-by-the-next-session [unit]
#[test]
fn the_session_that_holds_the_task_now_lists_the_card_an_earlier_session_wrote() {
    let s = taken_over(false);
    assert_eq!(open_ids(&s, node("b"), "t"), vec!["old"]);
    assert_eq!(s.interactions[&InteractionId::from("old")].card.effective_title(), TOOLCHAIN);
    assert_eq!(open_ids(&s, node("c"), "t"), Vec::<String>::new(), "a session of another task reads none of them");
}

// spec: task-ownership/card-owner/withdrawn-then-delivered [unit]
#[test]
fn the_session_that_holds_the_task_now_withdraws_the_earlier_card_and_delivers() {
    let mut s = taken_over(false);
    let refused = exec(&mut s, node("b"), present("final")).unwrap_err();
    assert_eq!(refused.code, "unanswered_questions", "{refused}");
    assert!(refused.message.contains(TOOLCHAIN), "{refused}");

    must(&mut s, node("b"), Command::Withdraw { interaction_id: "old".into() });
    let old = &s.interactions[&InteractionId::from("old")];
    assert!(old.withdrawn && matches!(old.payload, InteractionPayload::Question { answer: None, .. }), "closed without an answer");

    must(&mut s, node("b"), present("final"));
    assert_eq!(the(&s, "t").final_presentation, Some("final".into()), "the final result waits for the user's review");
    assert_aggregate_rules(&s);
}

// spec: task-ownership/card-owner/replaced-by-the-next-session [unit]
#[test]
fn the_session_that_holds_the_task_now_replaces_the_earlier_card() {
    let mut s = taken_over(false);
    must(&mut s, node("b"), toolchain_ask("new", "t", "Keep the current toolchain?", false, Some("old")));
    assert!(!s.open(&s.interactions[&InteractionId::from("old")]), "the earlier card is closed");
    assert_eq!(open_ids(&s, node("b"), "t"), vec!["new"]);
}

// spec: task-ownership/card-owner/held-to-the-card-rules [unit]
#[test]
fn the_session_that_holds_the_task_now_is_held_to_the_rules_of_the_earlier_card() {
    let mut s = taken_over(true);
    let refused = exec(&mut s, node("b"), toolchain_ask("new", "t", "Keep the current toolchain?", true, None)).unwrap_err();
    assert_eq!(refused.code, "ask_already_open", "{refused}");

    let mut s = taken_over(true);
    let effects = must(&mut s, user(), Command::RequestClarification { interaction_id: "old".into(), reason: ClarificationReason::Unclear, text: None }).effects;
    assert!(effects.iter().any(|e| matches!(e, DomainEffect::NotifyAgent { agent_id, interaction_id: Some(card), .. } if agent_id.0 == "b" && card.0 == "old")),
        "the request reaches session b: {effects:?}");
    let refused = exec(&mut s, node("b"), toolchain_ask("new", "t", "Keep the current toolchain?", true, None)).unwrap_err();
    assert_eq!(refused.code, "clarification_pending", "{refused}");
}

// spec: task-ownership/card-owner/only-the-tasks-node [unit]
#[test]
fn only_the_node_of_the_cards_task_acts_on_a_nodes_card() {
    let mut s = taken_over(false);
    must(&mut s, orchestrator(), Command::PublishInformation {
        attachments: vec![], interaction_id: "theirs".into(), scope: Scope::Task { task_id: "t".into() }, recipient: Recipient::Agent { agent_id: "b".into() },
        body: "Which account the task uses".into(), card: CardSpec::new(CardKind::Know, "Which account?").content(ContentKind::Report, "The task's account"),
    });
    let attempts = [
        (node("c"), Command::Withdraw { interaction_id: "old".into() }, "old"),
        (node("c"), toolchain_ask("other", "t2", "Keep the current toolchain?", false, Some("old")), "old"),
        (node("b"), Command::Withdraw { interaction_id: "theirs".into() }, "theirs"),
        (orchestrator(), Command::Withdraw { interaction_id: "old".into() }, "old"),
    ];
    for (who, what, card) in attempts {
        let shown = format!("{who:?} {what:?}");
        assert_eq!(super::lifecycle_tests::refused_unchanged(&mut s, who, what), "forbidden", "{shown}");
        assert!(!s.interactions[&InteractionId::from(card)].withdrawn, "{card} stays open");
    }
}

// spec: task-ownership/card-owner/waits-on-the-orchestrator [unit]
#[test]
fn the_session_that_holds_the_task_now_waits_on_the_question_an_earlier_session_asked_the_orchestrator() {
    let rests_after = |blocking: bool| {
        let mut ask = toolchain_ask("old", "t", TOOLCHAIN, blocking, None);
        let Command::AskQuestion { recipient, .. } = &mut ask else { unreachable!() };
        *recipient = Recipient::Orchestrator;
        let mut s = continued_in_a_new_session(ask);
        let input = s.lifecycle_of(&"t".into()).unwrap().pending_inputs().first().expect("session b has an input to take").as_str().to_owned();
        must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation: 2, facts: vec![
            RuntimeObservation::ResourceAvailable, RuntimeObservation::TurnStarted { turn: "turn-b".into(), input },
        ] });
        must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 2, turn: "turn-b".into(), failure: None, failed: None });
        s
    };
    assert_eq!(rests_after(false).lifecycle_of(&"t".into()).unwrap().awaits(), None, "a question that blocks nothing holds nobody");

    let mut s = rests_after(true);
    let lifecycle = s.lifecycle_of(&"t".into()).unwrap();
    assert_eq!(lifecycle.awaits(), Some(&alondra_domain::Await::Orchestrator("old".into())), "the task waits on the question of session a");
    assert!(lifecycle.pending_inputs().is_empty(), "session b is told nothing");

    let answered = must(&mut s, orchestrator(), Command::AnswerQuestion { attachments: vec![], interaction_id: "old".into(), option_id: "yes".into(), inputs: BTreeMap::new() });
    let notified: Vec<&str> = answered.effects.iter().filter_map(|effect| match effect {
        DomainEffect::NotifyAgent { agent_id, interaction_id: Some(card), .. } if card.0 == "old" => Some(agent_id.0.as_str()),
        _ => None,
    }).collect();
    assert_eq!(notified, ["b"], "the answer goes to session b alone, once");
    must(&mut s, Actor::System, Command::TellNode { task_id: "t".into(), text: "Go back".into(), from_user: false, answers: Some("old".into()) });
    let lifecycle = s.lifecycle_of(&"t".into()).unwrap();
    assert_eq!(lifecycle.awaits(), None, "the answer ends the wait");
    assert_eq!(lifecycle.pending_inputs().len(), 1, "it is all session b has to take");
    assert_aggregate_rules(&s);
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

// spec: merged-delivery/merged-delivery/new-pr-after-merge-goes-back-to-work [unit]
#[test]
fn a_pull_request_registered_after_the_delivery_merged_takes_the_task_back_to_work() {
    let mut s = merged_delivery();
    register_second(&mut s);
    let t = the(&s, "t");
    assert_eq!((t.state, t.final_presentation), (TaskState::Running, None));
    let said = handed_back(&s);
    assert!(matches!(said.as_slice(), [Some(text)] if text.contains("Pull request example/repo#8 was registered after example/repo#7 was merged")), "{said:?}");
    assert_eq!(shown_deliveries(&s), Vec::<InteractionId>::new());
}

// spec: merged-delivery/merged-delivery/new-pr-after-merge-wakes [unit]
#[test]
fn a_node_that_stops_without_presenting_the_pull_request_it_registered_after_the_merge_is_woken() {
    let mut s = merged_delivery();
    register_second(&mut s);
    end_empty(&mut s, 1);
    assert!(wake_text(&s).contains(UNPRESENTED_SECOND), "{}", wake_text(&s));
    assert!(!s.interactions.values().any(is_stall_case), "no stall case is opened");
}

// spec: merged-delivery/merged-delivery/new-pr-after-merge-presented [unit]
#[test]
fn the_pull_request_registered_after_the_merge_once_presented_reaches_the_user() {
    let mut s = merged_delivery();
    register_second(&mut s);
    present_second(&mut s);
    assert_eq!(the(&s, "t").state, TaskState::ForYourReview);
    assert_eq!(shown_deliveries(&s), vec![InteractionId::from("second")]);
    let InteractionPayload::Delivery { targets, .. } = &s.interactions[&InteractionId::from("second")].payload else { panic!("a delivery") };
    assert_eq!(targets, &vec![DeliveryTarget::PullRequest { pr_id: SECOND_PR.into(), head: SECOND_HEAD.into() }]);
}

/// What Alondra read of `commit` in a project with specs, the engine listing `owed` on it.
fn legacy_reading(commit: &str, owed: Vec<ValidationItem>) -> Command {
    Command::RecordCommitReading { task_id: "t".into(), reading: CommitReading {
        commit: commit.into(), worktree: false, specs: true, owed, problems: vec![], since: None, changed: vec![],
        base: Some(BASE.into()), tip: Some(BASE.into()), pr_base: Some("main".into()), default_branch: Some("main".into()), spec_changes: vec![], uncovered: vec![], uncovered_count: 0, rejected: vec![], repository: None, merged: None, shared_ledger: None,
    } }
}
fn own_round(head: &str) -> Command {
    Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: head.into(), items: vec![item(LEGACY, ValidationKind::Adequate)], scope: vec![], unpassed: vec![] }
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

// spec: merged-delivery/merged-delivery/real-case-own-round-after-merge [unit]
#[test]
fn a_node_that_registered_a_pull_request_after_the_merge_and_left_its_own_round_open_is_told_to_finish_it() {
    let mut s = own_round_delivered(true);
    must(&mut s, Actor::System, Command::ObservePrState {
        pr_id: PR.into(), head: HEAD.into(), base: "main".into(), state: PrState::Merged, merged_head: Some(HEAD.into()),
    });
    register_second(&mut s);
    must(&mut s, Actor::System, legacy_reading(SECOND_HEAD, vec![item(LEGACY, ValidationKind::Adequate)]));
    must(&mut s, node("a"), own_round(SECOND_HEAD));
    assert_eq!(the(&s, "t").validation.open_round().map(|round| round.number), Some(2));
    end_empty(&mut s, 1);
    assert_eq!(the(&s, "t").state, TaskState::Running);
    assert!(wake_text(&s).contains("You validate round 2 of task t and have recorded no result: record each one with record_validation, then deliver or send the work back with end_validation."), "{}", wake_text(&s));
}

// spec: node-stall/stall/wake-names-own-missing-validation [unit]
#[test]
fn the_agent_of_a_task_without_stages_that_stopped_before_recording_its_own_round_is_told_to_record_it() {
    let mut s = approved();
    must(&mut s, node("a"), ready());
    end_empty(&mut s, 1);
    assert!(wake_text(&s).contains("You validate round 1 of task t and have recorded no result: record each one with record_validation, then deliver or send the work back with end_validation."), "{}", wake_text(&s));
    assert!(!s.interactions.values().any(is_stall_case), "no stall case is opened");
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

// spec: merged-delivery/merged-delivery/stuck-unpresented-pr-at-start [unit]
#[test]
fn a_task_an_older_version_left_in_review_with_an_unpresented_pull_request_is_set_right_at_start() {
    let mut s = as_0_3_90_left_it(delivered_and_resting(true));
    assert!(s.unseen_merged_reviews().contains(&"t".into()), "the daemon's start looks at it");
    daemon_starts(&mut s);
    assert_eq!(the(&s, "t").state, TaskState::Running);
    let said = handed_back(&s);
    assert!(matches!(said.as_slice(), [Some(text)] if text.contains(UNPRESENTED_SECOND)), "{said:?}");
    assert_eq!(s.lifecycle_of(&"t".into()).unwrap().pending_inputs().len(), 1, "the node is woken");
}

// spec: merged-delivery/merged-delivery/stuck-own-round-at-start [unit]
#[test]
fn a_task_an_older_version_left_in_review_with_its_own_round_open_is_set_right_at_start() {
    let mut s = own_round_delivered(false);
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-1".into(), failure: None, failed: None });
    let mut s = as_0_3_90_left_it(s);
    must(&mut s, Actor::System, legacy_reading(SECOND_HEAD, vec![item(LEGACY, ValidationKind::Adequate)]));
    must(&mut s, node("a"), own_round(SECOND_HEAD));
    assert_eq!((the(&s, "t").state, the(&s, "t").validation.open_round().map(|round| round.number)), (TaskState::ForYourReview, Some(2)));
    daemon_starts(&mut s);
    assert_eq!(the(&s, "t").state, TaskState::Running);
    let said = handed_back(&s);
    assert!(matches!(said.as_slice(), [Some(text)] if text.contains("You validate round 2 of task t and have recorded no result: record each one with record_validation, then deliver or send the work back with end_validation.")), "{said:?}");
}

// spec: merged-delivery/merged-delivery/two-starts-wake-once [unit]
#[test]
fn two_starts_in_a_row_wake_the_node_once() {
    let mut s = as_0_3_90_left_it(delivered_and_resting(true));
    daemon_starts(&mut s);
    daemon_starts(&mut s);
    assert_eq!(handed_back(&s).len(), 1);
    assert_eq!(s.lifecycle_of(&"t".into()).unwrap().pending_inputs().len(), 1, "exactly one wake is queued");
}

// spec: merged-delivery/merged-delivery/woken-at-start-stops-again [unit]
#[test]
fn a_node_woken_at_start_that_stops_again_is_handled_like_any_other_stop() {
    let mut s = as_0_3_90_left_it(delivered_and_resting(true));
    daemon_starts(&mut s);
    end_empty(&mut s, 1);
    assert!(wake_text(&s).contains(UNPRESENTED_SECOND), "{}", wake_text(&s));
    assert_eq!(s.lifecycle_of(&"t".into()).unwrap().empty_turns(), 1, "the stop counts toward the limit");
    assert_eq!(the(&s, "t").state, TaskState::Running);
}

// spec: merged-delivery/merged-delivery/merged-delivery-at-start-untouched [unit]
#[test]
fn a_task_in_review_whose_delivery_card_the_inbox_shows_is_not_touched_at_start() {
    let mut s = delivered_and_resting(false);
    assert_eq!(shown_deliveries(&s), vec![InteractionId::from("final")]);
    let journal = s.lifecycle_journal[&TaskId::from("t")].len();
    daemon_starts(&mut s);
    assert_eq!(the(&s, "t").state, TaskState::ForYourReview);
    assert_eq!(s.lifecycle_journal[&TaskId::from("t")].len(), journal, "its node gets no wake");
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

// spec: merged-delivery/merged-delivery/what-merged-work-lacks-goes-to-an-implementer-without-a-card [unit]
#[test]
fn a_validator_that_finds_merged_work_lacks_something_sends_it_to_a_new_implementer_without_a_card() {
    let mut s = validated_and_merged();
    let cards = s.interactions.len();

    must(&mut s, node("c"), end_with(UNTESTED));

    let t = the(&s, "t");
    assert_eq!((t.state, t.final_presentation.clone()), (TaskState::Running, None));
    let round = t.validation.current().unwrap();
    assert_eq!((round.state, round.findings.as_deref()), (RoundState::Blocked, Some(UNTESTED)));
    let owed = t.stages.handover.clone().expect("a new implementer takes it");
    assert_eq!((owed.to, owed.cause), (ExecutionRole::Implementer, HandoverCause::ValidationBlocked { round: 1 }));
    assert_eq!((s.interactions.len(), waiting_for_the_user(&s), t.validation.exhausted.clone()), (cards, Vec::<String>::new(), None), "no card asks the user");
    let said = handed_back(&s);
    assert!(matches!(said.as_slice(), [Some(text)] if text.starts_with(&stage_input(ExecutionRole::Implementer)) && text.contains("«Prove the last point»")), "{said:?}");
    assert_eq!(t.wrap_up.post_merge_work, None);
    assert_aggregate_rules(&s);
    assert_eq!(exec(&mut s, node("c"), end_with(UNTESTED)).unwrap_err().code, "no_validation", "it is handed over once");
    next_stage(&mut s, "i", 4);
    assert_eq!(the(&s, "t").stages.role(), Some(ExecutionRole::Implementer));
}

// spec: merged-delivery/merged-delivery/what-merged-work-lacks-goes-to-an-implementer-without-a-card [unit]
#[test]
fn the_new_implementer_takes_merged_work_to_another_pull_request_that_is_validated_again() {
    let mut s = validated_and_merged();
    must(&mut s, node("c"), end_with(UNTESTED));
    next_stage(&mut s, "i", 4);
    registers(&mut s, "i", 2, C2);

    must(&mut s, node("i"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: C2.into(), items: round_items(), scope: vec![], unpassed: vec![] });

    let t = the(&s, "t");
    assert_eq!(t.validation.current().map(|round| (round.number, round.state)), Some((2, RoundState::Requested)));
    assert_eq!(t.stages.handover.map(|owed| owed.to), Some(ExecutionRole::Validator));
}

// spec: merged-delivery/merged-delivery/a-check-that-fails-after-the-merge-is-recorded-and-goes-with-the-findings [unit]
#[test]
fn a_check_found_not_met_after_the_merge_is_recorded_holds_a_new_result_and_goes_back() {
    let mut s = validated_and_merged();
    let mut failed = judged(UNIT, ValidationKind::Suite, ValidationVerdict::Unmet);
    if let Command::RecordValidation { inputs, head, .. } = &mut failed { (*inputs, *head) = ("sha256:on-main".into(), Some(C2.into())); }

    must(&mut s, node("c"), failed);

    let t = the(&s, "t");
    assert_eq!(t.validation.record(UNIT, ValidationKind::Suite, "sha256:on-main").map(|record| record.verdict), Some(ValidationVerdict::Unmet));
    assert!(matches!(s.delivery_check(&"t".into(), &[DeliveryTarget::PullRequest { pr_id: "pr".into(), head: C1.into() }]), DeliveryCheck::Unmet(items) if items == [format!("{UNIT} (suite)")]));
    must(&mut s, node("c"), end_with(UNTESTED));
    let t = the(&s, "t");
    assert_eq!(t.validation.current().unwrap().state, RoundState::Failed);
    assert_eq!(t.stages.handover.map(|owed| (owed.to, owed.cause)), Some((ExecutionRole::Implementer, HandoverCause::ValidationFailed { round: 1 })));
    assert_eq!((t.state, waiting_for_the_user(&s)), (TaskState::Running, vec![]));
    assert_aggregate_rules(&s);
}

// spec: merged-delivery/merged-delivery/a-check-that-fails-after-the-merge-is-recorded-and-goes-with-the-findings [unit]
#[test]
fn a_check_the_delivered_round_never_listed_is_listed_once_found_not_met_after_the_merge() {
    let mut s = validated_and_merged();
    must(&mut s, node("c"), judged("billing/slow", ValidationKind::Suite, ValidationVerdict::Unmet));
    let round = the(&s, "t").validation.current().unwrap().clone();
    assert!(round.items.iter().any(|item| item.subject == "billing/slow" && item.state == ValidationState::Unmet), "{:?}", round.items);
}

// spec: merged-delivery/merged-delivery/what-merged-work-lacks-goes-to-an-implementer-without-a-card [unit]
#[test]
fn a_round_open_when_someone_merged_its_pull_request_ends_with_an_implementer_and_no_card() {
    let mut s = staged_validating();
    merge_first(&mut s);
    s.tasks.get_mut(&TaskId::from("t")).unwrap().validation.failed = crate::validation::MAX_VALIDATION_ROUNDS;
    must(&mut s, node("c"), judged(UNIT, ValidationKind::Suite, ValidationVerdict::Unmet));
    must(&mut s, node("c"), end_with(UNTESTED));
    let t = the(&s, "t");
    assert_eq!(t.stages.handover.map(|owed| owed.to), Some(ExecutionRole::Implementer));
    assert_eq!((t.validation.exhausted, waiting_for_the_user(&s)), (None, vec![]));
}

// spec: merged-delivery/merged-delivery/what-merged-work-lacks-goes-to-an-implementer-without-a-card [unit]
#[test]
fn a_delivered_round_whose_pull_request_is_still_open_cannot_be_ended() {
    let mut s = staged_validating();
    meet_all(&mut s, "c");
    must(&mut s, Actor::System, pr_reading(C1, vec![], vec![]));
    must(&mut s, node("c"), present_pr("result-1", C1));
    assert_eq!(exec(&mut s, node("c"), end_with(UNTESTED)).unwrap_err().code, "no_validation");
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

        // spec: merged-delivery/merged-delivery/in-review-has-a-card-the-inbox-shows [unit]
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

        // spec: merged-delivery/merged-delivery/merged-delivery-has-a-way-out [unit]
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
