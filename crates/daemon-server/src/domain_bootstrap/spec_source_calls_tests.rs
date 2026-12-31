// implements: spec-proposals
//! A change of specs named by the files of the task's worktree, as the daemon takes it from a call:
//! the sources are read once, the map is measured, and the domain keeps what was read.
use super::*;
use alondra_domain_model::spec_summary::SpecSummary;
use alondra_domain_model::specs::{self, Files, SpecContent, SpecFile};
use alondra_domain_model::SavedSpecFile;
use alondra_domain_model::{CardKind, CardSpec, ContentKind, Hold, ProbataFile, SpecLevel, TaskId};
use alondra_engine_ports::probata_reading::{ProbataMapAsk, ProbataMapRead, ProbataProblem};
use alondra_engine_ports::spec_worktrees::{FileBytes, PersonJudgment, SpecSource, SpecWorktrees};
use std::collections::BTreeMap;
use std::path::Path;

#[path = "spec_source_calls_tests/node_calls_tests.rs"]
mod node_calls_tests;
#[path = "spec_source_calls_tests/pr_records_tests.rs"]
mod pr_records_tests;
#[path = "spec_source_calls_tests/spec_proposals_tests.rs"]
mod spec_proposals_tests;
#[path = "spec_source_calls_tests/spec_summaries_tests.rs"]
mod spec_summaries_tests;
#[path = "spec_source_calls_tests/task_specs_screen_tests.rs"]
mod task_specs_screen_tests;
#[path = "spec_source_calls_tests/validation_verdicts_tests.rs"]
mod validation_verdicts_tests;

const TASK: &str = "sources";
const SPEC: &str = "specs/billing/billing.feature";
const DRAFT: &str = "draft/billing.feature";
/// A file of the worktree after which every map of it is too large for a screen.
const GROWN: &str = "grown";
/// A file of the worktree after which Probata finds an error in what it reads.
const BROKEN: &str = "broken";
const COMMITTED: &str = "Feature: Billing\n\n  @unit\n  Scenario: Refund what is left\n    Then the customer receives 10 EUR\n";
const CHANGED: &str = "Feature: Billing\n\n  @unit\n  Scenario: Refund what is left\n    Then the customer receives 20 EUR\n";
const SETTINGS: &str = "format = 2\n\n[specs]\nenabled = true\nengine = 'probata'\n";

struct Tree(BTreeMap<String, String>);

impl Files for Tree {
    fn paths(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.0.get(path).map(|text| text.clone().into_bytes())
    }
}

/// The task's worktree at `root`, whose commit holds `COMMITTED` and whose map is `views`.
struct Worktree {
    root: PathBuf,
    views: Value,
    ledger: Arc<Ledger>,
}

/// The task's second worktree, on the branch `printer`; its main one at `root` is on `parser`.
fn beside(root: &Path) -> PathBuf {
    root.with_file_name("second")
}

/// Probata's ledger as the daemon reaches it: what it wrote, or why it cannot write.
#[derive(Default)]
struct Ledger {
    written: std::sync::Mutex<Vec<PersonJudgment>>,
    written_from: std::sync::Mutex<Vec<PathBuf>>,
    refusal: std::sync::Mutex<Option<&'static str>>,
}

impl SpecWorktrees for Worktree {
    fn probata_judge_person(&self, root: &Path, judgment: &PersonJudgment) -> Result<(), String> {
        if let Some(why) = *self.ledger.refusal.lock().unwrap() {
            return Err(why.into());
        }
        self.ledger.written.lock().unwrap().push(judgment.clone());
        self.ledger.written_from.lock().unwrap().push(root.to_path_buf());
        Ok(())
    }
    fn own(&self, _: &alondra_domain_model::DomainState, _: &TaskId) -> Option<PathBuf> { Some(self.root.clone()) }
    fn repository(&self, _: &alondra_domain_model::DomainState, _: &TaskId) -> Option<PathBuf> { Some(self.root.clone()) }
    fn all(&self, _: &alondra_domain_model::DomainState, _: &TaskId) -> Vec<PathBuf> { vec![self.root.clone(), beside(&self.root)] }
    fn checked_out_branch(&self, root: &Path) -> Option<String> {
        Some(if *root == self.root { "parser" } else { "printer" }.into())
    }
    fn head(&self, root: &Path) -> Result<SpecSource, String> { self.commit(root, "head") }
    fn base(&self, root: &Path) -> Result<SpecSource, String> { self.commit(root, "base") }
    fn head_commit(&self, _: &Path) -> Result<String, String> { Ok("0123456789abcdef0123456789abcdef01234567".into()) }
    fn commit(&self, _: &Path, _: &str) -> Result<SpecSource, String> {
        Ok(Box::new(Tree([("alondra.toml".to_owned(), SETTINGS.to_owned()), (SPEC.to_owned(), COMMITTED.to_owned())].into())))
    }
    fn base_commit(&self, _: &Path, commit: &str) -> Result<String, String> { Ok(commit.to_owned()) }
    fn merge_base(&self, _: &Path, a: &str, _: &str) -> Result<String, String> { Ok(a.to_owned()) }
    fn changed(&self, _: &Path, _: &str, _: &str) -> Result<Vec<String>, String> { Ok(vec![]) }
    fn uncommitted(&self, _: &Path) -> Result<Vec<String>, String> { Ok(vec![]) }
    fn settings(&self, _: &Path) -> Result<Option<Vec<u8>>, String> { Ok(Some(SETTINGS.into())) }
    fn file(&self, root: &Path, path: &str, limit: usize) -> Result<Vec<u8>, String> {
        let bytes = std::fs::read(root.join(path)).map_err(|error| format!("{path} cannot be read: {error}"))?;
        if bytes.len() > limit { return Err(format!("{path} is larger than {limit} bytes")); }
        Ok(bytes)
    }
    fn write(&self, _: &Path, _: &FileBytes) -> Result<BTreeMap<String, String>, String> { Ok(BTreeMap::new()) }
    fn probata_proposal(&self, root: &Path, _: &specs::SpecFiles) -> Result<Vec<ProbataProblem>, String> {
        Ok(root.join(BROKEN).exists().then(|| ProbataProblem { path: SPEC.into(), line: 4, code: "P113".into(), message: "rule `billing/refund-what-is-left` needs a `then`".into() }).into_iter().collect())
    }
    fn probata_views(&self, _: &Path, _: &str, draft: &[(String, Option<String>)], _: Option<&str>) -> Result<Value, String> {
        Ok(json!({ "asked": draft }))
    }
    fn probata_map(&self, _: &Path, _: &ProbataMapAsk) -> Result<ProbataMapRead, String> {
        let views = if self.root.join(GROWN).exists() { too_large() } else { self.views.clone() };
        Ok(ProbataMapRead { views, graph: vec![], events: vec![], links: vec![], impact: None, assets: vec![], files: Vec::<ProbataFile>::new(), rest: vec![] })
    }
}

fn write(root: &Path, path: &str, bytes: &[u8]) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, bytes).unwrap();
}

fn sourced(path: &str, source: &str) -> SpecFile {
    SpecFile { path: path.into(), text: None, source: Some(source.into()), mockup: None }
}

/// Task `sources` without stages at work on agent-a, in a worktree with a draft of `SPEC`.
async fn working(views: Value) -> (Fixture, PathBuf) {
    working_judging(views, Default::default()).await
}

async fn working_judging(views: Value, ledger: Arc<Ledger>) -> (Fixture, PathBuf) {
    let mut fixture = Fixture::start().await;
    let root = fixture.home.join("worktree");
    write(&root, DRAFT, CHANGED.as_bytes());
    fixture.domain.ports().provide::<dyn SpecWorktrees>(Arc::new(Worktree { root: root.clone(), views, ledger }));
    fixture.producer(true, json!({"kind":"create_request", "request_id":"request-sources", "body":"Refund what is left"})).await;
    let cwd = root.to_str().unwrap().to_owned();
    fixture.producer(true, json!({"kind":"create_task", "task_id":TASK, "request_id":"request-sources", "title":"Refund what is left",
        "agent_id":"agent-a", "review_prs":false, "dependencies":[], "stack":null,
        "launch":{"name":"app/sources", "cwd":cwd, "model":"sonnet", "reason":"clear change", "mission":"Implement the requested change.\nVerify its behavior with the relevant tests."}})).await;
    execute(&fixture, Actor::System, Command::RecordTaskStages { task_id: TASK.into(), staged: false, reason: "Simple work".into(), selections: BTreeMap::new() });
    (fixture, root)
}

fn execute(fixture: &Fixture, actor: Actor, command: Command) {
    let state = fixture.domain.state().unwrap();
    let kind = serde_json::to_value(&command).unwrap()["kind"].clone();
    let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(),
        command_id: format!("sources-{}", state.revision).into(), expected_revision: state.revision, command };
    fixture.domain.execute(&actor, &envelope, None, || Ok(())).unwrap_or_else(|error| panic!("{kind}: {error:?}"));
}

/// The call of the task's agent: read and measured by the daemon, then taken by the domain.
fn call(fixture: &Fixture, mut command: Command) -> Result<(), alondra_domain_model::DomainError> {
    crate::spec_checks::stamp(&*fixture.domain, &mut command)?;
    execute(fixture, Actor::Agent { agent_id: "agent-a".into() }, command);
    Ok(())
}

fn proposing(files: Vec<SpecFile>) -> Command {
    Command::ProposeSpecs { task_id: TASK.into(), level: SpecLevel::Light, files, check: Default::default(), summary: Some(SpecSummary::plain("Refunds give back what is left")) }
}

fn amending(files: Vec<SpecFile>) -> Command {
    Command::ProposeAmendment { task_id: TASK.into(), amendment_id: "a1".into(), files, check: Default::default(), summary: Some(SpecSummary::plain("Refunds give back what is left")) }
}

fn hold_the_plan(fixture: &Fixture) {
    let body = "- [ ] Refund what is left\n";
    let card = CardSpec::new(CardKind::Review, "Review the plan").content(ContentKind::Plan, body);
    execute(fixture, Actor::System, Command::HoldHook { interaction_id: "sources-plan".into(), task_id: TASK.into(), agent_id: "agent-a".into(), hold: Hold::Plan,
        body: body.into(), options: Hold::Plan.options_offering(false), card });
}

fn approve(fixture: &Fixture) {
    hold_the_plan(fixture);
    execute(fixture, Actor::User { user_id: "fixture-user".into() }, Command::AnswerQuestion { attachments: vec![],
        interaction_id: "sources-plan".into(), option_id: Hold::APPROVE.into(), inputs: Default::default() });
}

fn task(fixture: &Fixture) -> alondra_domain_model::Task {
    fixture.domain.state().unwrap().tasks[&TaskId::from(TASK)].clone()
}

fn drafted(fixture: &Fixture, path: &str) -> Option<SpecContent> {
    task(fixture).specs.draft.unwrap().files[path].clone()
}

pub(super) fn png() -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    bytes.extend(4u32.to_be_bytes());
    bytes.extend(4u32.to_be_bytes());
    bytes.extend([8, 6, 0, 0, 0]);
    bytes
}

fn too_large() -> Value {
    let step = "a task with a pull request that waits for its checks, ".repeat(6);
    let rules: Vec<Value> = (0..1500).map(|n| json!({ "view": "rule", "ref": format!("billing/refunds/case-{n:04}"), "id": format!("case-{n:04}"),
        "component": "billing", "title": format!("What the person sees when case {n} happens to the task"), "parent": "billing/refunds",
        "rests_on": [], "background": [], "given": [{ "text": step }], "examples": null, "properties": { "when": step, "then": step, "verify": "unit" },
        "change": "new", "source": { "file": SPEC } })).collect();
    let subject = json!({ "view": "rule", "ref": "billing/refunds", "id": "refunds", "component": "billing", "title": "Refunds", "parent": null,
        "rests_on": [], "background": [], "given": [], "examples": null, "properties": {}, "change": "new", "source": { "file": SPEC } });
    let views: Vec<Value> = std::iter::once(subject).chain(rules).collect();
    json!({ "schema": "probata.views/0", "components": [{ "id": "billing", "depends": [], "change": "new" }],
        "views": views,
        "against": { "counts": { "rules": { "new": 1501, "changed": 0, "moved": 0, "renamed": 0, "removed": 0, "unchanged": 0 }, "decisions": { "new": 0, "changed": 0, "removed": 0 } } } })
}

// spec: task-flow/spec-edits/too-large-to-show
#[tokio::test]
async fn an_edit_that_leaves_specs_too_large_for_one_screen_is_applied() {
    for approved in [false, true] {
        let (fixture, root) = working(json!({})).await;
        call(&fixture, proposing(vec![sourced(SPEC, DRAFT)])).unwrap();
        if approved {
            approve(&fixture);
        } else {
            hold_the_plan(&fixture);
        }
        let user = || Actor::User { user_id: "fixture-user".into() };
        let text = CHANGED.replace("20 EUR", "30 EUR");
        let mut save = Command::SaveSpecEdit { task_id: TASK.into(), expected: None, at: 1, reading: Default::default(),
            files: vec![SavedSpecFile { path: SPEC.into(), text, from: None, removed: false }] };
        crate::spec_checks::stamp(&*fixture.domain, &mut save).unwrap();
        execute(&fixture, user(), save);
        let before = task(&fixture).specs;
        write(&root, GROWN, b"");
        let expected = before.edit.as_ref().unwrap().version;
        let mut apply = Command::ApplySpecEdit { task_id: TASK.into(), expected, reading: Default::default() };
        crate::spec_checks::stamp(&*fixture.domain, &mut apply).unwrap();
        execute(&fixture, user(), apply);
        let after = task(&fixture).specs;
        assert!(after.edit.is_none(), "approved: {approved}");
        let held = after.draft.as_ref().and_then(|draft| draft.files.get(SPEC)).or_else(|| after.approved.as_ref().and_then(|approved| approved.files.get(SPEC)));
        assert!(matches!(held, Some(Some(SpecContent::Text(text))) if text.contains("30 EUR")), "approved: {approved}: {held:?}");
    }
}

async fn spec_worktree(fixture: &Fixture, worktree: Option<&str>) -> (StatusCode, Value) {
    let response = fixture.client.post(format!("{}/agents/spec-worktree", fixture.base)).bearer_auth(&fixture.agent)
        .json(&json!({"task_id": TASK, "worktree": worktree})).send().await.unwrap();
    (response.status(), response.json().await.unwrap())
}

/// The task's agent asked for a judgment and its card is open.
async fn asking_a_judgment() -> (Fixture, Arc<Ledger>) {
    let (fixture, ledger, _) = asking_a_judgment_of(None).await;
    (fixture, ledger)
}

/// The same in the round of `named`, one of the task's two open pull requests, and its main worktree.
async fn asking_a_judgment_of(named: Option<&str>) -> (Fixture, Arc<Ledger>, PathBuf) {
    let ledger: Arc<Ledger> = Default::default();
    let (fixture, root) = working_judging(json!({}), ledger.clone()).await;
    for (number, branch, base) in [(5, "parser", "main"), (6, "printer", "parser")].into_iter().filter(|_| named.is_some()) {
        execute(&fixture, Actor::Agent { agent_id: "agent-a".into() }, Command::RegisterPr { task_id: TASK.into(), pr_id: alondra_domain_model::PrId(format!("github.com/owner/app#{number}")),
            host: "github.com".into(), repository: "owner/app".into(), number, head: number.to_string().repeat(40), base: base.into(),
            allowed_methods: vec![alondra_domain_model::MergeMethod::Squash], branch: Some(branch.into()), worktree: None });
    }
    let asked = alondra_domain_model::person_judgment::JudgedRule { subject: "billing/refund-screen [capture]".into(), inputs: "shown".into(),
        title: "The refund screen shows what is left".into(), steps: vec!["Then it shows 12 EUR".into()], criteria: None, evidence: vec![] };
    execute(&fixture, Actor::Agent { agent_id: "agent-a".into() }, Command::ReadyForValidation { task_id: TASK.into(), pull_request: named.map(str::to_owned), head: "0123456789abcdef0123456789abcdef01234567".into(),
        items: vec![alondra_domain_model::ValidationItem { subject: asked.subject.clone(), kind: alondra_domain_model::ValidationKind::Person, inputs: asked.inputs.clone() }],
        scope: vec![], unpassed: vec![], own_decisions: None, language: None });
    execute(&fixture, Actor::Agent { agent_id: "agent-a".into() }, Command::AskJudgment { interaction_id: "judge-1".into(), scope: alondra_domain_model::Scope::Task { task_id: TASK.into() },
        judges: asked.subject.clone(), blocking: true, why: String::new(), language: None, replaces: None, asked: Some(asked), head: None });
    (fixture, ledger, root)
}

fn press(fixture: &Fixture, option: &str) {
    execute(fixture, Actor::User { user_id: "fixture-user".into() }, Command::AnswerQuestion { attachments: vec![], interaction_id: "judge-1".into(), option_id: option.into(),
        inputs: [("words".to_owned(), alondra_domain_model::InputValue::Text("The total is cut".into()))].into() });
}

/// Alondra's writer of judgments, running as it does from the daemon's start.
async fn writer(fixture: &Fixture) -> tokio::task::JoinHandle<()> {
    let domain: Arc<dyn alondra_engine_ports::Runtime> = fixture.domain.clone();
    let writing = tokio::spawn(crate::person_ledger::write_answered(domain));
    tokio::task::yield_now().await;
    writing
}

async fn until(fixture: &Fixture, happened: impl Fn() -> bool) {
    let mut changed = fixture.domain.subscribe();
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        while !happened() {
            changed.changed().await.unwrap();
        }
    }).await.expect("it happens on an event of the domain");
}

fn owed(fixture: &Fixture) -> usize {
    task(fixture).validation.owed_judgments().count()
}

fn told(fixture: &Fixture) -> String {
    use alondra_engine_ports::Runtime as _;
    use crate::locks::Poisonable as _;
    let pending = fixture.domain.store().lock_or_recover("a test's fixture").pending_messages().unwrap();
    pending.iter().map(|message| message.message.as_str()).collect()
}

fn questions(fixture: &Fixture) -> usize {
    fixture.domain.state().unwrap().interactions.values().filter(|one| matches!(one.payload, alondra_domain_model::InteractionPayload::Question { .. })).count()
}
