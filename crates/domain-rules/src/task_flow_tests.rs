//! The task flow, the rules suite of the component `task-flow`: a task without stages proposes and
//! validates its own specs, a task that continues another takes over its work, and what the
//! component's rules may reach.
use super::lifecycle_tests::{assert_aggregate_rules, exec, last, must, node, sdk_turn, task, user, world};
use super::spec_tests::{admit, answer, begin, implementing, told, PARTIAL_PATH};
use super::specs_tests::{changes, Mem, REFUNDS, REFUNDS_PATH, SETTINGS};
use super::*;
use crate::spec_card::AMENDMENT_PREFIX;
use crate::specs;
use std::collections::{BTreeMap, BTreeSet};

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const BASE: &str = "1111111111111111111111111111111111111111";
const PR: &str = "github.com/example/repo#7";
const WORKTREE: &str = "/repo/.claude/worktrees/t";
const FULL: &str = "billing.refunds/full";

fn orchestrator() -> Actor {
    Actor::Orchestrator { generation: 0 }
}
fn the(s: &DomainState, id: &str) -> Task {
    s.tasks[&TaskId::from(id)].clone()
}

// ---- A task without stages proposes and validates its own specs ----

/// What the agent writes of refunds: a full refund now pays 40 EUR.
fn refunds() -> String {
    REFUNDS.replace("receives 30 EUR", "receives 40 EUR")
}
/// Task `t` without stages, its first agent `a` at work.
fn unstaged() -> DomainState {
    let mut s = world();
    task(&mut s, "t", None);
    must(&mut s, Actor::System, Command::RecordTaskStages { task_id: "t".into(), staged: false, reason: "Simple work".into(), selections: BTreeMap::new() });
    admit(&mut s, "a", 1);
    s
}
fn proposal(text: &str) -> Command {
    let entries = [(REFUNDS_PATH, Some(text))];
    let check = specs::check(&Mem::project(), &changes(&entries), &specs::NoImages);
    Command::ProposeSpecs { task_id: "t".into(), level: SpecLevel::Light, files: vec![SpecFile::of(REFUNDS_PATH.into(), Some(text.into()))], check }
}
fn plan_card() -> Command {
    let body = "# Refunds pay 40 EUR\n\n- [ ] Pay 40 EUR on a full refund (billing.refunds/full)\n";
    let card = CardSpec::new(CardKind::Review, "Review the plan").content(ContentKind::Plan, body);
    Command::RecordDecisionRequest { task_id: "t".into(), generation: 1, epoch: 7, hold: Hold::Plan, tool: Some("plan".into()), input: serde_json::json!({}), mcp_server: None,
        prompt: DecisionPrompt::Card { body: body.into(), options: Hold::Plan.options_offering(false), card } }
}
fn plan_id() -> InteractionId {
    decision_card_id(&"t".into(), 1, 7)
}
/// `unstaged`, whose agent proposed the refunds it wrote and presented its plan.
fn proposed() -> DomainState {
    let mut s = unstaged();
    must(&mut s, node("a"), proposal(&refunds()));
    must(&mut s, Actor::System, plan_card());
    s
}
/// `proposed`, with the plan approved and its specs written into the worktree.
fn approved() -> DomainState {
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
    Command::ReadyForValidation { task_id: "t".into(), head: HEAD.into(), items: vec![item(FULL, ValidationKind::Adequate)], scope: vec![] }
}
fn record(verdict: ValidationVerdict) -> Command {
    Command::RecordValidation {
        task_id: "t".into(), subject: FULL.into(), check: ValidationKind::Adequate, verdict,
        reasoning: Some("The test asserts the refunded amount".into()), nearest_wrong: Some("Refunding 30 EUR".into()),
        output: None, evidence: vec![], inputs: format!("sha256:{FULL}-adequate"), listed: None,
    }
}
/// What Alondra read of the worktree's commit before a delivery, with what the engine lists there.
fn reading(owed: Vec<ValidationItem>) -> Command {
    Command::RecordCommitReading { task_id: "t".into(), reading: CommitReading {
        commit: HEAD.into(), worktree: true, specs: true, owed, problems: vec![], ledger: vec![], stray: vec![], since: None, changed: vec![],
        base: Some(BASE.into()), tip: None, pr_base: None, default_branch: Some("main".into()), spec_changes: vec![], uncovered: vec![], uncovered_count: 0,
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

// spec: task-flow.specs-without-stages/told-at-start
#[test]
fn the_agent_of_a_task_without_stages_in_a_project_with_specs_is_told_the_rule_when_it_starts() {
    let mission = "Make full refunds pay 40 EUR";
    let input = unstaged_mission(mission, false, true, Some(SETTINGS.as_bytes()));
    assert!(input.starts_with(mission), "{input}");
    let section = input.split_once("## Specs in this project").map(|(_, section)| section).expect("the section is in the first input");
    for tool in ["propose_specs", "ready_for_validation", "record_validation"] {
        assert!(section.contains(tool), "the section names {tool}: {section}");
    }
    assert_eq!(unstaged_mission(mission, false, false, Some(SETTINGS.as_bytes())), mission, "only the first agent is told: a later one resumes its context");
    assert_eq!(unstaged_mission(mission, true, true, Some(SETTINGS.as_bytes())), mission, "a task in stages is told as its author instead");
}

// spec: task-flow.specs-without-stages/nothing-added-without-specs
#[test]
fn a_project_without_specs_adds_nothing_to_the_mission() {
    let off = "format = 1\n\n[specs]\nenabled = false\n";
    for settings in [Some(off.as_bytes()), None] {
        assert_eq!(unstaged_mission("Make full refunds pay 40 EUR", false, true, settings), "Make full refunds pay 40 EUR");
    }
}

// spec: task-flow.specs-without-stages/proposes-without-stages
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

// spec: task-flow.specs-without-stages/refusal-names-the-way-out
#[test]
fn the_refusal_of_a_task_without_stages_tells_it_to_propose_the_file_and_present_a_plan() {
    let s = unstaged();
    let check = DeliveryCheck::SpecsDiffer { unapproved: vec![REFUNDS_PATH.into()], other: vec![] };
    let refused = check.refusal_to(Deliverer::of(&s.tasks[&TaskId::from("t")])).expect("refused");
    assert_eq!(refused.code, "specs_differ");
    for wanted in [REFUNDS_PATH, "propose_specs", "present a plan"] {
        assert!(refused.message.contains(wanted), "the refusal says «{wanted}»: {}", refused.message);
    }
    assert_eq!(specs_differ_text(&[REFUNDS_PATH.into()], &[], false), refused.message.trim_end(), "the daemon's refusal says the same");
    let staged = check.refusal(Some(ExecutionRole::Implementer)).unwrap();
    assert!(!staged.message.contains("propose_specs"), "an implementer asks for a change instead: {}", staged.message);
}

// spec: task-flow.specs-without-stages/proposes-what-it-wrote
#[test]
fn specs_a_task_without_stages_already_wrote_are_approved_in_the_same_task() {
    let mut s = unstaged();
    let tasks = s.tasks.len();
    let refused = DeliveryCheck::SpecsDiffer { unapproved: vec![REFUNDS_PATH.into()], other: vec![] }.refusal_to(Deliverer::of(&the(&s, "t"))).unwrap();
    assert_eq!(refused.code, "specs_differ");
    must(&mut s, node("a"), proposal(&refunds()));
    must(&mut s, Actor::System, plan_card());
    answer(&mut s, plan_id(), Hold::APPROVE, None).unwrap();
    let approved = the(&s, "t").specs.approved.expect("approved");
    assert_eq!(crate::specs_tests::text(&approved.files, REFUNDS_PATH), Some(refunds().as_str()));
    assert_eq!((the(&s, "t").agent_id, runs(&s), s.tasks.len()), (Some("a".into()), 1, tasks), "the same agent goes on and no task was created");
}

// spec: task-flow.specs-without-stages/same-agent-goes-on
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

// spec: task-flow.specs-without-stages/validates-itself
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

// spec: task-flow.specs-without-stages/unmet-comes-back-to-itself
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

// spec: task-flow.specs-without-stages/delivery-waits-for-validation
#[test]
fn the_delivery_of_a_task_without_stages_waits_for_its_own_validation() {
    let mut s = approved();
    must(&mut s, Actor::System, reading(vec![item(FULL, ValidationKind::Adequate)]));
    let refused = exec(&mut s, node("a"), present("result-1")).unwrap_err();
    assert_eq!(refused.code, "validation_required");
    assert!(refused.message.contains("ready_for_validation") && refused.message.contains("yourself"), "{}", refused.message);
    assert_eq!(the(&s, "t").final_presentation, None);
}

// spec: task-flow.specs-without-stages/no-specs-delivered-as-before
#[test]
fn a_task_without_stages_and_without_approved_specs_delivers_as_before() {
    let mut s = unstaged();
    must(&mut s, Actor::System, reading(vec![]));
    must(&mut s, node("a"), present("result-1"));
    assert_eq!(the(&s, "t").final_presentation, Some("result-1".into()));
    assert!(the(&s, "t").validation.rounds.is_empty(), "no validation round");
}

// spec: task-flow.specs-without-stages/change-drafted-by-itself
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
    must(&mut s, node("a"), Command::ProposeAmendment { task_id: "t".into(), amendment_id: "a1".into(), files: vec![SpecFile::of(REFUNDS_PATH.into(), Some(text.as_str().into()))], check });
    let card = InteractionId(format!("{AMENDMENT_PREFIX}t-a1"));
    assert!(s.interactions.get(&card).is_some_and(|card| s.open(card)), "the user decides it on the change's card");
    assert_eq!((the(&s, "t").stages.handover, runs(&s)), (None, 1));
}

// spec: task-flow.specs-without-stages/old-tasks-still-read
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

// ---- A task that continues another takes over its work ----

/// Task `t`, at work in its worktree on branch `worktree-t`, with its open pull request #7.
fn with_pr() -> DomainState {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    must(&mut s, Actor::System, Command::RecordTaskWorktree { task_id: "t".into(), path: WORKTREE.into(), origin: WorktreeOrigin::Task, branch: Some("worktree-t".into()) });
    must(&mut s, node("a"), Command::RegisterPr {
        task_id: "t".into(), pr_id: PR.into(), host: "github.com".into(), repository: "example/repo".into(), number: 7,
        head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash],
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

// spec: task-flow.continuation/takes-open-prs
#[test]
fn a_continuation_takes_the_open_pull_requests_of_its_original_with_their_history() {
    let s = continued();
    assert_eq!(owner(&s), TaskId::from("t2"));
    assert_eq!(the(&s, "t2").pr_id, Some(PR.into()));
    assert_eq!(the(&s, "t").pr_id, None);
    let inherited = &the(&s, "t2").worktrees[WORKTREE];
    assert_eq!((inherited.origin, inherited.branch.as_deref()), (WorktreeOrigin::Inherited, Some("worktree-t")));
    assert_eq!(s.pr_task_history[&PrId::from(PR)], BTreeSet::from([TaskId::from("t"), TaskId::from("t2")]));
}

// spec: task-flow.continuation/refused-moves-nothing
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

// spec: task-flow.continuation/delivery-open-is-settled-first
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

// spec: task-flow.continuation/cancel-by-orchestrator
#[test]
fn the_orchestrator_cancels_the_original_and_no_card_is_raised() {
    let mut s = continued();
    let outcome = cancel(&mut s, orchestrator());
    assert_eq!(the(&s, "t").state, TaskState::Cancelled);
    assert!(outcome.created_ids.is_empty(), "no card is raised: {:?}", outcome.created_ids);
    assert_eq!((owner(&s), s.pull_requests[&PrId::from(PR)].state), (TaskId::from("t2"), PrState::Open));
}

// spec: task-flow.continuation/cancel-by-user
#[test]
fn the_user_cancels_the_original_and_its_pull_request_stays_open_with_the_continuation() {
    let mut s = continued();
    cancel(&mut s, user());
    assert_eq!(the(&s, "t").state, TaskState::Cancelled);
    assert_eq!((owner(&s), s.pull_requests[&PrId::from(PR)].state), (TaskId::from("t2"), PrState::Open));
    assert!(s.tasks.values().all(|task| !matches!(task.open_pr, Some(OpenPrPending::Close { .. }))), "nothing asks to close it on GitHub");
}

// spec: task-flow.continuation/never-starts-again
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

// spec: task-flow.continuation/running-original-cannot-take-it-back
#[test]
fn a_running_original_cannot_register_the_pull_request_again() {
    let mut s = continued();
    let refused = exec(&mut s, node("a"), Command::RegisterPr {
        task_id: "t".into(), pr_id: PR.into(), host: "github.com".into(), repository: "example/repo".into(), number: 7,
        head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash],
    }).unwrap_err();
    assert_eq!(refused.code, "pr_owned_by_other_task");
    assert_eq!(owner(&s), TaskId::from("t2"));
}

// spec: task-flow.continuation/sweep-sees-the-continuation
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

// spec: task-flow.continuation/older-continuation-moves-on-cancel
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
/// of its own, and the commit of its worktree, where the engine lists nothing, holding the ledger
/// entry `billing/unit` `verdict` at `fingerprint`.
fn continuing(s: &mut DomainState, continues: Option<&str>, verdict: ValidationVerdict, fingerprint: &str) {
    s.tasks.get_mut(&TaskId::from("t")).unwrap().continues = continues.map(TaskId::from);
    assert!(the(s, "t").validation.records.is_empty() && the(s, "t").gated());
    let ledger = vec![LedgerEntry { subject: UNIT.into(), kind: ValidationKind::Suite, inputs: fingerprint.into(), verdict }];
    let Command::RecordCommitReading { task_id, mut reading } = reading(vec![]) else { unreachable!() };
    reading.ledger = ledger;
    must(s, Actor::System, Command::RecordCommitReading { task_id, reading });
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
fn refused_unrecorded(s: &mut DomainState) {
    let refused = exec(s, node("a"), present_done("result-1")).unwrap_err();
    assert_eq!(refused.code, "ledger_unrecorded");
    assert!(refused.message.contains("billing/unit (suite)"), "{}", refused.message);
    assert_eq!(the(s, "t").final_presentation, None, "no delivery is recorded");
}

// spec: task-flow.continuation/validated-work-is-delivered
#[test]
fn work_the_original_validated_is_delivered_by_the_task_that_continues_it() {
    let mut s = approved();
    validated_task(&mut s, "t-a", None);
    continuing(&mut s, Some("t-a"), ValidationVerdict::Met, "sha256:unit");
    let ledger = the(&s, "t").validation.readings.last().unwrap().ledger.clone();
    assert_eq!(ledger.len(), 1, "the commit's ledger holds the entry the original recorded");
    let items = s.to_validate(&"t".into(), vec![], &ledger);
    assert!(items.is_empty(), "the entry the original recorded counts for the task that continues it: {items:?}");
    let ready = Command::ReadyForValidation { task_id: "t".into(), head: HEAD.into(), items, scope: vec![] };
    assert_eq!(exec(&mut s, node("a"), ready).unwrap_err().code, "nothing_to_validate");
    must(&mut s, node("a"), present_done("result-1"));
    delivered(&s);
}

// spec: task-flow.continuation/whole-chain-counts
#[test]
fn validations_count_along_the_whole_chain_of_continuations() {
    let mut s = approved();
    validated_task(&mut s, "t-a", None);
    validated_task(&mut s, "t-b", Some("t-a"));
    s.tasks.get_mut(&TaskId::from("t-b")).unwrap().validation.records.clear();
    continuing(&mut s, Some("t-b"), ValidationVerdict::Met, "sha256:unit");
    must(&mut s, node("a"), present_done("result-1"));
    delivered(&s);
}

#[test]
fn a_cycle_of_continuations_in_stored_data_ends_the_search() {
    let mut s = approved();
    validated_task(&mut s, "t-b", Some("t"));
    s.tasks.get_mut(&TaskId::from("t-b")).unwrap().validation.records.clear();
    continuing(&mut s, Some("t-b"), ValidationVerdict::Met, "sha256:unit");
    refused_unrecorded(&mut s);
}

// spec: task-flow.continuation/carried-entry-must-match
#[test]
fn a_ledger_entry_that_differs_from_what_the_original_recorded_is_refused() {
    for (verdict, fingerprint) in [(ValidationVerdict::Unmet, "sha256:unit"), (ValidationVerdict::Met, "sha256:other")] {
        let mut s = approved();
        validated_task(&mut s, "t-a", None);
        continuing(&mut s, Some("t-a"), verdict, fingerprint);
        refused_unrecorded(&mut s);
    }
}

// spec: task-flow.continuation/unrelated-records-do-not-count
#[test]
fn records_of_a_task_it_does_not_continue_do_not_count() {
    let mut s = approved();
    validated_task(&mut s, "t-x", None);
    continuing(&mut s, None, ValidationVerdict::Met, "sha256:unit");
    refused_unrecorded(&mut s);
}

// spec: task-flow.continuation/stored-continuation-delivers
#[test]
fn a_continuation_stored_by_version_0_3_72_delivers_what_its_original_validated() {
    let mut s = approved();
    validated_task(&mut s, "t-a", None);
    continuing(&mut s, Some("t-a"), ValidationVerdict::Met, "sha256:unit");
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
        output: (kind == ValidationKind::Suite).then(|| "test result: ok. 12 passed".into()), evidence: vec![],
        inputs: format!("sha256:{subject}-{}", kind.as_str()), listed: None,
    }
}
/// The change of role the task owes runs: its execution ends and `agent` takes over.
fn next_stage(s: &mut DomainState, agent: &str, generation: u64) {
    begin(s, &format!("stage-{generation}")).unwrap();
    must(s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: generation - 1, resumes: false, ended_work: vec![], by_alondra: true });
    admit(s, agent, generation);
}
/// A task in stages whose implementer `b` handed over commit `C1` of its pull request, and whose
/// validator `c` works on round 1.
fn staged_validating() -> DomainState {
    let mut s = implementing();
    must(&mut s, node("b"), Command::RegisterPr { task_id: "t".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "owner/repo".into(),
        number: 1, head: C1.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash] });
    must(&mut s, node("b"), Command::ReadyForValidation { task_id: "t".into(), head: C1.into(), items: round_items(), scope: vec![] });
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
/// What Alondra read of `commit` of the pull request, whose ledger holds every validation of
/// round 1 met, with `changed` since `C1`.
fn pr_reading(commit: &str, owed: Vec<ValidationItem>, changed: Vec<String>) -> Command {
    let ledger = round_items().into_iter().map(|item| LedgerEntry { subject: item.subject, kind: item.kind, inputs: item.inputs, verdict: ValidationVerdict::Met }).collect();
    Command::RecordCommitReading { task_id: "t".into(), reading: CommitReading {
        commit: commit.into(), worktree: false, specs: true, owed, problems: vec![], ledger, stray: vec![], since: Some(C1.into()), changed,
        base: Some(BASE.into()), tip: Some(BASE.into()), pr_base: Some("main".into()), default_branch: Some("main".into()), spec_changes: vec![], uncovered: vec![], uncovered_count: 0,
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

// spec: task-flow.blocked-delivery/met-round-hands-back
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

// spec: task-flow.blocked-delivery/answer-twice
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

// spec: task-flow.blocked-delivery/delivers-without-new-validator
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

// spec: task-flow.blocked-delivery/validates-only-what-changed
#[test]
fn after_the_update_only_what_the_spec_engine_lists_is_validated_again() {
    let mut s = staged_validating();
    block(&mut s, "c");
    next_stage(&mut s, "i", 4);
    let changed = ValidationItem { inputs: "sha256:unit-after-c2".into(), ..item(UNIT, ValidationKind::Suite) };
    let entry = |listed: ValidationItem| LedgerEntry { subject: listed.subject, kind: listed.kind, inputs: listed.inputs, verdict: ValidationVerdict::Met };
    let ledger: Vec<LedgerEntry> = round_items().into_iter().map(entry).collect();
    let items = s.to_validate(&"t".into(), vec![changed.clone()], &ledger);
    assert_eq!(items, [changed.clone()], "round 1's records keep billing.partial/part out, and billing/unit is listed at its new fingerprint only");
    must(&mut s, node("i"), Command::ReadyForValidation { task_id: "t".into(), head: C2.into(), items, scope: vec![] });
    let task = the(&s, "t");
    let round = task.validation.current().unwrap();
    assert_eq!((round.number, round.head.as_str()), (2, C2));
    assert_eq!(round.items.iter().map(|item| (item.subject.as_str(), item.kind, item.inputs.as_str())).collect::<Vec<_>>(), [(UNIT, ValidationKind::Suite, changed.inputs.as_str())]);
    let handover = task.stages.handover.expect("a validator takes it");
    assert_eq!((handover.to, handover.cause), (ExecutionRole::Validator, HandoverCause::ReadyForValidation { round: 2 }));
}

// spec: task-flow.blocked-delivery/blocked-not-counted
#[test]
fn blocked_rounds_do_not_count_toward_the_limit_of_failed_rounds() {
    let mut s = staged_validating();
    block(&mut s, "c");
    let mut generation = 3;
    for round in 2..=4u32 {
        generation += 1;
        next_stage(&mut s, &format!("i{round}"), generation);
        must(&mut s, node(&format!("i{round}")), Command::ReadyForValidation { task_id: "t".into(), head: C1.into(), items: round_items(), scope: vec![] });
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

// spec: task-flow.blocked-delivery/without-stages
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

// spec: task-flow.blocked-delivery/open-round-refusal-names-the-exit
#[test]
fn the_agent_of_a_task_without_stages_that_changed_its_work_during_its_round_is_told_the_way_out() {
    let mut s = approved();
    must(&mut s, node("a"), ready());
    must(&mut s, node("a"), record(ValidationVerdict::Met));
    let fixed = Command::ReadyForValidation { task_id: "t".into(), head: C2.into(), items: vec![item(FULL, ValidationKind::Adequate)], scope: vec![] };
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

// spec: task-flow.blocked-delivery/lists-unrecorded-ledger-entries
#[test]
fn asking_for_validation_lists_the_ledger_entries_no_validator_recorded_as_the_delivery_refuses_them() {
    let mut s = approved();
    let full = item(FULL, ValidationKind::Adequate);
    let unit_c1 = ValidationItem { subject: UNIT.into(), kind: ValidationKind::Suite, inputs: "sha256:unit-c1".into() };
    must(&mut s, node("a"), Command::ReadyForValidation { task_id: "t".into(), head: HEAD.into(), items: vec![full.clone(), unit_c1.clone()], scope: vec![] });
    must(&mut s, node("a"), record(ValidationVerdict::Met));
    must(&mut s, node("a"), Command::RecordValidation {
        task_id: "t".into(), subject: UNIT.into(), check: ValidationKind::Suite, verdict: ValidationVerdict::Met, reasoning: None, nearest_wrong: None,
        output: Some("test result: ok".into()), evidence: vec![], inputs: unit_c1.inputs.clone(), listed: None,
    });
    must(&mut s, node("a"), Command::EndValidation { task_id: "t".into(), findings: "The build is broken on this commit".into() });
    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Blocked);
    let entry = |subject: &str, kind, inputs: &str| LedgerEntry { subject: subject.into(), kind, inputs: inputs.into(), verdict: ValidationVerdict::Met };
    let ledger = vec![entry(FULL, ValidationKind::Adequate, &full.inputs), entry(UNIT, ValidationKind::Suite, "sha256:unit-c2")];
    let unit = ValidationItem { subject: UNIT.into(), kind: ValidationKind::Suite, inputs: "sha256:unit-c2".into() };
    let listed = s.to_validate(&"t".into(), vec![], &ledger);
    assert_eq!(listed, [unit.clone()], "with nothing the engine lists, only the entry no validator recorded at its fingerprint is listed: the record at c1 does not count");
    let changed = ValidationItem { inputs: "sha256:unit-c3".into(), ..unit.clone() };
    assert_eq!(s.to_validate(&"t".into(), vec![changed.clone()], &ledger), [changed], "what the engine lists keeps its current fingerprint, without the stale entry");
    let Command::RecordCommitReading { reading: mut read, .. } = reading(vec![]) else { unreachable!() };
    read.ledger = ledger;
    must(&mut s, Actor::System, Command::RecordCommitReading { task_id: "t".into(), reading: read });
    let Err(refused) = exec(&mut s, node("a"), present("result-1")) else { panic!("the delivery refuses the unrecorded entry") };
    assert_eq!(refused.code, "ledger_unrecorded");
    assert_eq!(s.delivery_check(&"t".into(), &[DeliveryTarget::Text { text: "Done".into() }]).to_validate(), Some((HEAD.to_owned(), vec![unit.clone()])),
        "the delivery needs exactly what asking for validation lists");
    must(&mut s, node("a"), Command::ReadyForValidation { task_id: "t".into(), head: C2.into(), items: listed, scope: vec![] });
    let round = the(&s, "t").validation.current().cloned().unwrap();
    assert_eq!((round.number, round.head.as_str()), (2, C2));
    assert_eq!(round.items.iter().map(|item| (item.subject.as_str(), item.kind, item.inputs.as_str())).collect::<Vec<_>>(), [(UNIT, ValidationKind::Suite, "sha256:unit-c2")]);
}

// spec: task-flow.blocked-delivery/round-and-delivery-agree
#[test]
fn recording_the_unrecorded_entry_a_round_lists_lets_its_delivery_through() {
    let mut s = approved();
    let unit = ValidationItem { subject: UNIT.into(), kind: ValidationKind::Suite, inputs: "sha256:unit-c2".into() };
    let full = item(FULL, ValidationKind::Adequate);
    must(&mut s, node("a"), Command::ReadyForValidation { task_id: "t".into(), head: HEAD.into(), items: vec![full.clone(), unit.clone()], scope: vec![] });
    must(&mut s, node("a"), Command::RecordValidation {
        task_id: "t".into(), subject: UNIT.into(), check: ValidationKind::Suite, verdict: ValidationVerdict::Met, reasoning: None, nearest_wrong: None,
        output: None, evidence: vec![], inputs: unit.inputs.clone(), listed: Some(vec![full.clone(), unit.clone()]),
    });
    let mut judged = record(ValidationVerdict::Met);
    if let Command::RecordValidation { listed, .. } = &mut judged {
        *listed = Some(vec![full.clone()]);
    }
    must(&mut s, node("a"), judged);
    let items: Vec<(String, ValidationState)> = the(&s, "t").validation.current().unwrap().items.iter().map(|item| (item.subject.clone(), item.state)).collect();
    assert_eq!(items, [(FULL.to_owned(), ValidationState::Met)], "the entry a record now backs leaves what the round lists");
    let Command::RecordCommitReading { reading: mut read, .. } = reading(vec![]) else { unreachable!() };
    read.ledger = vec![LedgerEntry { subject: UNIT.into(), kind: ValidationKind::Suite, inputs: unit.inputs.clone(), verdict: ValidationVerdict::Met }];
    read.since = Some(HEAD.into());
    must(&mut s, Actor::System, Command::RecordCommitReading { task_id: "t".into(), reading: read });
    let mut delivery = present("result-1");
    if let Command::PresentResult { checklist, .. } = &mut delivery {
        *checklist = vec![ChecklistMark { item: "1".into(), evidence: vec![Evidence { kind: EvidenceKind::Scenario, value: FULL.into(), detail: None }] }];
    }
    must(&mut s, node("a"), delivery);
    assert_eq!(the(&s, "t").final_presentation, Some("result-1".into()), "the delivery is accepted with the ledger as it was");
}

// spec: task-flow.blocked-delivery/unrecorded-refusal-names-the-exit
#[test]
fn the_refusal_of_an_unrecorded_ledger_entry_without_an_open_round_names_ready_for_validation() {
    let mut s = approved();
    must(&mut s, node("a"), ready());
    must(&mut s, node("a"), record(ValidationVerdict::Met));
    must(&mut s, node("a"), Command::EndValidation { task_id: "t".into(), findings: "The build is broken on this commit".into() });
    let unit = LedgerEntry { subject: UNIT.into(), kind: ValidationKind::Suite, inputs: "sha256:unit-c2".into(), verdict: ValidationVerdict::Met };
    let Command::RecordCommitReading { reading: mut read, .. } = reading(vec![]) else { unreachable!() };
    read.ledger = vec![unit];
    must(&mut s, Actor::System, Command::RecordCommitReading { task_id: "t".into(), reading: read });
    let refused = exec(&mut s, node("a"), present("result-1")).unwrap_err();
    assert_eq!(refused.code, "ledger_unrecorded");
    for wanted in ["billing/unit (suite)", "Call ready_for_validation: it lists these entries", "without removing it from the ledger"] {
        assert!(refused.message.contains(wanted), "the refusal says «{wanted}»: {}", refused.message);
    }
    assert!(!refused.message.contains("remove those entries"), "{}", refused.message);
}

// spec: task-flow.blocked-delivery/conflict-refusal-names-the-exit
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

// spec: task-flow.blocked-delivery/changed-refusal-names-the-exit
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

// ---- What the rules may reach ----

const BOUNDARY: &str = include_str!("../../../specs/task-flow/boundary.toml");
/// Each file the component owns, by its path in the repository.
const OWNED: [(&str, &str); 13] = [
    ("crates/domain-rules/src/rules/pr_identity.rs", include_str!("rules/pr_identity.rs")),
    ("crates/domain-model/src/specs.rs", include_str!("../../domain-model/src/specs.rs")),
    ("crates/domain-rules/src/rules/spec_rules.rs", include_str!("rules/spec_rules.rs")),
    ("crates/domain-rules/src/rules/validation_rules.rs", include_str!("rules/validation_rules.rs")),
    ("crates/domain-rules/src/rules/continuation_rules.rs", include_str!("rules/continuation_rules.rs")),
    ("crates/domain-rules/src/stage_rules.rs", include_str!("stage_rules.rs")),
    ("crates/domain-model/src/stages.rs", include_str!("../../domain-model/src/stages.rs")),
    ("crates/domain-model/src/delivery_validation.rs", include_str!("../../domain-model/src/delivery_validation.rs")),
    ("crates/domain-model/src/checks/open_pr.rs", include_str!("../../domain-model/src/checks/open_pr.rs")),
    ("crates/domain-model/src/checks/spec_rules.rs", include_str!("../../domain-model/src/checks/spec_rules.rs")),
    ("crates/domain-model/src/validation.rs", include_str!("../../domain-model/src/validation.rs")),
    ("crates/engine-ports/src/spec_reading.rs", include_str!("../../engine-ports/src/spec_reading.rs")),
    ("crates/daemon-server/src/validation_checks.rs", include_str!("../../daemon-server/src/validation_checks.rs")),
];
fn boundary() -> toml::Table {
    BOUNDARY.parse().expect("the boundary of task-flow reads")
}
fn strings(table: &toml::Table, key: &str) -> Vec<String> {
    table[key].as_array().unwrap().iter().map(|value| value.as_str().unwrap().to_owned()).collect()
}

// spec: task-flow.boundary/rules-reach-nothing-outside
#[test]
fn the_rules_of_the_task_flow_never_reach_the_disk_the_network_a_program_or_a_thread() {
    let owns: BTreeSet<String> = strings(&boundary(), "owns").into_iter().filter(|path| path.ends_with(".rs")).collect();
    let scanned: BTreeSet<String> = OWNED.iter().map(|(path, _)| (*path).to_owned()).collect();
    assert_eq!(scanned, owns, "every file the component owns is searched");
    for (path, source) in OWNED {
        for reached in ["std::fs", "std::process", "std::net", "std::thread"] {
            assert!(!source.contains(reached), "{path} uses {reached}");
        }
    }
}

// spec: task-flow.boundary/depends-only-on-spec-engine
#[test]
fn the_only_component_the_task_flow_depends_on_is_the_spec_engine() {
    assert_eq!(strings(&boundary(), "depends_on"), vec!["spec-engine".to_owned()]);
}

// ---- A delivery that changes a file no spec covers is not presented ----

/// What Alondra read of the pull request's commit `commit`: `uncovered` are the files it changed
/// that no spec covers, `count` how many there are in all.
fn covering(commit: &str, specs: bool, uncovered: Vec<String>, count: u32, spec_changes: Vec<SpecFileChange>) -> Command {
    Command::RecordCommitReading { task_id: "t".into(), reading: CommitReading {
        commit: commit.into(), worktree: false, specs, owed: vec![], problems: vec![], ledger: vec![], stray: vec![], since: None, changed: vec![],
        base: Some(BASE.into()), tip: Some(BASE.into()), pr_base: Some("main".into()), default_branch: Some("main".into()), spec_changes, uncovered, uncovered_count: count,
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

// spec: task-flow.uncovered-files/uncovered-refused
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

// spec: task-flow.uncovered-files/every-task-of-the-project
#[test]
fn every_kind_of_task_of_a_project_with_specs_is_held_for_a_file_no_spec_covers() {
    let (paths, count) = without_spec(&["tools/report.py"]);

    let mut staged = staged_validating();
    must(&mut staged, Actor::System, covering(C1, true, paths.clone(), count, vec![]));
    let staged_targets = vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: C1.into() }];

    let mut own_specs = approved();
    must(&mut own_specs, node("a"), Command::RegisterPr {
        task_id: "t".into(), pr_id: PR.into(), host: "github.com".into(), repository: "example/repo".into(), number: 7,
        head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash],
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

// spec: task-flow.uncovered-files/covered-by-another-component
#[test]
fn a_delivery_whose_files_are_all_covered_is_presented() {
    let mut s = with_pr();
    must(&mut s, Actor::System, covering(HEAD, true, vec![], 0, vec![]));

    must(&mut s, node("a"), present_pull_request("result-1", PR, HEAD));

    assert!(is_presented(&s, "result-1"));
}

// spec: task-flow.uncovered-files/ignored-files-pass-and-count
#[test]
fn files_the_specs_ignore_never_hold_a_delivery() {
    let mut s = with_pr();
    must(&mut s, Actor::System, covering(HEAD, true, vec![], 0, vec![]));

    must(&mut s, node("a"), present_pull_request("result-1", PR, HEAD));

    assert!(is_presented(&s, "result-1"), "a reading counts no ignored file as uncovered");
}

// spec: task-flow.uncovered-files/ignoring-needs-approval
#[test]
fn adding_an_ignore_pattern_without_the_users_approval_is_refused_as_a_change_of_specs() {
    let mut s = approved();
    must(&mut s, node("a"), Command::RegisterPr {
        task_id: "t".into(), pr_id: PR.into(), host: "github.com".into(), repository: "example/repo".into(), number: 7,
        head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash],
    });
    must(&mut s, Actor::System, covering(HEAD, true, vec![], 0, vec![alondra_domain_model::SpecFileChange { path: "alondra.toml".into(), approved: false }]));

    let refused = exec(&mut s, node("a"), present_pull_request("result-1", PR, HEAD)).unwrap_err();

    assert_eq!(refused.code, "specs_differ");
    assert!(refused.message.contains("alondra.toml"), "{}", refused.message);
}

// spec: task-flow.uncovered-files/project-without-specs
#[test]
fn a_project_without_specs_is_not_checked_for_files_without_a_spec() {
    let mut s = with_pr();
    must(&mut s, Actor::System, covering(HEAD, false, vec![], 0, vec![]));

    must(&mut s, node("a"), present_pull_request("result-1", PR, HEAD));

    assert!(is_presented(&s, "result-1"));
}

// spec: task-flow.uncovered-files/many-uncovered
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

// ---- An approved reference page is compared section by section ----

const PAGE: &str = "docs/reference/billing.md";

fn section(id: &str, words: &str) -> String {
    format!("## {id}\n<!-- section: {id} explains: billing.refunds -->\n{words}\n\n")
}
fn page(title: &str, sections: &[(&str, &str)]) -> String {
    format!("# {title}\n\n{}", sections.iter().map(|(id, words)| section(id, words)).collect::<String>())
}
fn repository(page: &str) -> Mem {
    Mem::project().with(PAGE, page)
}
/// `unstaged`, whose user approved `approved` over a repository whose page held `before`.
fn page_approved(approved: &str, before: &str) -> DomainState {
    let mut s = unstaged();
    let entries = [(PAGE, Some(approved))];
    let check = specs::check(&repository(before), &changes(&entries), &specs::NoImages);
    must(&mut s, node("a"), Command::ProposeSpecs { task_id: "t".into(), level: SpecLevel::Light, files: vec![SpecFile::of(PAGE.into(), Some(approved.into()))], check });
    must(&mut s, Actor::System, plan_card());
    answer(&mut s, plan_id(), Hold::APPROVE, None).unwrap();
    s
}
/// What the delivery of `t` is told when its worktree holds `head` and leaves its base at `base`.
fn delivered_tree(s: &DomainState, head: Mem, base: Mem) -> Option<DomainError> {
    let tree: alondra_domain_model::DeliveredTree = (Box::new(head), Box::new(base));
    s.specs_delivery_refusal(&the(s, "t"), [Ok(tree)])
}
fn refused_naming(refusal: Option<DomainError>, wanted: &[&str]) {
    let refused = refusal.expect("the delivery is refused");
    assert_eq!(refused.code, "specs_differ");
    for wanted in [PAGE].iter().chain(wanted) {
        assert!(refused.message.contains(wanted), "the refusal says «{wanted}»: {}", refused.message);
    }
}
const BEFORE: &[(&str, &str)] = &[("billing.refunds-overview", "Old."), ("billing.invoices", "Invoices."), ("billing.credits", "Credits.")];
const NEW_OVERVIEW: &[(&str, &str)] = &[("billing.refunds-overview", "New."), ("billing.invoices", "Invoices."), ("billing.credits", "Credits.")];

// spec: task-flow.approved-reference-sections/other-section-from-main
#[test]
fn the_base_branch_changing_another_section_and_the_title_does_not_refuse_the_approved_page() {
    let s = page_approved(&page("Billing", NEW_OVERVIEW), &page("Billing", BEFORE));
    let base = page("Billing page", &[("billing.refunds-overview", "Old."), ("billing.invoices", "Invoices changed on main."), ("billing.credits", "Credits.")]);
    let head = page("Billing page", &[("billing.refunds-overview", "New."), ("billing.invoices", "Invoices changed on main."), ("billing.credits", "Credits.")]);
    assert_eq!(delivered_tree(&s, repository(&head), repository(&base)), None);
}

// spec: task-flow.approved-reference-sections/other-section-from-main
#[test]
fn a_task_stacked_on_the_one_that_approved_a_section_is_compared_by_section_too() {
    let mut s = page_approved(&page("Billing", NEW_OVERVIEW), &page("Billing", BEFORE));
    task(&mut s, "upper", None);
    s.tasks.get_mut(&TaskId::from("upper")).unwrap().stack = Some(StackDependency { upstream_task: "t".into(), presentation_id: "result-t".into(), pr_id: PR.into(), head: HEAD.into() });
    let base = page("Billing page", BEFORE);
    let head = page("Billing page", NEW_OVERVIEW);
    let tree: alondra_domain_model::DeliveredTree = (Box::new(repository(&head)), Box::new(repository(&base)));
    assert_eq!(s.specs_delivery_refusal(&the(&s, "upper"), [Ok(tree)]), None);
}

// spec: task-flow.approved-reference-sections/approved-section-not-as-approved
#[test]
fn a_section_the_task_changed_that_is_not_as_approved_is_named_with_its_page() {
    let before = page("Billing", BEFORE);
    let s = page_approved(&page("Billing", NEW_OVERVIEW), &before);
    let head = page("Billing", &[("billing.refunds-overview", "New.\nOne more line."), ("billing.invoices", "Invoices."), ("billing.credits", "Credits.")]);
    refused_naming(delivered_tree(&s, repository(&head), repository(&before)), &["billing.refunds-overview", "the section is not as approved"]);
}

// spec: task-flow.approved-reference-sections/unapproved-change-elsewhere-on-the-page
#[test]
fn a_section_the_task_changed_without_proposing_it_is_named_with_its_page() {
    let before = page("Billing", BEFORE);
    let s = page_approved(&page("Billing", NEW_OVERVIEW), &before);
    let head = page("Billing", &[("billing.refunds-overview", "New."), ("billing.invoices", "Sneaked in."), ("billing.credits", "Credits.")]);
    refused_naming(delivered_tree(&s, repository(&head), repository(&before)), &["billing.invoices", "changed without approval"]);
}

// spec: task-flow.approved-reference-sections/removed-and-added-sections
#[test]
fn sections_the_task_removed_or_added_are_held_as_approved_whatever_the_base_branch_changed_elsewhere() {
    let approved = page("Billing", &[("billing.refunds-overview", "Old."), ("billing.invoices", "Invoices."), ("billing.disputes", "Disputes.")]);
    let s = page_approved(&approved, &page("Billing", BEFORE));
    let base = page("Billing", &[("billing.refunds-overview", "Old."), ("billing.invoices", "Invoices changed on main."), ("billing.credits", "Credits.")]);
    let delivery = |sections: &[(&str, &str)]| delivered_tree(&s, repository(&page("Billing", sections)), repository(&base));
    let (overview, invoices) = (("billing.refunds-overview", "Old."), ("billing.invoices", "Invoices changed on main."));
    let (credits, disputes) = (("billing.credits", "Credits."), ("billing.disputes", "Disputes."));
    assert_eq!(delivery(&[overview, invoices, disputes]), None);
    refused_naming(delivery(&[disputes, overview, invoices]), &["the section is not where it should be"]);
    refused_naming(delivery(&[overview, invoices, credits, disputes]), &["billing.credits"]);
}

// spec: task-flow.approved-reference-sections/same-section-already-as-approved-on-main
#[test]
fn the_base_branch_already_holding_the_approved_section_does_not_refuse_the_delivery() {
    let approved = page("Billing", NEW_OVERVIEW);
    let s = page_approved(&approved, &page("Billing", BEFORE));
    assert_eq!(delivered_tree(&s, repository(&approved), repository(&approved)), None);
    refused_naming(delivered_tree(&s, repository(&page("Billing", BEFORE)), repository(&approved)),
        &["billing.refunds-overview", "the section is not as approved"]);
}

// spec: task-flow.approved-reference-sections/removed-section-already-gone-on-main
#[test]
fn the_base_branch_no_longer_holding_a_section_the_task_removed_does_not_refuse_the_delivery() {
    let without_credits = page("Billing", &BEFORE[..2]);
    let s = page_approved(&without_credits, &page("Billing", BEFORE));
    assert_eq!(delivered_tree(&s, repository(&without_credits), repository(&without_credits)), None);
    refused_naming(delivered_tree(&s, repository(&page("Billing", BEFORE)), repository(&without_credits)), &["billing.credits"]);
}

// spec: task-flow.approved-reference-sections/same-section-changed-on-main
#[test]
fn the_base_branch_changing_the_approved_section_is_refused_asking_for_an_amendment() {
    let approved = page("Billing", NEW_OVERVIEW);
    let s = page_approved(&approved, &page("Billing", BEFORE));
    let base = page("Billing", &[("billing.refunds-overview", "Changed on main."), ("billing.invoices", "Invoices."), ("billing.credits", "Credits.")]);
    refused_naming(delivered_tree(&s, repository(&approved), repository(&base)),
        &["billing.refunds-overview", "the base branch changed that section since it was approved", "a change of specs approves it again"]);
}

/// The user approves `text` for the page as a change of specs, drafted while the base branch held `base`.
fn page_approved_again(s: &mut DomainState, id: &str, text: &str, base: &str) {
    must(s, node("a"), Command::RequestSpecChange { task_id: "t".into(), reason: "The base branch changed the page".into() });
    let entries = [(PAGE, Some(text))];
    let check = specs::check(&repository(base), &changes(&entries), &specs::NoImages);
    must(s, node("a"), Command::ProposeAmendment { task_id: "t".into(), amendment_id: id.into(), files: vec![SpecFile::of(PAGE.into(), Some(text.into()))], check });
    answer(s, InteractionId(format!("{AMENDMENT_PREFIX}t-{id}")), Hold::APPROVE, None).unwrap();
}

// spec: task-flow.approved-reference-sections/same-section-changed-on-main
#[test]
fn a_change_of_specs_approves_again_the_section_the_base_branch_changed() {
    let mut s = page_approved(&page("Billing", NEW_OVERVIEW), &page("Billing", BEFORE));
    let base = page("Billing", &[("billing.refunds-overview", "Changed on main."), ("billing.invoices", "Invoices changed on main."), ("billing.credits", "Credits.")]);
    let merged = page("Billing", &[("billing.refunds-overview", "Both."), ("billing.invoices", "Invoices changed on main."), ("billing.credits", "Credits.")]);
    page_approved_again(&mut s, "a1", &merged, &base);
    assert_eq!(delivered_tree(&s, repository(&merged), repository(&base)), None);
    let later = page("Billing", &[("billing.refunds-overview", "Changed on main."), ("billing.invoices", "Invoices changed again."), ("billing.credits", "Credits.")]);
    let head = page("Billing", &[("billing.refunds-overview", "Both."), ("billing.invoices", "Invoices changed again."), ("billing.credits", "Credits.")]);
    assert_eq!(delivered_tree(&s, repository(&head), repository(&later)), None, "the section taken from the base branch is not the task's");
}

// spec: task-flow.approved-reference-sections/removed-and-added-sections
#[test]
fn a_change_of_specs_keeps_what_earlier_approvals_changed() {
    let first = page("Billing", &[("billing.refunds-overview", "New."), ("billing.invoices", "Invoices."), ("billing.disputes", "Disputes.")]);
    let mut s = page_approved(&first, &page("Billing", BEFORE));
    let second = page("Billing", &[("billing.refunds-overview", "New."), ("billing.invoices", "Invoices, reworded."), ("billing.disputes", "Disputes.")]);
    let base = page("Billing", BEFORE);
    page_approved_again(&mut s, "a1", &second, &base);
    assert_eq!(delivered_tree(&s, repository(&second), repository(&base)), None);
    refused_naming(delivered_tree(&s, repository(&base), repository(&base)),
        &["billing.refunds-overview", "billing.invoices", "billing.credits", "billing.disputes"]);
}

// spec: task-flow.approved-reference-sections/other-section-from-main
#[test]
fn the_base_branch_adding_a_section_after_the_one_the_task_added_at_the_end_is_not_a_clash() {
    let trimmed = |text: String| format!("{}\n", text.trim_end());
    let before = trimmed(page("Billing", &[("billing.invoices", "Invoices.")]));
    let s = page_approved(&trimmed(page("Billing", &[("billing.invoices", "Invoices."), ("billing.disputes", "Disputes.")])), &before);
    let base = trimmed(page("Billing", &[("billing.invoices", "Invoices changed on main."), ("billing.credits", "Credits.")]));
    let head = trimmed(page("Billing", &[("billing.invoices", "Invoices changed on main."), ("billing.disputes", "Disputes."), ("billing.credits", "Credits.")]));
    assert_eq!(delivered_tree(&s, repository(&head), repository(&base)), None);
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

// spec: task-flow.kept-components/kept-when-proposed
#[test]
fn proposing_specs_keeps_each_component_they_touch() {
    let partial = feature("billing.partial", "Partial refunds", 3);
    let check = specs::check(&billing_project(), &changes(&[(PARTIAL_PATH, Some(&partial)), (REFUNDS_PATH, Some(&refunds()))]), &specs::NoImages);
    assert!(check.clean(), "{}", check.summary());
    let billing = &check.kept["billing"];
    assert!(billing.boundary.contains("src/billing/**") && billing.boundary.contains("depends_on = [\"payments\"]"), "{}", billing.boundary);
    let others: Vec<(&str, &str, usize)> = billing.specs.iter().map(|spec| (spec.id.as_str(), spec.title.as_str(), spec.scenarios)).collect();
    assert_eq!(others, [("billing.receipts", "Refund receipts", 4), ("billing.reports", "Refund reports", 2)]);
    assert!(!check.kept.contains_key("payments"));
}

// spec: task-flow.kept-components/kept-boundary-is-the-proposed-one
#[test]
fn a_proposal_that_changes_a_boundary_keeps_the_boundary_it_proposes() {
    let boundary = "id = \"billing\"\nowns = [\"src/billing/**\"]\nregenerates = [\"src/billing/gen/**\"]\ndepends_on = [\"payments\"]\n";
    let check = specs::check(&billing_project(), &changes(&[("specs/billing/boundary.toml", Some(boundary))]), &specs::NoImages);
    assert!(check.clean(), "{}", check.summary());
    assert!(check.kept["billing"].boundary.contains("src/billing/gen/**"));
}

// spec: task-flow.kept-components/edit-keeps-the-new-component
#[test]
fn an_edit_that_touches_another_component_keeps_it_too() {
    let partial = feature("billing.partial", "Partial refunds", 3);
    let proposed = changes(&[(PARTIAL_PATH, Some(&partial))]);
    assert!(!specs::check(&billing_project(), &proposed, &specs::NoImages).kept.contains_key("payments"));
    let mut edited = proposed;
    edited.insert("specs/payments/holds.feature".into(), Some(specs::SpecContent::Text(feature("payments.holds", "Holds", 1))));
    let check = specs::check(&billing_project(), &edited, &specs::NoImages);
    assert!(check.kept.contains_key("billing") && check.kept["payments"].specs.iter().any(|spec| spec.id == "payments.balances"));
}

// spec: task-flow.kept-components/approval-keeps-them
#[test]
fn approving_keeps_the_components_with_the_approved_specs() {
    let mut s = unstaged();
    let entries = [(REFUNDS_PATH, Some(refunds()))];
    let files = entries.iter().map(|(path, text)| SpecFile::of((*path).into(), text.clone().map(specs::SpecContent::Text))).collect();
    let check = specs::check(&billing_project(), &changes(&[(REFUNDS_PATH, Some(&refunds()))]), &specs::NoImages);
    must(&mut s, node("a"), Command::ProposeSpecs { task_id: "t".into(), level: SpecLevel::Light, files, check });
    must(&mut s, Actor::System, plan_card());
    answer(&mut s, plan_id(), Hold::APPROVE, None).unwrap();
    let approved = the(&s, "t").specs.approved.expect("approved");
    assert!(approved.kept["billing"].boundary.contains("src/billing/**"));
    assert_eq!(approved.kept["billing"].specs.len(), 2);
}

// spec: task-flow.kept-components/older-task-reads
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

// spec: task-flow.kept-components/at-most-fifty
#[test]
fn a_component_keeps_at_most_fifty_of_its_other_specs() {
    let mut project = billing_project();
    for n in 0..67 {
        project = project.with(&format!("specs/billing/more{n:02}.feature"), &feature(&format!("billing.more{n:02}"), &format!("More {n}"), 1));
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
fn start_turn(s: &mut DomainState, generation: u64, turn: &str) {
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
    start_turn(s, generation, name);
    end_turn(s, generation, name)
}
fn register_pr(s: &mut DomainState, agent: &str) {
    must(s, node(agent), Command::RegisterPr {
        task_id: "t".into(), pr_id: PR.into(), host: "github.com".into(), repository: "example/repo".into(), number: 7,
        head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash],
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
    must(s, node("a"), Command::ProposeAmendment { task_id: "t".into(), amendment_id: "a1".into(), files: vec![SpecFile::of(REFUNDS_PATH.into(), Some(text.as_str().into()))], check });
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
    must(&mut s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 2, resumes: false, ended_work: vec![], by_alondra: true });
    admit(&mut s, "c", 3);
    s
}
/// The author `c` drafts the change: its card waits for the user.
fn draft(s: &mut DomainState) {
    let approved = crate::specs_tests::text(&the(s, "t").specs.approved.unwrap().files, PARTIAL_PATH).unwrap().to_owned();
    let zero = format!("{approved}\n  @id:zero\n  Scenario: Nothing to refund\n    Given a paid order of 30 EUR\n    When 0 EUR are refunded\n    Then the refund is refused\n");
    let check = specs::check(&Mem::project().with(PARTIAL_PATH, &approved), &changes(&[(PARTIAL_PATH, Some(&zero))]), &specs::NoImages);
    must(s, node("c"), Command::ProposeAmendment { task_id: "t".into(), amendment_id: "a1".into(), files: vec![SpecFile::of(PARTIAL_PATH.into(), Some(zero.as_str().into()))], check });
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

// spec: task-flow.spec-decision-wait/waits-for-the-user
#[test]
fn the_agent_of_a_task_without_stages_that_ends_its_turn_after_drafting_a_change_of_its_specs_waits_for_the_user() {
    let mut s = amending();
    let ended = turn(&mut s, 1, "turn-1");
    waits_for(&s, &ended, &amendment_card());
}

// spec: task-flow.spec-decision-wait/waits-for-the-user
#[test]
fn an_implementer_that_ends_its_turn_while_the_change_its_author_drafted_waits_for_the_user_waits_for_it() {
    let mut s = asked_for_a_change();
    draft(&mut s);
    begin(&mut s, "stage-3").unwrap();
    must(&mut s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 3, resumes: false, ended_work: vec![], by_alondra: true });
    admit(&mut s, "d", 4);
    let ended = turn(&mut s, 4, "turn-1");
    waits_for(&s, &ended, &amendment_card());
}

// spec: task-flow.spec-decision-wait/author-hands-over
#[test]
fn the_author_that_ends_its_turn_after_drafting_the_change_hands_the_task_over_without_being_woken() {
    let mut s = asked_for_a_change();
    start_turn(&mut s, 3, "turn-1");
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
    must(&mut s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 3, resumes: false, ended_work: vec![], by_alondra: true });
    assert_eq!(the(&s, "t").state, TaskState::NeedsYou, "the handover closes the author's host and the task still waits for the user");
    assert_aggregate_rules(&s);
}

// spec: task-flow.spec-decision-wait/waits-for-the-user
#[test]
fn the_agent_that_ends_its_turn_after_proposing_a_decision_waits_for_the_user() {
    let mut s = approved();
    register_pr(&mut s, "a");
    let base = Mem::project();
    let fields = DecisionFields { id: "refunds-in-euros".into(), title: "Refunds are paid in euros".into(), context: "c".into(), decision: "d".into(), consequences: "e".into(), confirmation: "f".into(), supersedes: vec![] };
    let dirs = specs::check(&base, &SpecFiles::new(), &specs::NoImages).dirs;
    let files = specs::decision_files(&fields, "2026-12-01", &dirs, &base).unwrap();
    let check = specs::check(&base, &files, &specs::NoImages);
    must(&mut s, node("a"), Command::ProposeDecision { task_id: "t".into(), decision: fields, files, check });
    let card = the(&s, "t").specs.proposed_decisions[0].card.clone();
    let ended = turn(&mut s, 1, "turn-1");
    waits_for(&s, &ended, &card);
}

// spec: task-flow.spec-decision-wait/waits-for-the-user
#[test]
fn the_agent_that_ends_its_turn_after_its_validation_ran_out_waits_for_the_user() {
    let mut s = approved();
    register_pr(&mut s, "a");
    for _ in 0..crate::validation::MAX_VALIDATION_ROUNDS {
        must(&mut s, node("a"), ready());
        must(&mut s, node("a"), record(ValidationVerdict::Unmet));
        must(&mut s, node("a"), Command::EndValidation { task_id: "t".into(), findings: "A full refund still pays 30 EUR".into() });
    }
    let card = the(&s, "t").validation.exhausted.clone().expect("the user decides how the task goes on");
    let ended = turn(&mut s, 1, "turn-1");
    waits_for(&s, &ended, &card);
}

// spec: task-flow.spec-decision-wait/decided-goes-on
#[test]
fn the_rejection_reaches_the_agent_and_it_goes_on_with_its_margin_back() {
    let mut s = waiting();
    s.tasks.get_mut(&TaskId::from("t")).unwrap().stalls = 2;
    answer(&mut s, amendment_card(), crate::spec_card::REJECT, Some("Shipping is never refunded")).unwrap();
    goes_on(&s, "Shipping is never refunded");
    assert!(told(&s).last().unwrap().contains("not made"), "{:?}", told(&s));
    assert_eq!(the(&s, "t").stalls, 0);
}

// spec: task-flow.spec-decision-wait/decided-goes-on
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

// spec: task-flow.spec-decision-wait/refused-at-origin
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

// spec: task-flow.spec-decision-wait/withdrawn-lapses
#[test]
fn a_card_on_the_specs_withdrawn_unanswered_wakes_the_agent_as_an_empty_turn() {
    let mut s = waiting();
    s.retire(&amendment_card());
    must(&mut s, Actor::System, Command::RecordSpecSettings { task_id: "t".into(), problem: None });
    let LifecycleRecord::AwaitEnded { wake: Some(_), text: Some(text), stalled: true, .. } = last(&s, "t") else { panic!("the agent is woken: {:?}", last(&s, "t")) };
    assert_eq!(text, EmptyTurn::UnpresentedPr { number: 7 }.wake_text());
    assert_eq!(lifecycle(&s).awaits(), None);
}

// spec: task-flow.spec-decision-wait/stored-duplicate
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

// spec: task-flow.spec-decision-wait/no-delivery-while-waiting
#[test]
fn while_a_change_of_the_specs_waits_its_open_pull_request_is_neither_delivered_nor_sent_back() {
    let mut s = waiting();
    must(&mut s, Actor::System, covering(HEAD, true, vec![], 0, vec![alondra_domain_model::SpecFileChange { path: REFUNDS_PATH.into(), approved: false }]));
    let cards = s.interactions.len();

    let refused = exec(&mut s, node("a"), present_pull_request("result-1", PR, HEAD)).unwrap_err();
    assert_eq!(refused.code, "spec_change_open", "{}", refused.message);

    let closed = exec(&mut s, orchestrator(), Command::CancelTask { task_id: "t".into(), reason: None });
    assert!(closed.is_err(), "closing the task changes nothing while the change waits: {closed:?}");
    assert_eq!(s.interactions.len(), cards, "nothing reaches the user");
    assert!(lifecycle(&s).pending_inputs().is_empty(), "the agent is told nothing: {:?}", told(&s));
    assert!(stall_cases(&s).is_empty(), "no case for the orchestrator");
    assert_eq!(lifecycle(&s).awaits(), Some(&alondra_domain::Await::User(amendment_card())), "the task still waits for the user on the change's card");
    assert_eq!(the(&s, "t").state, TaskState::NeedsYou);
    assert_aggregate_rules(&s);
}
