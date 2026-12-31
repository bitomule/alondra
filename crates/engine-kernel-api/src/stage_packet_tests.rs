//! The packet a new stage of a task starts from names the files of its plan, its record and its
//! specs, and keeps inline only what its role does and the validation that concerns it.
use super::*;
use alondra_core::accounts::{AccountKey, Provider};
use alondra_core::model_selection::{ModelKey, ModelProfile, ModelSelection, PendingTaskSelection, TaskSelection};
use alondra_domain_model::*;
use alondra_domain_rules::Apply as _;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

const FOLDER: &str = "/Users/ana/.alondra/files/tasks/t-refund";
const WORKTREE: &str = "/Users/ana/work/refunds";
const PLAN: &str = "# Refund part of an order\n\nThe work below changes what happens today.\n\nThe user asked for it.\n\nNothing else changes.\n\n- [ ] Refund any amount up to what is left (billing.partial/part)";
const PARTIAL_PATH: &str = "specs/billing/partial.feature";
const PARTIAL: &str = "@spec:billing.partial\nFeature: Partial refunds\n  Part of an order comes back.\n\n  @id:part\n  Scenario: Part of an order\n    Given a paid order of 30 EUR\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n";
const DECISION_PATH: &str = "docs/decisions/refund-what-is-left.md";
const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

fn must(s: &mut DomainState, actor: Actor, command: Command) {
    let shown = format!("{command:?}");
    s.seed_mergeable_for(&command);
    let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: s.data_epoch.clone(), command_id: format!("c-{}", s.revision).into(),
        expected_revision: s.revision, command };
    if let Err(error) = s.execute(&actor, &envelope) {
        panic!("{shown} was refused: {error}");
    }
}

fn node(agent: &str) -> Actor {
    Actor::Agent { agent_id: agent.into() }
}

fn user() -> Actor {
    Actor::User { user_id: "u".into() }
}

fn task_id(task: &str) -> TaskId {
    task.into()
}

fn admit(s: &mut DomainState, task: &str, agent: &str, generation: u64) {
    must(s, Actor::System, Command::RegisterAgent { agent_id: agent.into(), name: agent.into(), at: 0 });
    must(s, Actor::System, Command::AdmitExecution { provider: Default::default(), task_id: task.into(), agent_id: agent.into(),
        conversation: format!("conversation-{generation}"), instance: format!("instance-{generation}"), host: "sdk-host".into(),
        model: None, account: None, leaves_limit: None });
    if generation > 1 {
        let selection = s.tasks[&task_id(task)].selection.clone();
        must(s, Actor::System, Command::AbortTaskSelection { task_id: task.into(), selection, refused: None });
    }
}

/// A task in stages whose author `a` is at work on it.
fn authoring(task: &str, request: &str) -> DomainState {
    let mut s = DomainState::new("epoch");
    must(&mut s, user(), Command::CreateRequest { request_id: "r".into(), body: request.into(), auto_merge: false, maintenance: false, message: false });
    must(&mut s, Actor::Orchestrator { generation: 0 }, Command::TitleRequest { request_id: "r".into(), title: "Refunds".into() });
    must(&mut s, Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), task_id: task.into(), request_id: "r".into(),
        title: "Refund part of an order".into(), agent_id: None, review_prs: false, dependencies: BTreeSet::new(), stack: None,
        launch: Some(LaunchPlan::new("node", WORKTREE)), plan_items: None, continues: None });
    must(&mut s, Actor::System, Command::RecordTaskStages { task_id: task.into(), staged: true, reason: "Large".into(),
        selections: TaskStages::role_selections(&TaskSelection::automatic(ModelProfile::Implementation)) });
    admit(&mut s, task, "a", 1);
    s
}

fn propose(s: &mut DomainState, task: &str, mode: SpecMode, files: &[(&str, &str)]) {
    let files = files.iter().map(|(path, text)| SpecFile::of((*path).into(), Some((*text).into()))).collect();
    must(s, node("a"), Command::ProposeSpecs { task_id: task.into(), level: SpecLevel::Light, files, check: SpecCheck { mode, ..Default::default() }, summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) });
}

/// The user approves `plan`, which the author presented.
fn approve(s: &mut DomainState, task: &str, plan: &str) {
    let card = CardSpec::new(CardKind::Review, "Review the plan").content(ContentKind::Plan, plan);
    must(s, Actor::System, Command::RecordDecisionRequest { task_id: task.into(), generation: 1, epoch: 7, hold: Hold::Plan, tool: Some("plan".into()), input: json!({}),
        mcp_server: None, prompt: DecisionPrompt::Card { body: plan.into(), options: Hold::Plan.options_offering(false), card } });
    must(s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: decision_card_id(&task_id(task), 1, 7), option_id: Hold::APPROVE.into(), inputs: BTreeMap::new() });
    must(s, Actor::System, Command::RecordDecisionSettled { task_id: task.into(), generation: 1, epoch: 7 });
}

/// The change of role the task owes runs: its execution ends and `agent` takes over.
fn hand_over(s: &mut DomainState, task: &str, agent: &str, generation: u64) {
    let expected_selection = s.task_selection_stamp(&task_id(task)).unwrap();
    let pending = PendingTaskSelection { account: AccountKey::native(Provider::Claude),
        model: ModelSelection { model: ModelKey { provider: Provider::Claude, model: "sonnet".into() }, reasoning_effort: None, catalog_revision: "catalog".into() },
        reason: "The next role takes the task over".into() };
    must(s, Actor::System, Command::BeginStageHandover { task_id: task.into(), expected_selection, transition: format!("stage-{generation}"), pending, trial_arm: None });
    must(s, Actor::System, Command::RecordHostEnded { task_id: task.into(), generation: generation - 1, resumes: false, ended_work: vec![], by_alondra: true, end: None });
    admit(s, task, agent, generation);
}

fn written(s: &mut DomainState, task: &str) {
    let due = s.tasks[&task_id(task)].specs.due();
    let written = due.iter().map(|(path, content)| (path.clone(), specs::fingerprint(content.as_ref()))).collect();
    must(s, Actor::System, Command::RecordSpecsWritten { task_id: task.into(), written });
}

fn packet(s: &DomainState, task: &str, role: ExecutionRole) -> String {
    stage_packet(s, &s.tasks[&task_id(task)], role, WORKTREE, Some("refunds"), FOLDER).unwrap()
}

fn file(s: &DomainState, task: &str, path: &str) -> String {
    let files = stage_files(s, &s.tasks[&task_id(task)], ExecutionRole::Implementer).unwrap();
    match files.into_iter().find(|file| file.path == path).unwrap_or_else(|| panic!("no file {path}")).body {
        StageFileBody::Text(text) => text,
        StageFileBody::Spec(content) => content.text().unwrap().to_owned(),
    }
}

// spec: stage-handover/packet/plan-by-path
#[test]
fn the_approved_plan_goes_to_a_file_the_packet_names() {
    let mut s = authoring("t-refund", "Let customers get part of an order refunded");
    approve(&mut s, "t-refund", PLAN);
    assert_eq!(file(&s, "t-refund", PLAN_FILE), PLAN, "the file holds the approved plan exactly");
    let packet = packet(&s, "t-refund", ExecutionRole::Implementer);
    assert!(packet.contains(&format!("{FOLDER}/approved-plan.md: read it there before you start")), "{packet}");
    assert!(!packet.contains("- [ ] Refund any amount up to what is left (billing.partial/part)"), "{packet}");
}

// spec: stage-handover/packet/phase-points-stay-inline
#[test]
fn the_points_of_a_plan_in_phases_that_belong_to_the_task_stay_in_the_packet() {
    let mut s = authoring("t-phase", "Refunds in phases");
    let plan = "# Refunds in phases\n\n## Phase 1\nThe work below changes what happens today.\n\nThe user asked for it.\n\nNothing else changes.\n\n- [ ] Store refunds\n\n## Phase 2\n- [ ] Refund part of an order\n- [ ] Refund the shipping";
    approve(&mut s, "t-phase", plan);
    s.checklists.get_mut(&task_id("t-phase")).unwrap().items.retain(|item| item.id != "1");
    let packet = packet(&s, "t-phase", ExecutionRole::Implementer);
    assert!(packet.contains("Your part of it is points 2, 3"), "{packet}");
    assert_eq!(file(&s, "t-phase", PLAN_FILE), plan, "the file holds the whole plan");
}

// spec: stage-handover/packet/record-by-path
#[test]
fn the_tasks_record_goes_to_a_file_the_packet_names_without_the_conversation() {
    let mut s = authoring("t-refund", "Let customers get part of an order refunded");
    approve(&mut s, "t-refund", PLAN);
    let journal = s.lifecycle_journal.get_mut(&task_id("t-refund")).unwrap();
    journal.push(LifecycleRecord::Told { input: "cents".into(), text: Some("Use cents, not floats".into()), answers: None });
    journal.push(LifecycleRecord::Answered { card: "card-destination".into(), input: "destination".into(), text: Some("Refund to the original card".into()) });
    let record = file(&s, "t-refund", RECORD_FILE);
    for said in ["Let customers get part of an order refunded", "Use cents, not floats", "Refund to the original card"] {
        assert!(record.contains(said), "{said}: {record}");
    }
    assert!(!record.contains("I will start with the refund model"), "the conversation is not part of the record");
    assert!(!record.contains("- [ ] Refund any amount"), "the plan has a file of its own: {record}");
    let packet = packet(&s, "t-refund", ExecutionRole::Implementer);
    assert!(packet.contains(&format!("{FOLDER}/task-records.md: search it with grep and read only the part you need")), "{packet}");
    for absent in ["Use cents, not floats", "I will start with the refund model", "Refund to the original card"] {
        assert!(!packet.contains(absent), "{absent}: {packet}");
    }
}

// spec: stage-handover/packet/specs-by-path
#[test]
fn approved_specs_written_into_the_worktree_go_by_their_paths() {
    let mut s = authoring("t-refund", "Let customers get part of an order refunded");
    propose(&mut s, "t-refund", SpecMode::Committed, &[(PARTIAL_PATH, PARTIAL), (DECISION_PATH, "# Refund what is left\n\nAccepted.\n")]);
    approve(&mut s, "t-refund", PLAN);
    written(&mut s, "t-refund");
    let packet = packet(&s, "t-refund", ExecutionRole::Implementer);
    for wanted in [PARTIAL_PATH, DECISION_PATH, "Read them in the worktree", "the spec wins", "request_spec_change"] {
        assert!(packet.contains(wanted), "{wanted}: {packet}");
    }
    assert!(!packet.contains("Part of an order"), "{packet}");
    assert!(stage_files(&s, &s.tasks[&task_id("t-refund")], ExecutionRole::Implementer).unwrap().iter().all(|file| !file.path.starts_with("specs/")), "specs in the worktree are not copied");
}

// spec: stage-handover/packet/uncommitted-specs-in-task-folder
#[test]
fn specs_a_project_keeps_out_of_the_repository_go_to_the_tasks_folder() {
    let mut s = authoring("t-refund", "Let customers get part of an order refunded");
    propose(&mut s, "t-refund", SpecMode::Uncommitted, &[(PARTIAL_PATH, PARTIAL)]);
    approve(&mut s, "t-refund", PLAN);
    assert_eq!(file(&s, "t-refund", "specs/specs/billing/partial.feature"), PARTIAL);
    let packet = packet(&s, "t-refund", ExecutionRole::Implementer);
    assert!(packet.contains(&format!("{FOLDER}/specs/specs/billing/partial.feature")), "{packet}");
    assert!(packet.contains("do not commit them"), "{packet}");
    assert!(!packet.contains("Part of an order"), "{packet}");
}

/// The implementer at `generation` asks for a change with `reason`, a new author drafts it as
/// `text` of partial refunds, a new implementer takes over and the user decides it with `words`
/// (no decision when `option` is `None`). The generation of the implementer at work after it.
fn change(s: &mut DomainState, generation: u64, id: &str, reason: &str, text: &str, option: Option<&str>, words: &str) -> u64 {
    let implementer = format!("i{generation}");
    must(s, node(&implementer), Command::RequestSpecChange { task_id: "t-refund".into(), reason: reason.into() });
    let author = format!("a{}", generation + 1);
    hand_over(s, "t-refund", &author, generation + 1);
    let check = SpecCheck { mode: SpecMode::Committed, ..Default::default() };
    must(s, node(&author), Command::ProposeAmendment { task_id: "t-refund".into(), amendment_id: id.into(), files: vec![SpecFile::of(PARTIAL_PATH.into(), Some(text.into()))], check, summary: serde_json::from_value(serde_json::json!({ "headline": "Refunds give back what is left", "why": "A refund never gives back more than the order cost", "language": "en", "blocks": [{ "kind": "text", "text": "A refund can be partial" }] })).ok() });
    hand_over(s, "t-refund", &format!("i{}", generation + 2), generation + 2);
    if let Some(option) = option {
        let inputs = BTreeMap::from([(ANSWER_TEXT.to_owned(), InputValue::Text(words.into()))]);
        must(s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: InteractionId(format!("spec-amendment-t-refund-{id}")), option_id: option.into(), inputs });
        if !s.tasks[&task_id("t-refund")].specs.due().is_empty() {
            written(s, "t-refund");
        }
    }
    generation + 2
}

// spec: stage-handover/packet/every-change-of-specs
#[test]
fn the_packet_says_where_every_change_of_the_specs_stands() {
    let mut s = authoring("t-refund", "Let customers get part of an order refunded");
    propose(&mut s, "t-refund", SpecMode::Committed, &[(PARTIAL_PATH, PARTIAL)]);
    approve(&mut s, "t-refund", PLAN);
    written(&mut s, "t-refund");
    hand_over(&mut s, "t-refund", "i2", 2);
    let zero = format!("{PARTIAL}\n  @id:zero\n  Scenario: Nothing to refund\n    Given a paid order of 30 EUR\n    When 0 EUR are refunded\n    Then the refund is refused\n");
    let generation = change(&mut s, 2, "a1", "A refund of zero is not covered", &zero, Some("approve"), "Yes, refuse zero");
    let shipping = zero.replace("Part of an order comes back.", "Part of an order comes back, shipping too.");
    let generation = change(&mut s, generation, "a2", "Shipping comes back too", &shipping, Some("reject"), "Zero never happens");
    change(&mut s, generation, "a3", "A refund in two parts", &shipping, None, "");
    let packet = packet(&s, "t-refund", ExecutionRole::Implementer);
    let line = |id: &str| packet.lines().find(|line| line.starts_with(&format!("- {id} "))).unwrap_or_else(|| panic!("no line for {id}: {packet}")).to_owned();
    let approved = line("a1");
    assert!(approved.contains("approved") && approved.contains("Yes, refuse zero") && approved.contains("Its files are in the worktree") && approved.contains(PARTIAL_PATH), "{approved}");
    let rejected = line("a2");
    assert!(rejected.contains("rejected") && rejected.contains("Zero never happens") && rejected.contains("stay as they are"), "{rejected}");
    assert!(packet.contains("## A change of specs waits for the user (a3)") && packet.contains("Alondra tells you what the user decided"), "{packet}");
    let record = file(&s, "t-refund", RECORD_FILE);
    for (id, words) in [("a1", "Yes, refuse zero"), ("a2", "Zero never happens")] {
        assert!(record.lines().any(|line| line.contains(&format!("spec-amendment-t-refund-{id}")) && line.contains(words)), "the record holds the answer on {id}: {record}");
    }
}

// spec: stage-handover/packet/failed-validations-whole
#[test]
fn every_failed_validation_reaches_the_implementer_whole() {
    let mut s = authoring("t-refund", "Let customers get part of an order refunded");
    propose(&mut s, "t-refund", SpecMode::Uncommitted, &[(PARTIAL_PATH, PARTIAL)]);
    approve(&mut s, "t-refund", PLAN);
    hand_over(&mut s, "t-refund", "b", 2);
    let items = |round: u32| vec![
        ValidationItem { subject: "billing/unit".into(), kind: ValidationKind::Suite, inputs: format!("sha256:unit-{round}") },
        ValidationItem { subject: "billing.partial/part".into(), kind: ValidationKind::Adequate, inputs: format!("sha256:part-{round}") },
    ];
    let record = |round: u32, subject: &str, kind: ValidationKind, verdict: ValidationVerdict, reasoning: &str| Command::RecordValidation {
        task_id: "t-refund".into(), subject: subject.into(), check: kind, verdict, reasoning: Some(reasoning.into()), nearest_wrong: None, output: None,
        evidence: vec![], inputs: items(round).into_iter().find(|item| item.subject == subject).unwrap().inputs, listed: None, head: None,
    };
    let mut generation = 2;
    for round in 1..=2 {
        let implementer = assigned(&s, "t-refund");
        must(&mut s, implementer, Command::ReadyForValidation { pull_request: None, task_id: "t-refund".into(), head: HEAD.into(), items: items(round), scope: vec![], unpassed: vec![], own_decisions: None, language: None });
        generation += 1;
        hand_over(&mut s, "t-refund", &format!("v{generation}"), generation);
        let validator = node(&format!("v{generation}"));
        must(&mut s, validator.clone(), record(round, "billing.partial/part", ValidationKind::Adequate, ValidationVerdict::Unmet, "The test refunds 30 EUR, not 10 EUR"));
        must(&mut s, validator.clone(), record(round, "billing/unit", ValidationKind::Suite, ValidationVerdict::Incomplete, "The suite stopped at its time limit"));
        must(&mut s, validator, Command::EndValidation { task_id: "t-refund".into(), findings: "Two tests are skipped".into() });
        generation += 1;
        hand_over(&mut s, "t-refund", &format!("i{generation}"), generation);
    }
    let packet = packet(&s, "t-refund", ExecutionRole::Implementer);
    assert!(packet.contains("round 2"), "{packet}");
    for wanted in ["billing.partial/part", "The test refunds 30 EUR, not 10 EUR", "billing/unit", "The suite stopped at its time limit", "Two tests are skipped"] {
        assert!(packet.contains(wanted), "{wanted}: {packet}");
    }
}

// spec: finished-checks/finished-checks/sent-back-carries-the-failure
#[test]
fn work_sent_back_carries_the_findings_and_the_failed_checks_of_its_commit() {
    let mut s = authoring("t-refund", "Let customers get part of an order refunded");
    propose(&mut s, "t-refund", SpecMode::Uncommitted, &[(PARTIAL_PATH, PARTIAL)]);
    approve(&mut s, "t-refund", PLAN);
    hand_over(&mut s, "t-refund", "b", 2);
    must(&mut s, node("b"), Command::RegisterPr { task_id: "t-refund".into(), pr_id: "github.com/example/repo#7".into(), host: "github.com".into(), repository: "example/repo".into(),
        number: 7, head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
    let part = ValidationItem { subject: "billing.partial/part".into(), kind: ValidationKind::Adequate, inputs: "sha256:part".into() };
    must(&mut s, node("b"), Command::ReadyForValidation { pull_request: None, task_id: "t-refund".into(), head: HEAD.into(), items: vec![part.clone()], scope: vec![], unpassed: vec![], own_decisions: None, language: None });
    hand_over(&mut s, "t-refund", "v", 3);
    let failed = ChecksRun::finished(vec!["CI".into()], &MergeVerdict::Unknown);
    must(&mut s, Actor::System, Command::ObservePrChecks { pr_id: "github.com/example/repo#7".into(), head: HEAD.into(), run: failed });
    let findings = "The refunded amount is never checked";
    let unmet = "The test refunds 30 EUR, not 10 EUR";
    must(&mut s, node("v"), Command::RecordValidation { task_id: "t-refund".into(), subject: part.subject, check: part.kind, verdict: ValidationVerdict::Unmet,
        reasoning: Some(unmet.into()), nearest_wrong: None, output: None, evidence: vec![], inputs: part.inputs, listed: None, head: None });
    must(&mut s, node("v"), Command::EndValidation { task_id: "t-refund".into(), findings: findings.into() });

    let packet = packet(&s, "t-refund", ExecutionRole::Implementer);
    for wanted in [findings, unmet, "The checks of your pull request example/repo#7 failed on 0123456: CI. Fix them and push."] {
        assert_eq!(packet.matches(wanted).count(), 1, "{wanted}: {packet}");
    }
}

// spec: finished-checks/alondra-step/step-without-owner-wakes
#[test]
fn a_packet_says_why_the_approved_specs_are_not_in_the_worktree() {
    let mut s = authoring("t-refund", "Let customers get part of an order refunded");
    propose(&mut s, "t-refund", SpecMode::Committed, &[(PARTIAL_PATH, PARTIAL)]);
    approve(&mut s, "t-refund", PLAN);
    must(&mut s, Actor::System, Command::RecordSpecsUnwritten { task_id: "t-refund".into(), reason: "No space left on device".into() });

    let packet = packet(&s, "t-refund", ExecutionRole::Implementer);
    assert!(packet.contains(&format!("could not write these approved spec files into the worktree yet: {PARTIAL_PATH} (No space left on device)")), "{packet}");
}

// spec: stage-handover/packet/blocked-findings-whole
#[test]
fn an_implementer_gets_why_a_validator_could_not_deliver_validated_work() {
    let mut s = authoring("t-refund", "Let customers get part of an order refunded");
    propose(&mut s, "t-refund", SpecMode::Uncommitted, &[(PARTIAL_PATH, PARTIAL)]);
    approve(&mut s, "t-refund", PLAN);
    hand_over(&mut s, "t-refund", "b", 2);
    let items = |round: u32| vec![ValidationItem { subject: "billing/unit".into(), kind: ValidationKind::Suite, inputs: format!("sha256:unit-{round}") }];
    let findings = "The pull request conflicts with main in crates/billing/src/lib.rs";
    let mut generation = 2;
    for round in 1..=2 {
        let implementer = assigned(&s, "t-refund");
        must(&mut s, implementer, Command::ReadyForValidation { pull_request: None, task_id: "t-refund".into(), head: HEAD.into(), items: items(round), scope: vec![], unpassed: vec![], own_decisions: None, language: None });
        generation += 1;
        hand_over(&mut s, "t-refund", &format!("v{generation}"), generation);
        let validator = node(&format!("v{generation}"));
        must(&mut s, validator.clone(), Command::RecordValidation { task_id: "t-refund".into(), subject: "billing/unit".into(), check: ValidationKind::Suite,
            verdict: ValidationVerdict::Met, reasoning: None, nearest_wrong: None, output: Some("12 passed".into()), evidence: vec![], inputs: items(round)[0].inputs.clone(), listed: None, head: None });
        must(&mut s, validator, Command::EndValidation { task_id: "t-refund".into(), findings: (if round == 2 { findings } else { "The ledger of musts is missing" }).into() });
        generation += 1;
        hand_over(&mut s, "t-refund", &format!("i{generation}"), generation);
    }
    let packet = packet(&s, "t-refund", ExecutionRole::Implementer);
    assert!(packet.contains(findings), "the findings go whole: {packet}");
    assert!(packet.contains("Every validation of round 2 is met and stays recorded"), "{packet}");
    let steps = ["Resolve what blocks the delivery", "commit and push", "spec_validate", "When it lists something, call ready_for_validation", "When it lists nothing, deliver with present_result"];
    let at: Vec<usize> = steps.iter().map(|step| packet.find(step).unwrap_or_else(|| panic!("the packet says «{step}»: {packet}"))).collect();
    assert!(at.windows(2).all(|pair| pair[0] < pair[1]), "the steps come in order: {packet}");
    assert!(!packet.contains("sent your work back"), "a blocked round is not a failed one: {packet}");
}

/// A task in stages whose validator `c` delivered `owner/app#5`, merged since, and found then that
/// the work lacks something: with `unmet`, after recording the suite as not met.
fn lacking_after_the_merge(unmet: bool) -> DomainState {
    let mut s = authoring("t-refund", "Let customers get part of an order refunded");
    propose(&mut s, "t-refund", SpecMode::Uncommitted, &[(PARTIAL_PATH, PARTIAL)]);
    approve(&mut s, "t-refund", PLAN);
    hand_over(&mut s, "t-refund", "b", 2);
    let implementer = assigned(&s, "t-refund");
    must(&mut s, implementer.clone(), Command::RegisterPr { task_id: "t-refund".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "owner/app".into(), number: 5,
        head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
    let unit = ValidationItem { subject: "billing/unit".into(), kind: ValidationKind::Suite, inputs: "sha256:unit".into() };
    must(&mut s, implementer, Command::ReadyForValidation { pull_request: None, task_id: "t-refund".into(), head: HEAD.into(), items: vec![unit.clone()], scope: vec![], unpassed: vec![], own_decisions: None, language: None });
    hand_over(&mut s, "t-refund", "c", 3);
    let record = |verdict| Command::RecordValidation { task_id: "t-refund".into(), subject: unit.subject.clone(), check: unit.kind, verdict, reasoning: None, nearest_wrong: None,
        output: Some("12 ran".into()), evidence: vec![], inputs: unit.inputs.clone(), listed: None, head: None };
    must(&mut s, node("c"), record(ValidationVerdict::Met));
    s.tasks.get_mut(&task_id("t-refund")).unwrap().validation.current_mut().unwrap().state = RoundState::Delivered;
    must(&mut s, Actor::System, Command::ObservePrState { pr_id: "pr".into(), head: HEAD.into(), base: "main".into(), state: PrState::Merged, merged_head: Some(HEAD.into()) });
    if unmet {
        must(&mut s, node("c"), record(ValidationVerdict::Unmet));
    }
    must(&mut s, node("c"), Command::EndValidation { task_id: "t-refund".into(), findings: "Nothing tests a refund after midnight".into() });
    s
}

// spec: merged-delivery/merged-delivery/what-merged-work-lacks-goes-to-an-implementer-without-a-card
#[test]
fn an_implementer_of_merged_work_gets_the_findings_and_is_asked_for_a_new_pull_request() {
    let packet = packet(&lacking_after_the_merge(false), "t-refund", ExecutionRole::Implementer);
    for wanted in ["owner/app#5 is merged", "Nothing tests a refund after midnight", "in a new pull request", "start a new branch from it as it is now", "register_pr", "ready_for_validation"] {
        assert!(packet.contains(wanted), "the packet says «{wanted}»: {packet}");
    }
    assert!(!packet.contains("Resolve what blocks the delivery"), "nothing of it is left to deliver: {packet}");
}

// spec: merged-delivery/merged-delivery/a-check-that-fails-after-the-merge-is-recorded-and-goes-with-the-findings
#[test]
fn an_implementer_of_merged_work_is_told_the_check_that_failed_after_the_merge() {
    let packet = packet(&lacking_after_the_merge(true), "t-refund", ExecutionRole::Implementer);
    assert!(packet.contains("`billing/unit`") && packet.contains("Nothing tests a refund after midnight"), "{packet}");
}

/// A task in stages whose validators failed `rounds` rounds in a row with `billing.partial/part`
/// unmet, its implementer at work again.
fn failed_rounds(rounds: u32) -> DomainState {
    let mut s = authoring("t-refund", "Let customers get part of an order refunded");
    propose(&mut s, "t-refund", SpecMode::Uncommitted, &[(PARTIAL_PATH, PARTIAL)]);
    approve(&mut s, "t-refund", PLAN);
    hand_over(&mut s, "t-refund", "b", 2);
    let part = |round: u32| ValidationItem { subject: "billing.partial/part".into(), kind: ValidationKind::Adequate, inputs: format!("sha256:part-{round}") };
    let mut generation = 2;
    for round in 1..=rounds {
        let implementer = assigned(&s, "t-refund");
        must(&mut s, implementer, Command::ReadyForValidation { pull_request: None, task_id: "t-refund".into(), head: HEAD.into(), items: vec![part(round)], scope: vec![], unpassed: vec![], own_decisions: None, language: None });
        generation += 1;
        hand_over(&mut s, "t-refund", &format!("v{generation}"), generation);
        let validator = node(&format!("v{generation}"));
        must(&mut s, validator.clone(), Command::RecordValidation { task_id: "t-refund".into(), subject: "billing.partial/part".into(), check: ValidationKind::Adequate,
            verdict: ValidationVerdict::Unmet, reasoning: Some("The test refunds 30 EUR, not 10 EUR".into()), nearest_wrong: None, output: None, evidence: vec![], inputs: part(round).inputs, listed: None, head: None });
        must(&mut s, validator, Command::EndValidation { task_id: "t-refund".into(), findings: "The refunded amount is never checked".into() });
        generation += 1;
        hand_over(&mut s, "t-refund", &format!("i{generation}"), generation);
    }
    s
}

// spec: stage-handover/repeated-failure/second-failure-named
#[test]
fn a_scenario_unmet_in_two_rounds_is_named_with_the_way_out() {
    let twice = packet(&failed_rounds(2), "t-refund", ExecutionRole::Implementer);

    assert!(twice.contains("billing.partial/part failed in rounds 1 and 2"), "{twice}");
    assert!(twice.contains("ready_for_validation is refused until you ask for a change of specs with request_spec_change, or ask the user with ask"), "{twice}");
    let once = packet(&failed_rounds(1), "t-refund", ExecutionRole::Implementer);
    assert!(!once.contains("failed in rounds"), "one failed round names no repeated failure: {once}");
}

// spec: stage-handover/repeated-failure/rule-clash-says-ask
#[test]
fn every_packet_of_work_sent_back_says_what_to_do_when_a_scenario_clashes_with_a_rule() {
    let packet = packet(&failed_rounds(1), "t-refund", ExecutionRole::Implementer);

    assert!(packet.contains("When a scenario asks for something a rule of the repository forbids"), "{packet}");
    assert!(packet.contains("do not try another way: ask for a change of specs with request_spec_change, or ask the user with ask"), "{packet}");
    assert!(packet.contains("A scenario a validator finds unmet in two rounds is the same case: ready_for_validation is then refused with repeated_failure"), "{packet}");
}

// spec: stage-handover/repeated-failure/suites-before-asking
#[test]
fn the_packet_says_to_pass_the_suites_before_asking_for_validation() {
    let packet = packet(&failed_rounds(1), "t-refund", ExecutionRole::Implementer);

    let steps = ["Before ready_for_validation", "call spec_run without a component", "on the final commit you hand over",
        "commit the ledger entries it writes"];
    let at: Vec<usize> = steps.iter().map(|step| packet.find(step).unwrap_or_else(|| panic!("the packet says «{step}»: {packet}"))).collect();
    assert!(at.windows(2).all(|pair| pair[0] < pair[1]), "in order: {packet}");
    assert!(!packet.contains("spec_run legacy") && !packet.contains("spec_run with `component`"), "no run by hand of one component at a time: {packet}");
}

#[test]
fn in_a_project_probata_reads_the_packets_commit_nothing_of_the_ledger() {
    let mut s = failed_rounds(1);
    s.tasks.get_mut(&TaskId::from("t-refund")).unwrap().specs.approved.as_mut().unwrap().dirs.probata = true;

    let implementer = packet(&s, "t-refund", ExecutionRole::Implementer);

    assert!(implementer.contains("call spec_run without a component on the final commit you hand over") && implementer.contains("there is nothing to commit"), "{implementer}");
    assert!(!implementer.contains("commit the ledger entries"), "{implementer}");
    let person = ValidationItem { subject: "billing/refund-screen [capture]".into(), kind: ValidationKind::Person, inputs: "sha256:look".into() };
    let agent = assigned(&s, "t-refund");
    must(&mut s, agent, Command::ReadyForValidation { pull_request: None, task_id: "t-refund".into(), head: HEAD.into(), items: vec![person], scope: vec![], unpassed: vec![], own_decisions: None, language: None });
    let validator = packet(&s, "t-refund", ExecutionRole::Validator);
    assert!(validator.contains("nothing is committed after validating") && validator.contains("ask and judges") && !validator.contains("only the ledger may change"), "{validator}");
}

/// A task in stages whose implementer `b` delivered its work, which then came back as `how` says.
fn returned(how: Instruction, merge_failure: Option<MergeFailure>) -> DomainState {
    let mut s = authoring("t-refund", "Let customers get part of an order refunded");
    approve(&mut s, "t-refund", PLAN);
    hand_over(&mut s, "t-refund", "b", 2);
    let targets = vec![DeliveryTarget::Text { text: "Done".into() }];
    must(&mut s, node("b"), Command::PresentResult { attachments: vec![], task_id: "t-refund".into(), interaction_id: "result-1".into(), body: "Partial refunds work".into(),
        targets: targets.clone(), is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the result", &[], true),
        checklist: vec![ChecklistMark { item: "1".into(), evidence: vec![Evidence { kind: EvidenceKind::Commit, value: HEAD.into(), detail: None }] }] });
    let by = if how == Instruction::Changes { user() } else { Actor::System };
    must(&mut s, by, Command::SubmitFeedback { attachments: vec![], presentation_id: "result-1".into(), targets, body: "Refund to the original card".into(), instruction: how, merge_failure });
    s
}

#[test]
fn the_packet_of_an_implementer_started_for_work_that_came_back_says_what_came_back() {
    for (how, merge_failure, came) in [
        (Instruction::Changes, None, "The user asked for changes on the delivered work."),
        (Instruction::Conflicts, None, "Alondra found conflicts between the delivered pull request and its base branch."),
        (Instruction::Conflicts, Some(MergeFailure { number: 7, reason: "review required".into() }), "Alondra could not merge pull request #7: review required."),
    ] {
        let s = returned(how, merge_failure);
        assert_eq!(s.tasks[&task_id("t-refund")].stages.handover.as_ref().map(|handover| handover.cause.clone()), Some(HandoverCause::WorkReturned));
        let packet = packet(&s, "t-refund", ExecutionRole::Implementer);
        assert!(packet.contains("## Delivered work came back") && packet.contains("You start a new session for this round"), "{packet}");
        assert!(packet.contains(came) && packet.contains("«Refund to the original card»"), "{came}: {packet}");
        assert!(packet.contains("deliver it again with present_result"), "{packet}");
        assert!(!packet.contains("The validated delivery came back"), "no validator delivered it: {packet}");
    }
}

#[test]
fn the_packet_of_a_validator_started_because_the_pull_request_moved_names_the_new_commit() {
    const MOVED: &str = "2222222222222222222222222222222222222222";
    let mut s = authoring("t-refund", "Let customers get part of an order refunded");
    approve(&mut s, "t-refund", PLAN);
    hand_over(&mut s, "t-refund", "b", 2);
    let item = ValidationItem { subject: "billing/unit".into(), kind: ValidationKind::Suite, inputs: "sha256:unit".into() };
    must(&mut s, node("b"), Command::ReadyForValidation { pull_request: None, task_id: "t-refund".into(), head: HEAD.into(), items: vec![item], scope: vec![], unpassed: vec![], own_decisions: None, language: None });
    let task = s.tasks.get_mut(&task_id("t-refund")).unwrap();
    let round = task.validation.current_mut().unwrap();
    round.head = MOVED.into();
    task.stages.handover = Some(StageHandover { to: ExecutionRole::Validator, cause: HandoverCause::HeadMoved { round: 1 }, transition: None, attempts: 0, refused: false });
    let packet = packet(&s, "t-refund", ExecutionRole::Validator);
    assert!(packet.contains("## The validated pull request moved") && packet.contains(&format!("received commit {MOVED}")), "{packet}");
    assert!(packet.contains(&format!("Validate commit {MOVED}")) && packet.contains("end the round with end_validation"), "{packet}");
}

/// The agent that works on `task` now.
fn assigned(s: &DomainState, task: &str) -> Actor {
    Actor::Agent { agent_id: s.tasks[&task_id(task)].agent_id.clone().expect("an agent works on the task") }
}

// ---- What a validator starts from ----

fn told(s: &mut DomainState, input: &str, text: &str) {
    s.lifecycle_journal.get_mut(&task_id("t-refund")).unwrap().push(LifecycleRecord::Told { input: input.into(), text: Some(text.into()), answers: None });
}

fn listed(subject: String, kind: ValidationKind) -> ValidationItem {
    let inputs = format!("sha256:{subject}");
    ValidationItem { subject, kind, inputs }
}

/// Why a validator could not run its checks, in 2,160 characters.
fn long_explanation() -> String {
    format!("{}.", &"The simulator never started. ".repeat(75)[..2_159])
}

/// The implementer at work hands `head` over and a new validator takes the round, as `generation`.
fn validating(s: &mut DomainState, head: &str, items: Vec<ValidationItem>, generation: u64) -> Actor {
    let implementer = assigned(s, "t-refund");
    must(s, implementer, Command::ReadyForValidation { pull_request: None, task_id: "t-refund".into(), head: head.into(), items, scope: vec![], unpassed: vec![], own_decisions: None, language: None });
    let validator = format!("v{generation}");
    hand_over(s, "t-refund", &validator, generation);
    node(&validator)
}

/// A task in stages with an approved plan and an approved spec, its implementer `b` at work.
fn implementing() -> DomainState {
    let mut s = authoring("t-refund", "Let customers get part of an order refunded");
    propose(&mut s, "t-refund", SpecMode::Committed, &[(PARTIAL_PATH, PARTIAL)]);
    approve(&mut s, "t-refund", PLAN);
    written(&mut s, "t-refund");
    hand_over(&mut s, "t-refund", "b", 2);
    s
}

// spec: stage-handover/validator/only-the-commit-and-the-specs
#[test]
fn a_validator_gets_the_commit_the_approved_specs_and_how_to_validate() {
    let mut s = authoring("t-refund", "Let customers get part of an order refunded");
    propose(&mut s, "t-refund", SpecMode::Committed, &[(PARTIAL_PATH, PARTIAL)]);
    approve(&mut s, "t-refund", PLAN);
    written(&mut s, "t-refund");
    told(&mut s, "cents", "Use cents, not floats");
    hand_over(&mut s, "t-refund", "i2", 2);
    let zero = format!("{PARTIAL}\n  @id:zero\n  Scenario: Nothing to refund\n    Given a paid order of 30 EUR\n    When 0 EUR are refunded\n    Then the refund is refused\n");
    let generation = change(&mut s, 2, "a1", "Zero refunds need a rule", &zero, Some("approve"), "Yes, refuse zero");
    let said = ["Let customers get part of an order refunded", "Use cents, not floats", "Zero refunds need a rule", "Yes, refuse zero"];
    let implementer = packet(&s, "t-refund", ExecutionRole::Implementer);
    let record = file(&s, "t-refund", RECORD_FILE);
    for said in said {
        assert!(implementer.contains(said) || record.contains(said), "the task holds «{said}»");
    }

    validating(&mut s, HEAD, vec![listed("billing.partial/part".into(), ValidationKind::Adequate)], generation + 1);

    let packet = packet(&s, "t-refund", ExecutionRole::Validator);
    for wanted in [WORKTREE, "on branch refunds", HEAD, PARTIAL_PATH, "spec-validation", "record_validation", "present_result", "end_validation",
        "present_result names the points of the approved plan that need evidence"] {
        assert!(packet.contains(wanted), "{wanted}: {packet}");
    }
    for absent in said.into_iter().chain(["- [ ] Refund any amount up to what is left", PLAN_FILE, RECORD_FILE]) {
        assert!(!packet.contains(absent), "{absent}: {packet}");
    }
    assert_eq!(stage_files(&s, &s.tasks[&task_id("t-refund")], ExecutionRole::Validator), Ok(vec![]), "no file is written for it");
}

#[test]
fn a_validator_is_told_which_of_several_pull_requests_its_round_validates() {
    let other = "fedcba9876543210fedcba9876543210fedcba98";
    let mut s = implementing();
    for (number, head) in [(5, other), (6, HEAD)] {
        must(&mut s, node("b"), Command::RegisterPr { task_id: "t-refund".into(), pr_id: format!("github.com/owner/app#{number}").as_str().into(), host: "github.com".into(), repository: "owner/app".into(),
            number, head: head.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
    }

    validating(&mut s, HEAD, vec![listed("billing.partial/part".into(), ValidationKind::Adequate)], 3);

    let packet = packet(&s, "t-refund", ExecutionRole::Validator);
    assert!(packet.contains("This round validates pull request github.com/owner/app#6"), "{packet}");
}

#[test]
fn a_validator_reads_the_specs_a_project_keeps_out_of_the_repository_in_the_tasks_folder() {
    let mut s = authoring("t-refund", "Let customers get part of an order refunded");
    propose(&mut s, "t-refund", SpecMode::Uncommitted, &[(PARTIAL_PATH, PARTIAL)]);
    approve(&mut s, "t-refund", PLAN);
    let files = stage_files(&s, &s.tasks[&task_id("t-refund")], ExecutionRole::Validator).unwrap();
    assert_eq!(files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(), ["specs/specs/billing/partial.feature"], "the specs and neither the plan nor the record");
    let packet = packet(&s, "t-refund", ExecutionRole::Validator);
    assert!(packet.contains(&format!("{FOLDER}/specs/specs/billing/partial.feature")), "{packet}");
}

#[test]
fn a_validator_starts_though_alondra_lost_a_source_of_the_tasks_record() {
    let mut s = implementing();
    s.lifecycle_journal.get_mut(&task_id("t-refund")).unwrap().push(LifecycleRecord::Told { input: "lost".into(), text: None, answers: None });
    let task = &s.tasks[&task_id("t-refund")];
    assert!(stage_packet(&s, task, ExecutionRole::Implementer, WORKTREE, None, FOLDER).is_err(), "an implementer needs the whole record");
    assert!(stage_packet(&s, task, ExecutionRole::Validator, WORKTREE, None, FOLDER).is_ok());
}

// spec: stage-handover/validator/same-size-every-round
#[test]
fn what_a_validator_starts_from_does_not_grow_with_the_rounds() {
    let commit = |round: u32| format!("{round:040}");
    let mut s = implementing();
    let mut packets = vec![];
    let mut generation = 2;
    for round in 1..=3 {
        generation += 1;
        let inputs = format!("sha256:round-{round}");
        let checks = [("billing.partial/part", ValidationKind::Adequate), ("billing/unit", ValidationKind::Suite)];
        let items = checks.iter().map(|(subject, kind)| ValidationItem { subject: (*subject).into(), kind: *kind, inputs: inputs.clone() }).collect();
        let validator = validating(&mut s, &commit(round), items, generation);
        packets.push(packet(&s, "t-refund", ExecutionRole::Validator));
        let Some((subject, check)) = checks.get(round as usize - 1).filter(|_| round < 3) else { break };
        must(&mut s, validator.clone(), Command::RecordValidation { task_id: "t-refund".into(), subject: (*subject).into(), check: *check, verdict: ValidationVerdict::Unmet,
            reasoning: Some(format!("The test of round {round} refunds 30 EUR")), nearest_wrong: None, output: Some("1 failed".into()), evidence: vec![], inputs, listed: None, head: None });
        must(&mut s, validator, Command::EndValidation { task_id: "t-refund".into(), findings: format!("{round}").repeat(4_000) });
        told(&mut s, &format!("round-{round}"), &"r".repeat(100_000));
        generation += 1;
        hand_over(&mut s, "t-refund", &format!("i{generation}"), generation);
    }
    assert!(file(&s, "t-refund", RECORD_FILE).len() > 200_000, "the task's record grew");
    let as_first = packets[2].replace(&commit(3), &commit(1)).replace("## Round 3 of validation", "## Round 1 of validation");
    assert_eq!(as_first, packets[0]);
}

// spec: stage-handover/validator/earlier-reasons-left-out
#[test]
fn a_validator_that_takes_over_a_round_gets_how_many_checks_are_left_and_not_why() {
    let mut s = implementing();
    let items: Vec<ValidationItem> = (0..1_639).map(|at| listed(format!("billing/rule-{at} [unit]"), ValidationKind::Suite)).collect();
    let validator = validating(&mut s, HEAD, items.clone(), 3);
    for item in &items[..6] {
        must(&mut s, validator.clone(), Command::RecordValidation { task_id: "t-refund".into(), subject: item.subject.clone(), check: item.kind, verdict: ValidationVerdict::Met,
            reasoning: None, nearest_wrong: None, output: Some("1 passed".into()), evidence: vec![], inputs: item.inputs.clone(), listed: None, head: None });
    }
    let explanation = long_explanation();
    must(&mut s, validator, Command::EndValidation { task_id: "t-refund".into(), findings: explanation.clone() });
    hand_over(&mut s, "t-refund", "v4", 4);

    let packet = packet(&s, "t-refund", ExecutionRole::Validator);
    assert!(packet.contains("1633 of the 1639 checks of this round are left to run"), "{packet}");
    assert!(!packet.contains("The simulator never started"), "{packet}");
    assert!(packet.len() < 30_000, "{} bytes", packet.len());
}

// spec: stage-handover/validator/long-list-by-count
#[test]
fn a_long_list_of_checks_is_named_up_to_100_with_the_judgments_first() {
    let mut s = implementing();
    let mut items: Vec<ValidationItem> = (0..4_996).map(|at| listed(format!("billing/rule-{at} [unit]"), ValidationKind::Suite)).collect();
    items.extend((0..4).map(|at| listed(format!("billing/screen-{at} [capture]"), ValidationKind::Judged)));
    validating(&mut s, HEAD, items, 3);

    let packet = packet(&s, "t-refund", ExecutionRole::Validator);
    let named: Vec<&str> = packet.lines().filter(|line| line.starts_with("- billing/")).collect();
    assert_eq!(named.len(), 100, "{packet}");
    assert!(named[..4].iter().all(|line| line.contains("/screen-")), "the judgments come first: {named:?}");
    assert_eq!(named.iter().filter(|line| line.contains("/rule-")).count(), 96);
    assert!(packet.contains("4900 more are not validated: spec_validate lists them"), "{packet}");
}

// spec: stage-handover/packet/shared-explanation-once
#[test]
fn an_explanation_several_checks_share_is_said_once_to_the_implementer() {
    let mut s = implementing();
    let items: Vec<ValidationItem> = (0..1_633).map(|at| listed(format!("billing/rule-{at} [unit]"), ValidationKind::Suite)).collect();
    let explanation = long_explanation();
    let first = validating(&mut s, HEAD, items.clone(), 3);
    must(&mut s, first, Command::EndValidation { task_id: "t-refund".into(), findings: explanation.clone() });
    hand_over(&mut s, "t-refund", "v4", 4);
    must(&mut s, node("v4"), Command::EndValidation { task_id: "t-refund".into(), findings: explanation.clone() });
    hand_over(&mut s, "t-refund", "i5", 5);

    let packet = packet(&s, "t-refund", ExecutionRole::Implementer);
    assert_eq!(packet.matches(&explanation).count(), 1, "{} bytes", packet.len());
    for item in &items {
        assert!(packet.contains(&format!("`{}`", item.subject)), "{}", item.subject);
    }
}

// ---- What the stage handover may reach ----

/// Each file the component owns, by its path in the repository.
const OWNED: [(&str, &str); 2] = [
    ("crates/engine-kernel-api/src/stage_packet.rs", include_str!("stage_packet.rs")),
    ("crates/store/src/context_handoff.rs", include_str!("../../store/src/context_handoff.rs")),
];

// spec: stage-handover/boundary/reaches-nothing-outside
#[test]
fn the_packet_and_its_budget_never_reach_the_disk_the_network_a_program_or_a_thread() {
    for (path, source) in OWNED {
        for reached in ["std::fs", "std::process", "std::net", "std::thread"] {
            assert!(!source.contains(reached), "{path} uses {reached}");
        }
    }
}


/// The staged task whose implementer handed its work over saying two decisions.
fn handed_over_saying() -> DomainState {
    let mut s = authoring("t-refund", "Let customers get part of an order refunded");
    propose(&mut s, "t-refund", SpecMode::Uncommitted, &[(PARTIAL_PATH, PARTIAL)]);
    approve(&mut s, "t-refund", PLAN);
    hand_over(&mut s, "t-refund", "b", 2);
    let list = [("The button says refund all", "The plan gave no text"), ("The history shows 20 refunds", "Opening all was slow")]
        .map(|(what, why)| alondra_domain_model::OwnDecision { what: what.into(), why: why.into(), departs_from_plan: false, pr: None });
    must(&mut s, node("b"), Command::ReadyForValidation { pull_request: None, task_id: "t-refund".into(), head: HEAD.into(), items: vec![ValidationItem { subject: "billing/unit".into(), kind: ValidationKind::Suite, inputs: "sha256:unit".into() }], scope: vec![], unpassed: vec![], own_decisions: Some(list.to_vec()), language: None });
    hand_over(&mut s, "t-refund", "v", 3);
    s
}
const SAID: [&str; 4] = ["The button says refund all", "The plan gave no text", "The history shows 20 refunds", "Opening all was slow"];

// spec: delivery-card/own-decisions/validator-never-sees-it
#[test]
fn a_validator_starts_without_a_word_of_what_the_implementer_decided() {
    let packet = packet(&handed_over_saying(), "t-refund", ExecutionRole::Validator);
    for said in SAID {
        assert!(!packet.contains(said), "{said}: {packet}");
    }
}

// spec: delivery-card/own-decisions/returned-work
#[test]
fn whoever_takes_returned_work_over_gets_the_list_and_is_told_to_answer_again() {
    let mut sent_back = handed_over_saying();
    must(&mut sent_back, node("v"), Command::EndValidation { task_id: "t-refund".into(), findings: "The test is skipped".into() });
    let mut asked_by_the_user = handed_over_saying();
    let task = asked_by_the_user.tasks.get_mut(&"t-refund".into()).unwrap();
    task.validation.current_mut().unwrap().state = RoundState::Delivered;
    task.stages.handover = Some(alondra_domain_model::StageHandover { to: ExecutionRole::Implementer, cause: HandoverCause::WorkReturned, transition: None, attempts: 0, refused: false });
    for s in [&sent_back, &asked_by_the_user] {
        let packet = packet(s, "t-refund", ExecutionRole::Implementer);
        for said in SAID {
            assert!(packet.contains(said), "{said}: {packet}");
        }
        assert!(packet.contains("send in own_decisions the ones that still hold together with your own"), "{packet}");
    }
}
