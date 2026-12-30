// implements: task-flow
use super::*;
use super::super::approval_packet::{answer_change, approve_plan, authoring, hand_over, implementing, implementing_with, must, node, started, user, written, TASK};
use crate::spec_checks;
use alondra_core::text::Lang;
use alondra_domain_model::person_judgment::JudgedRule;
use alondra_domain_model::specs::{DecisionFields, Overlay, SpecDirs, SpecFile, SpecLevel, SpecMode};
use alondra_domain_model::{CommandEnvelope, PROTOCOL_VERSION};
use alondra_domain_rules::Apply as _;
use alondra_engine_ports::probata_reading::{ProbataCheck, ProbataProblem, ProbataRule};

mod branch_update_tests;
mod kept_components_tests;
mod probata_delivery_tests;
mod spec_proposals_tests;
mod task_specs_screen_tests;
mod validation_verdicts_tests;

const BY_PROBATA: &str = "format = 2\n\n[specs]\nenabled = true\nengine = 'probata'\nignore = ['Cargo.lock']\n";
const METHODS: &str = "[runner.unit]\npath = 'tools/runner.sh'\n";
const BILLING: &str = "specs/billing/billing.feature";
const REFUNDS: &str = "Feature: Billing\n\n  @unit @agent\n  Scenario: Refund what is left\n    Given a paid order of 30 EUR with 18 EUR refunded\n    When the rest is refunded\n    Then the customer receives 12 EUR\n";
const TEST_FILE: &str = "tests/refund_test.rs";
const LEFT: &str = "billing/refund-what-is-left [unit]";
const REVIEW: &str = "billing/refund-what-is-left [agent]";
const FULL: &str = "billing/refund-in-full [unit]";
const LOOK: &str = "billing/refund-screen [capture]";
const CAPTURE: &str = "captures/refund.png";

fn project() -> Tree {
    Tree(BTreeMap::new()).with("alondra.toml", BY_PROBATA).with("specs/probata.toml", METHODS).with(BILLING, REFUNDS)
        .with("src/billing/refund.rs", "pub fn refund() {}\n").with("Cargo.lock", "version = 4\n")
}

/// A check at its fingerprint, whose result `origin` holds once it has one.
fn one(subject: &str, kind: ProbataKind, state: ProbataState) -> ProbataCheck {
    ProbataCheck { subject: subject.into(), rule: subject.split(" [").next().unwrap().into(), kind, state, fingerprint: Some(format!("sha256:{subject}")),
        by_person: subject == LOOK, evidence: vec![], shared: Some(state == ProbataState::Valid) }
}

fn left(state: ProbataState) -> ProbataCheck { one(LEFT, ProbataKind::Test, state) }
fn review(state: ProbataState) -> ProbataCheck { one(REVIEW, ProbataKind::Judgment, state) }
fn look(state: ProbataState) -> ProbataCheck {
    ProbataCheck { evidence: vec![CAPTURE.into()], ..one(LOOK, ProbataKind::Judgment, state) }
}

fn of(checks: Vec<ProbataCheck>) -> ProbataReading {
    ProbataReading { checks, ..Default::default() }
}

fn all_valid() -> ProbataReading {
    of(vec![left(ProbataState::Valid), review(ProbataState::Valid)])
}

/// The project with the commit `1` of the task, which adds the test of the rule, read as `found`.
fn at_c1(found: ProbataReading) -> (Repo, String) {
    let repo = Repo::new(project());
    let c1 = repo.commit('1', project().with(TEST_FILE, "fn refunds_what_is_left() {}\n"));
    repo.read_as(&c1, found);
    (repo, c1)
}

fn ready(repo: &Repo, state: &DomainState) -> Result<(String, Vec<alondra_domain_model::ValidationItem>), DomainError> {
    let mut command = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: String::new(), items: vec![], scope: vec![], unpassed: vec![], own_decisions: None, language: None };
    stamp_with(repo, &CommitReadings::default(), state, &mut command, &Tips::new())?;
    let Command::ReadyForValidation { head, mut items, .. } = command else { unreachable!() };
    items.sort_by(|a, b| a.subject.cmp(&b.subject));
    Ok((head, items))
}

fn refused_ready(found: ProbataReading) -> DomainError {
    let (repo, _) = at_c1(found);
    ready(&repo, &state_with(task(ExecutionRole::Implementer))).unwrap_err()
}

/// A validator's task whose round at `head` lists every check of `found`, each recorded met
/// unless it is one of `pending`.
fn round_at(head: &str, found: &ProbataReading, pending: &[&str]) -> DomainState {
    let mut task = task(ExecutionRole::Validator);
    let listed: Vec<_> = found.checks.iter().filter_map(|check| found.item(&check.subject)).collect();
    for item in listed.iter().filter(|item| !pending.contains(&item.subject.as_str())) {
        task.validation.records.push(recorded(&item.subject, item.kind, &item.inputs));
    }
    let items = listed.into_iter().map(|item| RoundItem { state: if pending.contains(&item.subject.as_str()) { ValidationState::Running } else { ValidationState::Met },
        subject: item.subject, kind: item.kind, inputs: item.inputs, reason: None, rejected: false }).collect();
    task.validation.rounds.push(ValidationRound { number: 1, head: head.into(), implemented: head.into(), pr: None, items, own_decisions: None, scope: vec![], state: RoundState::Validating, generation: Some(3), findings: None, retried: false, returned: false });
    state_with(task)
}

fn recorded(subject: &str, kind: ValidationKind, inputs: &str) -> ValidationRecord {
    ValidationRecord { subject: subject.into(), kind, inputs: inputs.into(), verdict: ValidationVerdict::Met, round: 1, generation: 3, reasoning: Some("The refund screen shows what is left".into()),
        nearest_wrong: None, output: None, evidence: vec![], revision: 1 }
}

/// What the validator is answered when it presents its pull request at `head`.
fn deliver(repo: &Repo, state: DomainState, head: &str) -> Result<(), DomainError> {
    presenting(repo, with_pr(state, "ana/app", 12, head))
}

fn assert_refused(refused: Result<(), DomainError>, code: &str, names: &[&str]) {
    let refused = refused.expect_err("the delivery is refused");
    assert_eq!(refused.code, code, "{}", refused.message);
    for name in names {
        assert!(refused.message.contains(name), "the refusal says «{name}»: {}", refused.message);
    }
}

/// More checks than the 1612 a pull request that touched a file every test reads left here.
fn every_check_of_a_large_project() -> ProbataReading {
    of((0..2100).map(|n| one(&format!("billing/rule-{n} [unit]"), ProbataKind::Test, ProbataState::Valid)).chain([review(ProbataState::Valid)]).collect())
}

const TWICE: &str = "billing/refund-twice [agent]";
const TWICE_SCENARIO: &str = "\n  @agent\n  Scenario: Refund twice\n    Given a paid order of 30 EUR with 30 EUR refunded\n    When it is refunded again\n    Then nothing is refunded\n";
const TWICE_CODE: &str = concat!("// ", "implements: billing/refund-twice\npub fn refund_twice() {}\n");

/// The user approved the feature the branch holds, with the scenario it adds.
fn approve_twice(state: &mut DomainState, feature: &str) {
    let task = state.tasks.get_mut(&TaskId::from("t")).unwrap();
    let files = [(BILLING.to_owned(), Some(feature.into()))].into();
    let before = BTreeMap::from([(BILLING.to_owned(), Some(REFUNDS.to_owned().into()))]);
    task.specs.approve(&"plan".into(), 1, SpecLevel::Light, &files, &alondra_domain_model::SpecCheck { before, ..by_probata() });
    task.specs.approved.as_mut().unwrap().unwritten.clear();
}

/// The task in `role` whose round at `c1` rejected the test of the rule and ended as failed.
fn after_rejecting(role: ExecutionRole, c1: &str) -> DomainState {
    let mut state = round_at(c1, &all_valid(), &[]);
    let task = state.tasks.get_mut(&TaskId::from("t")).unwrap();
    task.stages.runs.last_mut().unwrap().role = Some(role);
    let round = task.validation.current_mut().unwrap();
    round.state = RoundState::Failed;
    for item in round.items.iter_mut().filter(|item| item.subject == LEFT) {
        (item.state, item.rejected) = (ValidationState::Unmet, true);
    }
    let rejected = ValidationRecord { verdict: ValidationVerdict::Unmet, ..recorded(LEFT, ValidationKind::Check, &format!("sha256:{LEFT}")) };
    task.validation.push_record(rejected);
    state
}

/// The two ways the worktree is not exactly at `c1`, each with what its refusal names.
fn away_from(repo: &Repo, c1: &str) -> [(fn(&Repo), String); 2] {
    repo.forks.lock().unwrap().insert((sha('0'), c1.to_owned()), sha('0'));
    [(|repo| repo.dirty.lock().unwrap().push(TEST_FILE.into()), TEST_FILE.into()),
     (|repo| { repo.dirty.lock().unwrap().clear(); repo.check_out(&sha('0')) }, sha('0'))]
}

/// A task whose own worktree is at `c1`, with `ana/app#12` at `c1` and `ana/app#13` at `c2`.
fn two_pull_requests() -> (Repo, DomainState, String, String) {
    let (repo, c1) = at_c1(all_valid());
    let c2 = repo.commit('2', project().with("tests/other_refund_test.rs", "fn refunds_again() {}\n"));
    repo.read_as(&c2, all_valid());
    repo.forks.lock().unwrap().insert((c2.clone(), c1.clone()), sha('0'));
    repo.origins.lock().unwrap().insert(PathBuf::from("/worktree"), "ana/app".into());
    repo.check_out(&c1);
    let state = with_pr(with_pr(round_at(&c1, &all_valid(), &[]), "ana/app", 12, &c1), "ana/app", 13, &c2);
    (repo, state, c1, c2)
}

/// A task without stages, validating its own work, presents the head the merge queue made of its
/// pull request, read as `found`.
fn presented_at_the_updated_head(found: ProbataReading) -> Result<(), DomainError> {
    let (repo, head) = at_c1(found);
    let mut state = round_at(&head, &all_valid(), &[]);
    state.tasks.get_mut(&TaskId::from("t")).unwrap().stages = Default::default();
    deliver(&repo, state, &head)
}

fn by_probata() -> alondra_domain_model::SpecCheck {
    alondra_domain_model::SpecCheck { mode: SpecMode::Committed, dirs: SpecDirs { specs: "specs".into(), probata: true, ..Default::default() }, ..Default::default() }
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x01\x86\0\0\x03\x4c\x08\x06\0\0\0";

fn asking(judges: &str) -> Command {
    Command::AskJudgment { interaction_id: "judge-1".into(), scope: Scope::Task { task_id: "t".into() }, judges: judges.into(), blocking: true, why: String::new(), language: None, replaces: None,
        asked: Some(JudgedRule { subject: judges.into(), title: "An agent's words".into(), ..Default::default() }), head: None }
}

fn screen_at_c1() -> (Repo, String, ProbataReading) {
    let mut found = of(vec![left(ProbataState::Valid), look(ProbataState::Pending)]);
    found.rules = vec![ProbataRule { id: "billing/refund-screen".into(), path: BILLING.into(), title: "The refund screen shows what is left".into(), steps: vec!["Then it shows 12 EUR".into()],
        criteria: Some("The whole amount is readable".into()), tests: vec![] }];
    let repo = Repo::new(project());
    let c1 = repo.commit('1', project().with_bytes(CAPTURE, PNG.to_vec()));
    repo.read_as(&c1, found.clone());
    (repo, c1, found)
}

fn proposing(repo: &Repo, state: &mut DomainState, agent: &str, files: &[(&str, &str)], amendment: bool) -> Result<(), DomainError> {
    sending(repo, state, agent, files.iter().map(|(path, text)| SpecFile::of((*path).into(), Some((*text).into()))).collect(), amendment)
}

fn sending(repo: &Repo, state: &mut DomainState, agent: &str, files: Vec<SpecFile>, amendment: bool) -> Result<(), DomainError> {
    let changes = specs::proposal(SpecLevel::Light, &files).unwrap();
    let compared = if amendment { spec_checks::Compared::WithTheApproved } else { spec_checks::Compared::WithTheBase };
    let check = spec_checks::with_probata_map(repo, &NoImages, state, &TASK.into(), &changes, compared, spec_checks::read_with(repo, &NoImages, state, &TASK.into(), &changes)?)?;
    let command = if amendment { Command::ProposeAmendment { task_id: TASK.into(), amendment_id: "a1".into(), files, check, summary: serde_json::from_value(serde_json::json!({ "headline": "Refunds give back what is left", "why": "A refund never gives back more than the order cost", "language": "en", "blocks": [{ "kind": "text", "text": "A refund can be partial" }] })).ok() } } else { Command::ProposeSpecs { task_id: TASK.into(), level: SpecLevel::Light, files, check, summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) } };
    let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: "c-proposal".into(), expected_revision: state.revision, command };
    state.execute(&node(agent), &envelope).map(|_| ())
}

const DECISION: &str = "docs/decisions/keep-refunds.md";
const KEPT: &str = "---\nid: keep-refunds\nstatus: accepted\n---\n\n# Keep refunds\n";

/// A task that approved `DECISION` before its project moved to Probata, which keeps no
/// specs there, with the change of specs `a1` waiting for the author `a3` to draft it.
fn approved_before_probata() -> (Repo, DomainState) {
    let repo = Repo::new(project());
    let mut s = implementing_with(DECISION, KEPT);
    must(&mut s, node("i2"), Command::RequestSpecChange { task_id: TASK.into(), reason: "The project keeps no decisions there any more".into() });
    hand_over(&mut s, "a3", 3);
    (repo, s)
}

fn retiring(repo: &Repo, s: &mut DomainState, path: &str) -> Result<(), DomainError> {
    sending(repo, s, "a3", vec![SpecFile::of(path.into(), None)], true)
}

fn delivered(repo: &Repo, s: &DomainState) -> Result<(), DomainError> {
    spec_checks::delivery_refusal_with(repo, s, &TASK.into(), &[]).map_or(Ok(()), Err)
}

fn approved_file(s: &DomainState, path: &str) -> Option<specs::SpecContent> {
    s.tasks[&TaskId::from(TASK)].specs.approved.as_ref().unwrap().files[path].clone()
}

const PROBATA: &str = "specs/probata.toml";
const SCREEN: &str = "\n[runner.screen]\n";
const SPEED: &str = "[runner.speed]\n\n";

/// A task whose user approved the method `screen` in `PROBATA`, with a change of specs its
/// author `a3` has to draft, in a worktree up to date with a `main` that holds `methods`.
fn approved_a_method(methods: &str) -> (Repo, DomainState) {
    let repo = Repo::new(project());
    let mut s = authoring();
    proposing(&repo, &mut s, "a", &[(PROBATA, &format!("{METHODS}{SCREEN}"))], false).unwrap();
    approve_plan(&mut s);
    written(&mut s);
    hand_over(&mut s, "i2", 2);
    must(&mut s, node("i2"), Command::RequestSpecChange { task_id: TASK.into(), reason: "A refund of zero is not covered".into() });
    hand_over(&mut s, "a3", 3);
    let main = repo.commit('2', project().with(PROBATA, methods));
    repo.checkouts.lock().unwrap().insert("/worktree".into(), (main.clone(), main));
    (repo, s)
}

/// The pull request of the task with the approved method, merged.
fn merged_with_the_method(repo: &Repo, s: &mut DomainState) {
    let head = sha('1');
    repo.commits.lock().unwrap().insert(head.clone(), project().with(PROBATA, &format!("{METHODS}{SCREEN}")));
    let id = alondra_domain_model::PrId("github.com/ana/app#12".into());
    let state = alondra_domain_model::PrState::Merged;
    s.pull_requests.insert(id.clone(), PullRequest::registered(id.clone(), TASK.into(), "github.com".into(), "ana/app".into(), 12, head.clone(), "main".into(), state, Some(head), vec![alondra_domain_model::MergeMethod::Squash]));
    s.tasks.get_mut(&TaskId::from(TASK)).unwrap().pr_id = Some(id);
}

/// The text of `PROBATA` that Probata reads when `a3` proposes only `BILLING`.
fn methods_read(repo: &Repo, s: &mut DomainState) -> String {
    *repo.proposal.lock().unwrap() = Some(|commit, changes| {
        let read = Overlay { base: commit, changes, images: &NoImages }.read(PROBATA).unwrap();
        vec![ProbataProblem { path: PROBATA.into(), line: 1, code: "P113".into(), message: String::from_utf8(read).unwrap() }]
    });
    let changes = SpecFiles::from([(BILLING.to_owned(), Some(REFUNDS.into()))]);
    let read = spec_checks::read_with(repo, &NoImages, s, &TASK.into(), &changes).unwrap().problems.remove(0).message;
    *repo.proposal.lock().unwrap() = None;
    assert_eq!(proposing(repo, s, "a3", &[(BILLING, REFUNDS)], true), Ok(()));
    read
}

const OLD_RECORD: &str = "specs/billing/adr/refund-everything.md";
const RECORD: &str = "specs/billing/adr/refund-what-is-left.md";

fn deciding(id: &str, supersedes: &[&str]) -> DecisionFields {
    DecisionFields { id: id.into(), title: "Refund what is left".into(), context: "Orders grew".into(), decision: "Give back what is left".into(), consequences: "Partial refunds".into(),
        confirmation: "A test refunds twice".into(), supersedes: supersedes.iter().map(|old| (*old).to_owned()).collect() }
}

fn with_an_old_decision() -> Tree {
    project().with(OLD_RECORD, "+++\ntitle = \"Refund everything\"\ncomponent = \"billing\"\n+++\n")
}

/// The task of an author whose `decision`, over a commit that holds an older one, the user
/// answered with `option`.
fn decided(decision: DecisionFields, option: &str) -> DomainState {
    let repo = Repo::new(with_an_old_decision());
    let mut s = authoring();
    let head = repo.tree(&sha('0'));
    let (_, dirs) = specs::mode(&head).unwrap();
    let files = spec_checks::decision_files(&head, &dirs, &decision).unwrap();
    let read = spec_checks::read_with(&repo, &NoImages, &s, &TASK.into(), &files).unwrap();
    let check = spec_checks::with_probata_map(&repo, &NoImages, &s, &TASK.into(), &files, spec_checks::Compared::WithTheBase, read).unwrap();
    let summary = serde_json::from_value(serde_json::json!({ "headline": "Refunds give back what is left", "why": "Orders grew", "language": "en", "blocks": [{ "kind": "text", "text": "A refund can be partial" }] })).ok();
    must(&mut s, node("a"), Command::ProposeDecision { task_id: TASK.into(), decision, files, check, summary });
    let card = s.tasks[&TaskId::from(TASK)].specs.proposed_decisions[0].card.clone();
    assert!(!card.0.contains('/'), "a card's id is one segment of a path: {card}");
    must(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card, option_id: option.into(), inputs: Default::default() });
    s
}

#[test]
fn an_accepted_decision_joins_the_map_the_task_keeps() {
    let accepted = decided(deciding("billing/refund-what-is-left", &[]), alondra_domain_model::spec_card::APPROVE);
    let approved = accepted.tasks[&TaskId::from(TASK)].specs.approved.as_ref().unwrap();
    let kept = &approved.probata.as_ref().expect("the task keeps Probata's reading").read().views;
    assert_eq!((&kept["proposed"], &kept["base"]), (&serde_json::json!([RECORD]), &serde_json::json!(sha('0'))));
}

#[test]
fn a_decision_proposed_before_its_map_was_kept_is_still_read() {
    let stored = serde_json::json!({ "id": "keep-refunds", "title": "Keep refunds", "card": "spec-decision-t-keep-refunds", "files": {}, "mode": "committed" });
    let read: alondra_domain_model::specs::ProposedDecision = serde_json::from_value(stored).unwrap();
    assert_eq!((read.id.as_str(), read.probata), ("keep-refunds", None));
}

#[test]
fn a_record_goes_beside_the_specs_of_a_component_not_named_after_its_folder() {
    let head = project().with("specs/orders/parcels.feature", "Feature: Parcels\n");
    let (_, dirs) = specs::mode(&head).unwrap();
    let files = spec_checks::decision_files(&head, &dirs, &deciding("parcels/refund-what-is-left", &[])).unwrap();
    assert_eq!(files.keys().collect::<Vec<_>>(), ["specs/orders/adr/refund-what-is-left.md"]);
}

/// Each pull request of a task without stages, validated in the worktree on its branch.
mod round_of_a_pull_request;
