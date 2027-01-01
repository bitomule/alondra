// implements: task-flow
use super::*;
use alondra_domain_model::validation::RoundItem;
use alondra_domain_model::{AmendmentState, Author, CardKind, CardSpec, Deliverer, DeliveryCheck, ExecutionRole, PullRequest, Recipient, SpecFiles, TaskRun, TaskState, ValidationRecord, ValidationRound, ValidationState, ValidationVerdict};
use alondra_domain_model::specs::{Files, NoImages};
use alondra_domain_model::{DeliveredScenario, DeliveredSpec, DeliveredVerdict};
use alondra_engine_ports::spec_worktrees::FileBytes;
use alondra_engine_ports::spec_worktrees::SpecSource;
use std::path::Path;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Mutex;

mod approved_specs_tests;
mod delivered_prs_tests;
mod delivery_coverage_tests;
mod merged_delivery_tests;
mod spec_decisions_tests;
mod specs_without_stages_tests;
mod validation_rounds_tests;

#[test]
fn a_read_that_ran_out_of_time_is_a_wait_to_send_again_never_an_unreadable_worktree() {
    let refused = delivery_read_timed_out(std::time::Duration::from_secs(60));
    assert_eq!(refused.code, "worktree_check_timed_out");
    assert!(refused.message.contains("same interaction_id"), "{}", refused.message);
}

const SETTINGS: &str = "format = 1\n\n[specs]\nenabled = true\n";
const BOUNDARY: &str = "id = \"billing\"\nowns = [\"crates/billing/**\"]\n\n[[suite]]\nid = \"unit\"\nrun = [\"true\"]\ntests = [\"crates/billing/tests/*.rs\"]\n";
const FEATURE: &str = "@spec:billing.partial\nFeature: Partial refunds\n\n  @id:part\n  Scenario: Part of an order\n    Given a paid order of 30 EUR\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n\n  @id:alone @boundary:dependencies\n  Scenario: Billing uses no other component\n    Given the billing crate\n    When its dependencies are listed\n    Then none is another component\n";
const TESTS: &str = "// spec: billing.partial/part\n#[test]\nfn part() { assert_eq!(refund(30, 10), 10); }\n\n// spec: billing.partial/alone\n#[test]\nfn alone() { assert!(dependencies().is_empty()); }\n";

#[derive(Clone)]
struct Tree(BTreeMap<String, Vec<u8>>);
impl Files for Tree {
    fn paths(&self) -> Vec<String> { self.0.keys().cloned().collect() }
    fn read(&self, path: &str) -> Option<Vec<u8>> { self.0.get(path).cloned() }
}
impl Tree {
    fn with(&self, path: &str, text: &str) -> Tree {
        let mut next = self.clone();
        next.0.insert(path.into(), text.as_bytes().to_vec());
        next
    }
    fn with_bytes(&self, path: &str, bytes: Vec<u8>) -> Tree {
        let mut next = self.clone();
        next.0.insert(path.into(), bytes);
        next
    }
}

/// A repository as git would show it: named commits, the checked out one and the base.
struct Repo {
    commits: Mutex<BTreeMap<String, Tree>>,
    head: Mutex<String>,
    dirty: Mutex<Vec<String>>,
    gone: Mutex<bool>,
    no_base: Mutex<bool>,
    own_base: Mutex<bool>,
    /// How many times each commit's files were read.
    reads: Mutex<BTreeMap<String, usize>>,
    /// Commits git fails to read.
    failing: Mutex<BTreeSet<String>>,
    /// Told each time git starts reading a commit; the first read then waits for the gate.
    entered: Mutex<Option<std::sync::mpsc::Sender<String>>>,
    gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    /// The best common ancestor of a commit and a base's tip, where the history is not linear.
    forks: Mutex<BTreeMap<(String, String), String>>,
    /// The repository each worktree pushes to, by its folder; the task's own is `/worktree`.
    origins: Mutex<BTreeMap<PathBuf, String>>,
    /// The commits only the worktree of another repository has, by commit.
    homes: Mutex<BTreeMap<String, PathBuf>>,
    /// What Probata reads of each commit against its base. Without a base, as Probata does, no
    /// file is left uncovered.
    probata: Mutex<BTreeMap<String, ProbataReading>>,
    /// The base each reading of Probata was compared with.
    compared: Mutex<Vec<Option<String>>>,
    /// What Probata finds wrong in a proposal over the commit checked out.
    proposal: Mutex<Option<ReadProposal>>,
    /// The branch each worktree has checked out, by its folder.
    branches: Mutex<BTreeMap<PathBuf, String>>,
    /// The folders that are the main checkout of their repository.
    mains: Mutex<BTreeSet<PathBuf>>,
    /// The commit checked out in a worktree other than the task's own, and its base, by folder.
    checkouts: Mutex<BTreeMap<PathBuf, (String, String)>>,
}
type ReadProposal = fn(&Tree, &SpecFiles) -> Vec<alondra_engine_ports::probata_reading::ProbataProblem>;
impl Repo {
    fn new(base: Tree) -> Repo {
        Repo { commits: Mutex::new(BTreeMap::from([(sha('0'), base)])), head: Mutex::new(sha('0')), dirty: Mutex::new(vec![]), gone: Mutex::new(false), no_base: Mutex::new(false), own_base: Mutex::new(false),
            reads: Mutex::default(), failing: Mutex::default(), entered: Mutex::default(), gate: Mutex::default(), forks: Mutex::default(),
            origins: Mutex::default(), homes: Mutex::default(), probata: Mutex::default(), compared: Mutex::default(), proposal: Mutex::default(),
            branches: Mutex::default(), mains: Mutex::default(), checkouts: Mutex::default() }
    }
    fn read_as(&self, commit: &str, found: ProbataReading) {
        self.probata.lock().unwrap().insert(commit.to_owned(), found);
    }
    fn reads(&self, commit: &str) -> usize {
        self.reads.lock().unwrap().get(commit).copied().unwrap_or(0)
    }
    fn commit(&self, name: char, tree: Tree) -> String {
        self.commits.lock().unwrap().insert(sha(name), tree);
        *self.head.lock().unwrap() = sha(name);
        sha(name)
    }
    fn check_out(&self, commit: &str) {
        *self.head.lock().unwrap() = commit.to_owned();
    }
    fn tree(&self, commit: &str) -> Tree {
        self.commits.lock().unwrap()[commit].clone()
    }
}
fn sha(name: char) -> String {
    name.to_string().repeat(40)
}
impl SpecWorktrees for Repo {
    fn own(&self, _: &DomainState, _: &TaskId) -> Option<PathBuf> { (!*self.gone.lock().unwrap()).then(|| PathBuf::from("/worktree")) }
    fn repository(&self, _: &DomainState, _: &TaskId) -> Option<PathBuf> { Some(PathBuf::from("/repository")) }
    fn all(&self, _: &DomainState, _: &TaskId) -> Vec<PathBuf> {
        let mut all = vec![PathBuf::from("/worktree")];
        all.extend(self.origins.lock().unwrap().keys().filter(|root| *root != Path::new("/worktree")).cloned());
        all
    }
    fn origin(&self, root: &Path) -> Option<String> { self.origins.lock().unwrap().get(root).cloned() }
    fn checked_out_branch(&self, root: &Path) -> Option<String> { self.branches.lock().unwrap().get(root).cloned() }
    fn is_main_checkout(&self, root: &Path) -> Result<bool, String> { Ok(self.mains.lock().unwrap().contains(root)) }
    fn top_of(&self, path: &Path) -> Result<PathBuf, String> { Ok(path.components().collect()) }
    fn head(&self, root: &Path) -> Result<SpecSource, String> {
        let checked_out = self.checkouts.lock().unwrap().get(root).map(|(head, _)| head.clone());
        Ok(Box::new(self.tree(&checked_out.unwrap_or_else(|| self.head.lock().unwrap().clone()))))
    }
    fn base(&self, root: &Path) -> Result<SpecSource, String> {
        let checked_out = self.checkouts.lock().unwrap().get(root).map(|(_, base)| base.clone());
        Ok(Box::new(self.tree(&checked_out.unwrap_or_else(|| sha('0')))))
    }
    fn head_commit(&self, root: &Path) -> Result<String, String> {
        let checked_out = self.checkouts.lock().unwrap().get(root).map(|(head, _)| head.clone());
        Ok(checked_out.unwrap_or_else(|| self.head.lock().unwrap().clone()))
    }
    fn commit(&self, root: &Path, commit: &str) -> Result<SpecSource, String> {
        if self.homes.lock().unwrap().get(commit).is_some_and(|home| home != root) {
            return Err(format!("no commit {commit} in {}", root.display()));
        }
        *self.reads.lock().unwrap().entry(commit.to_owned()).or_default() += 1;
        if let Some(entered) = &*self.entered.lock().unwrap() {
            let _ = entered.send(format!("git reads {commit}"));
        }
        let gate = self.gate.lock().unwrap().take();
        if let Some(gate) = gate {
            gate.recv().unwrap();
        }
        if self.failing.lock().unwrap().contains(commit) {
            return Err(format!("git could not read {commit}"));
        }
        self.commits.lock().unwrap().get(commit).cloned().map(|tree| Box::new(tree) as SpecSource).ok_or_else(|| format!("no commit {commit}"))
    }
    fn base_commit(&self, _: &Path, commit: &str) -> Result<String, String> {
        if *self.no_base.lock().unwrap() { return Err("the repository has no default branch to compare with".into()) }
        Ok(if *self.own_base.lock().unwrap() { commit.to_owned() } else { sha('0') })
    }
    fn merge_base(&self, _: &Path, commit: &str, tip: &str) -> Result<String, String> {
        if let Some(fork) = self.forks.lock().unwrap().get(&(commit.to_owned(), tip.to_owned())) { Ok(fork.clone()) }
        else if tip == sha('0') { Ok(sha('0')) }
        else if self.commits.lock().unwrap().contains_key(tip) { Ok(tip.to_owned()) }
        else { Err(format!("no common history with {tip}")) }
    }
    fn changed(&self, _: &Path, from: &str, to: &str) -> Result<Vec<String>, String> {
        let (from, to) = (self.tree(from).0, self.tree(to).0);
        let paths: BTreeSet<&String> = from.keys().chain(to.keys()).collect();
        Ok(paths.into_iter().filter(|path| from.get(*path) != to.get(*path)).cloned().collect())
    }
    fn uncommitted(&self, _: &Path) -> Result<Vec<String>, String> { Ok(self.dirty.lock().unwrap().clone()) }
    fn probata(&self, root: &Path, commit: &str, base: Option<&str>) -> Result<std::sync::Arc<ProbataReading>, ProbataUnread> {
        let dirty = self.dirty.lock().unwrap().clone();
        if !dirty.is_empty() {
            return Err(ProbataUnread::NotClean(dirty));
        }
        let head = self.head_commit(root).unwrap();
        if head != commit {
            return Err(ProbataUnread::NotCheckedOut { head });
        }
        self.compared.lock().unwrap().push(base.map(str::to_owned));
        let mut found = self.probata.lock().unwrap().get(commit).cloned().ok_or_else(|| ProbataUnread::Failed(format!("Probata read nothing of {commit}")))?;
        if base.is_none() {
            found.uncovered.clear();
        }
        Ok(std::sync::Arc::new(found))
    }
    fn probata_proposal(&self, _: &Path, changes: &SpecFiles) -> Result<Vec<alondra_engine_ports::probata_reading::ProbataProblem>, String> {
        let head = self.tree(&self.head.lock().unwrap().clone());
        Ok(self.proposal.lock().unwrap().map(|read| read(&head, changes)).unwrap_or_default())
    }
    fn probata_map(&self, _: &Path, ask: &ProbataMapAsk) -> Result<alondra_engine_ports::probata_reading::ProbataMapRead, String> {
        let paths = |over: &[(String, Option<String>)]| over.iter().map(|(path, _)| path.clone()).collect::<Vec<_>>();
        Ok(alondra_engine_ports::probata_reading::ProbataMapRead {
            views: serde_json::json!({ "head": ask.head, "proposed": paths(&ask.proposed), "base": ask.base, "base_over": paths(&ask.base_over), "states": ask.states }),
            ..Default::default()
        })
    }
    fn settings(&self, _: &Path) -> Result<Option<Vec<u8>>, String> { Ok(None) }
    fn file(&self, _: &Path, path: &str, _: usize) -> Result<Vec<u8>, String> { Err(format!("{path} is not read here")) }
    fn write(&self, _: &Path, _: &FileBytes) -> Result<BTreeMap<String, String>, String> { Ok(BTreeMap::new()) }
}

#[test]
fn a_delivery_keeps_what_its_card_draws_and_a_copy_of_each_capture_a_judgment_rests_on() {
    let home = crate::test_support::Directory::new();
    home.create_subdirectory("files");
    let images = HomeImages::new(&home);
    let png = [&b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..], &390u32.to_be_bytes(), &844u32.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
    let feature = "@spec:billing.partial\n@diagram:flow.mmd\nFeature: Partial refunds\n\n  @id:shown @judged:capture @evidence:captures/*.png\n  Scenario: The sheet shows what is left\n    Then it shows 20 EUR\n";
    let head = base().with("specs/billing/shown.feature", feature).with("specs/billing/flow.mmd", "flowchart LR\n  A --> B\n")
        .with_bytes("captures/sheet.png", png).with("captures/notes.png", "not an image");
    let verdict = |evidence: Vec<String>| DeliveredVerdict { kind: ValidationKind::Judged, verdict: ValidationVerdict::Met, reasoning: None, nearest_wrong: None, evidence, captures: vec![] };
    let scenario = |evidence: Vec<String>| DeliveredScenario { id: "billing.partial/shown".into(), title: "The sheet shows what is left".into(), steps: vec![], states: vec![], tests: vec![], judged: Some("capture".into()), verdicts: vec![verdict(evidence)] };
    let shown = |evidence: Vec<String>| {
        let mut shown = DeliveredValidation { specs: vec![DeliveredSpec { id: "billing.partial".into(), path: "specs/billing/shown.feature".into(), title: "Partial refunds".into(),
            scenarios: vec![scenario(evidence)], source: None, base: None, parts: Default::default(), base_parts: Default::default(), decisions: Default::default() }], ..DeliveredValidation::default() };
        keep_shown(&mut shown, &head, &base(), &images);
        shown.specs.remove(0)
    };
    let spec = shown(vec!["captures/sheet.png".into(), "captures/notes.png".into(), "captures/gone.png".into()]);
    assert_eq!((spec.source.as_deref(), spec.base), (Some(feature), None), "a new spec has no base");
    assert!(spec.parts["specs/billing/flow.mmd"].text().is_some_and(|text| text.starts_with("flowchart")));
    let captures = &spec.scenarios[0].verdicts[0].captures;
    assert_eq!(captures.iter().map(|capture| (capture.path.as_str(), capture.image.as_ref().map(|image| (image.width, image.height)))).collect::<Vec<_>>(),
        [("captures/sheet.png", Some((390, 844))), ("captures/notes.png", None), ("captures/gone.png", None)]);
    let kept = captures[0].image.clone().unwrap();
    assert!(home.join(&kept.file).is_file() && images.read(&kept).is_some(), "the copy is downloadable from Alondra's files");
    let unnamed = shown(vec![]);
    assert_eq!(unnamed.scenarios[0].verdicts[0].captures.len(), 2, "with no path named, the captures are the ones @evidence matches");
}

fn shown_of(repo: &Repo, state: &DomainState) -> DeliveredValidation {
    delivered_with(repo, &NoImages, state, &"t".into(), &delivery()).unwrap().expect("its card shows the specs")
}

fn assert_shows_what_was_validated(shown: &DeliveredValidation) {
    let scenarios: Vec<_> = shown.specs.iter().flat_map(|spec| &spec.scenarios).collect();
    assert_eq!(scenarios.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["billing.partial/part", "billing.partial/alone"]);
    for scenario in scenarios {
        assert!(!scenario.states.is_empty() && scenario.states.iter().all(|(_, state)| state == "valid"), "{:?}", scenario.states);
        assert_eq!(scenario.verdicts.iter().map(|v| (v.verdict, v.reasoning.as_deref())).collect::<Vec<_>>(), [(ValidationVerdict::Met, Some("Checked"))]);
    }
}

/// The task of `validated`, in the hands of an implementer after the validator's round was
/// blocked.
fn blocked_then_implementer(repo: &Repo, head: &str) -> DomainState {
    let mut state = validated(repo, head, true);
    let task = state.tasks.get_mut(&TaskId::from("t")).unwrap();
    task.stages.runs.push(TaskRun { generation: 4, agent: "i".into(), role: Some(ExecutionRole::Implementer), provider: Default::default(), account: None, model: None, reported: None });
    task.validation.rounds[0].state = RoundState::Blocked;
    state
}

/// `state` with its pull request at `head`, read as the daemon reads it before a delivery, and
/// the final delivery `id` of it standing.
fn presented(repo: &Repo, state: DomainState, head: &str, id: &str) -> DomainState {
    let mut state = with_pr(state, "ana/app", 1, head);
    let task_id = TaskId::from("t");
    let tips = state.open_prs(&state.tasks[&task_id]).map(|pr| (pr.id.clone(), github_base(&pr.base, sha('0')))).collect();
    let readings = spec_reading::read_delivery(repo, &state, &task_id, &[], &tips).unwrap();
    let targets = state.open_prs(&state.tasks[&task_id]).map(|pr| DeliveryTarget::PullRequest { pr_id: pr.id.clone(), head: pr.head.clone() }).collect();
    let id = InteractionId(id.into());
    state.interactions.insert(id.clone(), Interaction {
        attachments: vec![], id: id.clone(), scope: alondra_domain_model::Scope::Task { task_id: task_id.clone() }, author: Author::System, recipient: Recipient::User,
        body: "Done".into(), blocking: false, subject: None, payload: InteractionPayload::Delivery { targets, is_final: true, acceptance: None, feedback: vec![] },
        revision: 1, order: 1, withdrawn: false, card: CardSpec::new(CardKind::Review, String::from("Refunds")), clarification: None, snoozed_until: None,
        resurfaced_at_revision: None, system_card: None, shortened: false,
    });
    let task = state.tasks.get_mut(&task_id).unwrap();
    task.final_presentation = Some(id);
    for reading in readings {
        task.validation.push_reading(reading);
    }
    state
}

/// The details a done task let go of, as the store keeps them.
struct KeptDetails(BTreeMap<TaskId, alondra_domain_model::TaskDetails>);

impl alondra_domain_model::DetailsSource for KeptDetails {
    fn read(&self, task: &TaskId) -> Result<alondra_domain_model::TaskDetails, alondra_domain_model::DomainError> {
        self.0.get(task).cloned().ok_or_else(|| alondra_domain_model::DomainError::new("task_details", "the database cannot be read"))
    }
    fn tasks_of_cards(&self, cards: &[InteractionId]) -> Result<BTreeSet<TaskId>, alondra_domain_model::DomainError> {
        Ok(self.0.iter().filter(|(_, details)| details.cards.iter().any(|card| cards.contains(&card.id))).map(|(task, _)| task.clone()).collect())
    }
}

/// `state` once task t's pull request merged, it was archived and, as when Alondra starts, its
/// cards, validation, specs and stages are on disk only.
fn merged_and_released(state: DomainState) -> DomainState {
    released(state, true)
}

/// `state` with task t merged, archived and released, its details kept by a store that reads
/// them back, or by one that cannot be read.
fn released(mut state: DomainState, readable: bool) -> DomainState {
    let task_id = TaskId::from("t");
    let task = state.tasks.get_mut(&task_id).unwrap();
    task.state = TaskState::Done;
    task.archived = true;
    let task = &state.tasks[&task_id];
    let cards = state.interactions.values().filter(|card| card.scope == (alondra_domain_model::Scope::Task { task_id: task_id.clone() })).cloned().collect();
    let details = alondra_domain_model::TaskDetails { cards, stages: task.stages.clone(), specs: task.specs.clone(), validation: task.validation.clone() };
    let kept = if readable { BTreeMap::from([(task_id.clone(), details)]) } else { BTreeMap::new() };
    state.ended_details.read_from(Arc::new(KeptDetails(kept)));
    state.release_ended_details(None);
    assert!(state.ended_details.is_released(&task_id) && !state.tasks[&task_id].gated() && !state.interactions.contains_key(&delivery()), "its details left memory");
    state
}

const NOTES: &str = "@spec:billing.notes\nFeature: Refund notes\n\n  @id:noted\n  Scenario: A refund is noted\n    Then the note names the amount\n";

#[test]
fn a_task_that_never_had_a_round_and_touches_no_scenario_keeps_nothing() {
    let repo = Repo::new(Tree(BTreeMap::new()).with("alondra.toml", SETTINGS).with("src/lib.rs", "x\n"));
    assert_eq!(delivered_with(&repo, &NoImages, &state_with(task(ExecutionRole::Implementer)), &"t".into(), &delivery()), Ok(None));
}

fn base() -> Tree {
    Tree(BTreeMap::new()).with("alondra.toml", SETTINGS).with("specs/billing/boundary.toml", BOUNDARY)
        .with("specs/billing/partial.feature", FEATURE).with("crates/billing/tests/refunds.rs", TESTS)
        .with("crates/billing/src/lib.rs", "pub fn refund() {}\n")
}

/// The implementer's commit: the code changed, so every validation of billing is owed.
fn implemented(repo: &Repo) -> String {
    let tree = repo.tree(&sha('0')).with("crates/billing/src/lib.rs", "pub fn refund(paid: u32, part: u32) -> u32 { part.min(paid) }\n");
    repo.commit('1', tree)
}

/// The ledger the engine writes for every owed validation on `commit`, met.
fn ledger_for(repo: &Repo, commit: &str) -> Tree {
    let tree = repo.tree(commit);
    let project = engine::load(&tree).unwrap();
    let mut entries = vec![project.suite_passed("billing", "unit").unwrap()];
    for scenario in ["billing.partial/part", "billing.partial/alone"] {
        entries.push(project.verdict(scenario, engine::Kind::Adequate, engine::Verdict::Met, &[]).unwrap());
    }
    entries.into_iter().fold(tree, |tree, entry| tree.with_bytes(&entry.path, entry.bytes))
}

fn task(role: ExecutionRole) -> Task {
    let mut task: Task = serde_json::from_value(serde_json::json!({
        "id": "t", "request_id": "r", "agent_id": "c", "title": "Refund part of an order", "state": "running", "revision": 1,
        "started": true, "review_prs": false, "created_revision": 0, "pending_user_inputs": [], "final_presentation": null, "pr_id": null,
        "dependencies": [], "stack": null, "documents": {}, "archived": false, "model": null,
    })).expect("a task as it is stored");
    task.state = TaskState::Running;
    task.stages.staged = true;
    task.stages.runs.push(TaskRun { generation: 3, agent: "c".into(), role: Some(role), provider: Default::default(), account: None, model: None, reported: None });
    task
}

fn state_with(task: Task) -> DomainState {
    let mut state = DomainState::new("epoch");
    state.tasks.insert("t".into(), task);
    state
}

/// A validator's task, its round on `head` with what the engine lists there, and a record of
/// each at its fingerprint when `recorded`.
fn validated(repo: &Repo, head: &str, recorded: bool) -> DomainState {
    let mut task = task(ExecutionRole::Validator);
    let project = engine::load(&repo.tree(head)).unwrap();
    let items: Vec<RoundItem> = project.report(None).items.iter().filter(|item| item.state != engine::State::Valid)
        .filter_map(|item| Some(RoundItem { subject: item.subject.clone(), kind: ValidationKind::of_engine(item.kind)?, inputs: project.fingerprint(&item.subject, item.kind)?, state: ValidationState::Met, reason: None, rejected: false }))
        .collect();
    if recorded {
        for item in &items {
            task.validation.records.push(ValidationRecord { subject: item.subject.clone(), kind: item.kind, inputs: item.inputs.clone(), verdict: ValidationVerdict::Met, round: 1, generation: 3,
                reasoning: Some("Checked".into()), nearest_wrong: None, output: None, evidence: vec![], revision: 1 });
        }
    }
    task.validation.rounds.push(ValidationRound { number: 1, head: head.into(), implemented: head.into(), pr: None, items, own_decisions: None, scope: vec![], state: RoundState::Validating, generation: Some(3), findings: None, retried: false, returned: false });
    state_with(task)
}

/// The task's pull request in `repository`, open at `head`.
fn with_pr(mut state: DomainState, repository: &str, number: u64, head: &str) -> DomainState {
    let id = alondra_domain_model::PrId(format!("github.com/{repository}#{number}"));
    let pr = PullRequest {
        id: id.clone(), task_id: "t".into(), host: "github.com".into(), repository: repository.into(), number, head: head.into(), base: "main".into(),
        state: alondra_domain_model::PrState::Open, merged_head: None, allowed_methods: vec![], review: None, aliases: Default::default(), address_read_at: 0,
        identity: Default::default(), tracking: Default::default(), missing: None, relocation_asked_at: None, branch: None,
    };
    let task = state.tasks.get_mut(&TaskId::from("t")).unwrap();
    if task.pr_id.is_none() { task.pr_id = Some(id.clone()) } else { task.later_prs.push(id.clone()) }
    state.pull_requests.insert(id, pr);
    state
}

fn github_base(branch: &str, tip: String) -> spec_reading::GitHubBase {
    spec_reading::GitHubBase { branch: branch.into(), tip, default_branch: "main".into() }
}

fn delivery() -> InteractionId {
    InteractionId("result-1".into())
}

const REST_BOUNDARY: &str = "id = \"legacy\"\nowns_rest = true\ndepends_on = []\n\n[[suite]]\nid = \"all-tests\"\nrun = [\"true\"]\ntests = [\"tools/tests/*.py\"]\n";
const REST_FEATURE: &str = "@spec:legacy.boundary\nFeature: The rest\n\n  @id:alone @boundary:dependencies\n  Scenario: The rest names no dependency\n    Given the boundary of legacy\n    When it is read\n    Then it names none\n";
const REST_TESTS: &str = "# spec: legacy.boundary/alone\ndef test_alone():\n    pass\n";

/// A repository whose component `billing` owns `crates/billing/**` and also names
/// `billing_inputs`, beside the component `legacy`, which owns the rest.
fn with_a_rest_owner(billing_inputs: &str) -> Repo {
    Repo::new(base()
        .with("specs/billing/boundary.toml", &BOUNDARY.replace("\n\n[[suite]]", &format!("\ninputs = [{billing_inputs}]\n\n[[suite]]")))
        .with("specs/legacy/boundary.toml", REST_BOUNDARY)
        .with("specs/legacy/boundary.feature", REST_FEATURE)
        .with("tools/tests/test_rest.py", REST_TESTS))
}

/// A task whose validation lists the suites `subjects`.
fn validating(subjects: &[&str]) -> Task {
    let mut task = task(ExecutionRole::Implementer);
    let items = subjects.iter().map(|subject| RoundItem { subject: (*subject).into(), kind: ValidationKind::Suite, inputs: Default::default(), state: ValidationState::Met, reason: None, rejected: false }).collect();
    task.validation.rounds.push(ValidationRound { number: 1, head: sha('0'), implemented: sha('0'), pr: None, items, own_decisions: None, scope: vec![], state: RoundState::Validating, generation: Some(3), findings: None, retried: false, returned: false });
    task
}

/// What the validator is told when `task` is handed over with a branch that changed `paths`.
fn told_outside(repo: &Repo, task: Task, paths: &[(&str, String)]) -> Vec<String> {
    let tree = paths.iter().fold(repo.tree(&sha('0')), |tree, (path, text)| tree.with(path, text));
    repo.commit('1', tree);
    let mut command = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: String::new(), items: vec![], scope: vec!["an agent's guess".into()], unpassed: vec![], own_decisions: None, language: None };
    stamp_with(repo, &CommitReadings::default(), &state_with(task), &mut command, &Tips::new()).expect("the work is handed over");
    let Command::ReadyForValidation { scope, .. } = command else { unreachable!() };
    scope
}

fn edited(paths: &[&'static str]) -> Vec<(&'static str, String)> {
    paths.iter().map(|path| (*path, "# changed\n".to_owned())).collect()
}

#[test]
fn ready_for_validation_lists_what_the_engine_owes_on_the_commit_at_the_fingerprints_alondra_read() {
    let repo = Repo::new(base());
    let head = implemented(&repo);
    let state = state_with(task(ExecutionRole::Implementer));
    let mut command = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: "an agent's guess".into(), items: vec![], scope: vec![], unpassed: vec![], own_decisions: None, language: None };
    repo.dirty.lock().unwrap().push("crates/billing/src/lib.rs".into());
    assert_eq!(stamp_with(&repo, &CommitReadings::default(), &state, &mut command, &Tips::new()).unwrap_err().code, "uncommitted_work", "a validator checks a commit");
    repo.dirty.lock().unwrap().clear();
    stamp_with(&repo, &CommitReadings::default(), &state, &mut command, &Tips::new()).unwrap();
    let Command::ReadyForValidation { head: stamped, items, .. } = &command else { unreachable!() };
    assert_eq!(*stamped, head);
    let project = engine::load(&repo.tree(&head)).unwrap();
    let listed: Vec<(&str, ValidationKind)> = items.iter().map(|item| (item.subject.as_str(), item.kind)).collect();
    assert_eq!(listed, [("billing.partial/alone", ValidationKind::Adequate), ("billing.partial/part", ValidationKind::Adequate), ("billing/unit", ValidationKind::Suite)]);
    assert!(items.iter().all(|item| Some(item.inputs.clone()) == project.fingerprint(&item.subject, item.kind.engine().unwrap())));
}

/// What `ready_for_validation` on the head of `repo` is stamped with: the suites without a pass
/// and the items it lists.
fn stamped(repo: &Repo) -> (Vec<String>, Vec<(String, ValidationKind)>) {
    let mut command = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: String::new(), items: vec![], scope: vec![], unpassed: vec!["an agent's guess".into()], own_decisions: None, language: None };
    stamp_with(repo, &CommitReadings::default(), &state_with(task(ExecutionRole::Implementer)), &mut command, &Tips::new()).unwrap();
    let Command::ReadyForValidation { unpassed, items, .. } = command else { unreachable!() };
    (unpassed, items.into_iter().map(|item| (item.subject, item.kind)).collect())
}

/// The entry `alondra spec run billing --suite unit` writes on `commit`, committed as `name`.
fn suite_run(repo: &Repo, commit: &str, name: char) -> String {
    let tree = repo.tree(commit);
    let entry = engine::load(&tree).unwrap().suite_passed("billing", "unit").unwrap();
    repo.commit(name, tree.with_bytes(&entry.path, entry.bytes))
}

/// A task without stages whose round 1 on the implemented commit ended blocked with its
/// judgments recorded but not its suite, and a commit whose ledger holds every entry, the
/// suite's included, which no validator recorded.
fn suite_written_outside_a_round(repo: &Repo) -> (DomainState, String) {
    let head = implemented(repo);
    let mut state = validated(repo, &head, true);
    let task = state.tasks.get_mut(&TaskId::from("t")).unwrap();
    task.stages = Default::default();
    task.specs.approved = Some(serde_json::from_value(serde_json::json!({ "card": "plan", "revision": 1, "level": "light", "mode": "committed", "files": {} })).expect("approved specs as stored"));
    task.validation.records.retain(|record| record.subject != "billing/unit");
    task.validation.rounds[0].state = RoundState::Blocked;
    let written = repo.commit('2', ledger_for(repo, &head));
    (state, written)
}

fn record_suite(command_inputs: &str) -> Command {
    Command::RecordValidation { task_id: "t".into(), subject: "billing/unit".into(), check: ValidationKind::Suite, verdict: ValidationVerdict::Met, reasoning: None, nearest_wrong: None,
        output: None, evidence: vec![], inputs: command_inputs.into(), listed: None, head: None }
}

const GONE: &str = "specs/ledger/billing/suites/gone.toml";

/// A task stacked on the open pull request of task `up`, whose branch is `t-up`, at `upstream`.
fn stacked_on(mut state: DomainState, upstream: &str) -> DomainState {
    let upstream_id = alondra_domain_model::PrId("github.com/owner/repo#1".into());
    state.pull_requests.insert(upstream_id.clone(), PullRequest {
        id: upstream_id.clone(), task_id: "up".into(), host: "github.com".into(), repository: "owner/repo".into(), number: 1, head: upstream.into(), base: "main".into(),
        state: alondra_domain_model::PrState::Open, merged_head: None, allowed_methods: vec![], review: None, aliases: Default::default(), address_read_at: 0,
        identity: Default::default(), tracking: Default::default(), missing: None, relocation_asked_at: None, branch: None,
    });
    let mut up = task(ExecutionRole::Implementer);
    up.id = "up".into();
    up.worktrees.insert("/worktrees/up".into(), alondra_domain_model::TaskWorktree { origin: alondra_domain_model::WorktreeOrigin::Task, branch: Some("t-up".into()), discard: false, end: None });
    state.tasks.insert("up".into(), up);
    state.tasks.get_mut(&TaskId::from("t")).unwrap().stack = Some(alondra_domain_model::StackDependency {
        upstream_task: "up".into(), presentation_id: InteractionId("up-result".into()), pr_id: upstream_id, head: upstream.into() });
    state
}

fn listed(repo: &Repo, state: &DomainState, tips: &Tips) -> Vec<alondra_domain_model::ValidationItem> {
    let mut command = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: String::new(), items: vec![], scope: vec![], unpassed: vec![], own_decisions: None, language: None };
    stamp_with(repo, &CommitReadings::default(), state, &mut command, tips).unwrap();
    let Command::ReadyForValidation { items, .. } = command else { unreachable!() };
    items
}

#[test]
fn a_stacked_task_lists_nothing_the_ledger_of_its_commit_holds_valid_whatever_its_base() {
    let repo = Repo::new(base());
    let head = implemented(&repo);
    let upstream = repo.commit('2', ledger_for(&repo, &head));
    let own = repo.commit('3', repo.tree(&upstream).with("README.md", "Refunds\n"));
    let state = stacked_on(state_with(task(ExecutionRole::Implementer)), &upstream);
    assert_eq!(check(&repo, state.clone()), Ok(DeliveryCheck::Validated), "the upstream's entries are valid on its worktree's commit");
    assert_eq!(named(&listed(&repo, &state, &Tips::new())), Vec::<String>::new(), "with no pull request of its own");
    let mut targeting_upstream = with_pr(state, "owner/repo", 2, &own);
    targeting_upstream.pull_requests.get_mut(&alondra_domain_model::PrId("github.com/owner/repo#2".into())).unwrap().base = "t-up".into();
    assert_eq!(named(&listed(&repo, &targeting_upstream, &Tips::new())), Vec::<String>::new(), "with its pull request on the upstream's branch");
}

#[test]
fn a_stacked_task_whose_pull_request_targets_the_default_branch_lists_nothing_its_ledger_holds_valid() {
    let repo = Repo::new(base().with("alondra.toml", &format!("{SETTINGS}ignore = [\"README.md\"]\n")));
    let head = implemented(&repo);
    let upstream = repo.commit('2', ledger_for(&repo, &head));
    let own = repo.commit('3', repo.tree(&upstream).with("README.md", "Refunds\n"));
    let state = with_pr(stacked_on(state_with(task(ExecutionRole::Implementer)), &upstream), "owner/repo", 2, &own);
    let own_id = alondra_domain_model::PrId("github.com/owner/repo#2".into());
    assert_eq!(check(&repo, state.clone()), Ok(DeliveryCheck::Validated), "the upstream's entries are valid on the commit of its pull request");
    assert_eq!(named(&listed(&repo, &state, &Tips::from([(own_id.clone(), github_base("main", sha('0')))]))), Vec::<String>::new());
    assert_eq!(named(&listed(&repo, &state, &Tips::new())), Vec::<String>::new());
    assert_eq!(named(&listed(&repo, &state, &Tips::from([(own_id, github_base("t-up", upstream.clone()))]))), Vec::<String>::new());
}

/// `billing` implemented in the repository `owner/app`.
fn in_app() -> Repo {
    let repo = Repo::new(base());
    repo.origins.lock().unwrap().insert(PathBuf::from("/worktree"), "owner/app".into());
    implemented(&repo);
    repo
}

fn record(subject: &str, kind: ValidationKind) -> Command {
    Command::RecordValidation { task_id: "t".into(), subject: subject.into(), check: kind, verdict: ValidationVerdict::Met, reasoning: Some("Checked".into()), nearest_wrong: None,
        output: None, evidence: vec![], inputs: String::new(), listed: None, head: None }
}

fn recorded_inputs(command: &Command) -> &str {
    let Command::RecordValidation { inputs, .. } = command else { unreachable!() };
    inputs
}

/// What the domain's guard says of a final delivery of the task after Alondra read it as the
/// daemon does: the commit of each open pull request and the worktree's.
fn check(repo: &Repo, mut state: DomainState) -> Result<DeliveryCheck, String> {
    let task_id = TaskId::from("t");
    let tips = state.open_prs(&state.tasks[&task_id]).map(|pr| (pr.id.clone(), github_base(&pr.base, sha('0')))).collect();
    let readings = spec_reading::read_delivery(repo, &state, &task_id, &[], &tips).map_err(|unread| unread.to_string())?;
    let task = state.tasks.get_mut(&task_id).unwrap();
    for reading in readings {
        task.validation.push_reading(reading);
    }
    let targets: Vec<DeliveryTarget> = state.open_prs(&state.tasks[&task_id]).map(|pr| DeliveryTarget::PullRequest { pr_id: pr.id.clone(), head: pr.head.clone() }).collect();
    Ok(state.delivery_check(&task_id, &targets))
}

fn named(items: &[alondra_domain_model::ValidationItem]) -> Vec<String> {
    items.iter().map(|item| format!("{} {}", item.subject, item.kind.as_str())).collect()
}

/// The task, with its pull request at the commit that adds `files` to the base, in a project whose
/// base is `base`.
fn changing(base: Tree, files: &[(String, &str)], staged: bool) -> (Repo, DomainState) {
    let repo = Repo::new(base);
    let tree = files.iter().fold(repo.tree(&sha('0')), |tree, (path, text)| tree.with(path, text));
    let head = repo.commit('1', tree);
    repo.check_out(&sha('0'));
    let mut task = task(ExecutionRole::Implementer);
    task.stages.staged = staged;
    (repo, with_pr(state_with(task), "ana/app", 1, &head))
}

fn file(path: &str) -> (String, &'static str) {
    (path.to_owned(), "x\n")
}

const REFUNDS: &str = "specs/billing/refunds.feature";
const REFUNDS_FEATURE: &str = "@spec:billing.refunds\nFeature: Refunds in two steps\n\n  @id:two\n  Scenario: A refund in two steps\n    Given a paid order of 30 EUR\n    When 10 EUR and then 5 EUR are refunded\n    Then the customer receives 15 EUR\n";

/// What the daemon answers a final delivery of the task: the refusal of its specs first, then
/// the domain's guard over what Alondra read; nothing when it is presented.
fn presenting(repo: &Repo, state: DomainState) -> Result<(), DomainError> {
    let task_id = TaskId::from("t");
    if let Some(refused) = crate::spec_checks::delivery_refusal_with(repo, &state, &task_id, &[]) {
        return Err(refused);
    }
    let deliverer = Deliverer::of(&state.tasks[&task_id]);
    check(repo, state).expect("the delivery is read").refusal_to(deliverer).map_or(Ok(()), Err)
}

/// The ledger the engine writes for every validation it lists on `commit`, met.
fn ledger_of_everything_owed(repo: &Repo, commit: &str) -> Tree {
    let tree = repo.tree(commit);
    let project = engine::load(&tree).unwrap();
    project.report(None).items.iter().filter(|item| item.state != engine::State::Valid)
        .filter_map(|item| match item.kind {
            engine::Kind::Suite => item.subject.split_once('/').map(|(component, suite)| project.suite_passed(component, suite).unwrap()),
            engine::Kind::Adequate | engine::Kind::Judged | engine::Kind::Reference => Some(project.verdict(&item.subject, item.kind, engine::Verdict::Met, &[]).unwrap()),
            engine::Kind::Passes => None,
        })
        .fold(tree, |tree, entry| tree.with_bytes(&entry.path, entry.bytes))
}

#[test]
fn a_validators_delivery_passes_when_every_ledger_entry_is_one_it_recorded_and_only_the_ledger_changed() {
    let repo = Repo::new(base());
    let head = implemented(&repo);
    let state = validated(&repo, &head, true);
    repo.commit('2', ledger_for(&repo, &head));
    assert_eq!(check(&repo, state.clone()), Ok(DeliveryCheck::Validated));
    let shown = shown_of(&repo, &state);
    let scenarios: Vec<&str> = shown.specs.iter().flat_map(|spec| &spec.scenarios).map(|scenario| scenario.id.as_str()).collect();
    assert_eq!(scenarios, ["billing.partial/part", "billing.partial/alone"]);
    let part = &shown.specs[0].scenarios[0];
    assert!(part.states.iter().all(|(_, state)| state == "valid"));
    assert_eq!((part.tests[0].path.as_str(), part.tests[0].line, part.tests[0].suites.clone()), ("crates/billing/tests/refunds.rs", 1, vec!["billing/unit".to_owned()]));
    assert_eq!(part.verdicts[0].verdict, ValidationVerdict::Met);
    assert!(shown.outside.is_empty());
}

#[test]
fn a_validators_delivery_may_also_carry_the_ledger_the_done_check_records_but_nothing_else() {
    let repo = Repo::new(base());
    let head = implemented(&repo);
    let state = validated(&repo, &head, true);
    repo.commit('2', ledger_for(&repo, &head));
    let done_check = ledger_for(&repo, &head).with(".musts/ledger/root%2Fbazel-test-root", "inputs = \"sha256:11\"\n");
    repo.commit('3', done_check.clone());
    assert_eq!(check(&repo, state.clone()), Ok(DeliveryCheck::Validated), "the check's own record, committed after the spec ledger, is not a change of the work");
    repo.commit('4', done_check.with("README.md", "Refunds\n"));
    assert_eq!(check(&repo, state), Ok(DeliveryCheck::ChangedAfterValidation { since: head, paths: vec!["README.md".into()] }), "any other file still refuses it");
}

#[test]
fn only_the_ledger_of_the_specs_and_the_one_of_the_done_check_are_left_out_of_what_a_validator_changed() {
    let paths = ["crates/billing/src/lib.rs", "specs/ledger/billing/suites/unit.toml", ".musts/ledger/root%2Fbazel-test-root", ".musts/state.sqlite", "specs/ledger-notes.md"].map(String::from).to_vec();
    assert_eq!(spec_reading::outside_ledgers(paths, &["specs/ledger/".to_owned(), spec_reading::DONE_CHECK_LEDGER.to_owned()]), ["crates/billing/src/lib.rs", ".musts/state.sqlite", "specs/ledger-notes.md"]);
}

#[test]
fn the_card_of_a_continuations_delivery_shows_what_the_validator_of_its_original_recorded() {
    let repo = Repo::new(base());
    let head = implemented(&repo);
    let mut state = validated(&repo, &head, true);
    let mut original = state.tasks.remove(&TaskId::from("t")).unwrap();
    original.id = "t-original".into();
    original.state = TaskState::Cancelled;
    let mut continuation = task(ExecutionRole::Validator);
    continuation.continues = Some(original.id.clone());
    state.tasks.insert(original.id.clone(), original);
    state.tasks.insert("t".into(), continuation);
    repo.commit('2', ledger_for(&repo, &head));
    let shown = shown_of(&repo, &state);
    assert_eq!(shown.suites.iter().map(|suite| (suite.id.as_str(), suite.verdict)).collect::<Vec<_>>(), [("billing/unit", Some(ValidationVerdict::Met))]);
    let verdicts: Vec<(&str, Option<&str>)> = shown.specs.iter().flat_map(|spec| &spec.scenarios)
        .flat_map(|scenario| scenario.verdicts.iter().map(move |verdict| (scenario.id.as_str(), verdict.reasoning.as_deref()))).collect();
    assert_eq!(verdicts, [("billing.partial/part", Some("Checked")), ("billing.partial/alone", Some("Checked"))]);
}

#[test]
fn a_ledger_written_by_hand_counts_like_any_other() {
    let repo = Repo::new(base());
    let head = implemented(&repo);
    let state = validated(&repo, &head, false);
    assert!(state.tasks[&TaskId::from("t")].validation.records.is_empty(), "no validator recorded anything");
    repo.commit('2', ledger_for(&repo, &head));
    assert_eq!(check(&repo, state), Ok(DeliveryCheck::Validated));
}

#[test]
fn a_test_weakened_after_its_judgment_leaves_the_delivery_not_validated() {
    let repo = Repo::new(base());
    let head = implemented(&repo);
    let state = validated(&repo, &head, true);
    let weakened = ledger_for(&repo, &head).with("crates/billing/tests/refunds.rs", &TESTS.replace("assert_eq!(refund(30, 10), 10);", ""));
    repo.commit('2', weakened);
    let Ok(DeliveryCheck::Listed { items, .. }) = check(&repo, state) else { panic!("the weakened test owes its judgment again") };
    assert!(named(&items).contains(&"billing.partial/part adequate".to_owned()), "{items:?}");
}

#[test]
fn anything_but_the_ledger_changed_after_the_validated_commit_is_refused() {
    let repo = Repo::new(base());
    let head = implemented(&repo);
    let state = validated(&repo, &head, true);
    repo.commit('2', ledger_for(&repo, &head).with("README.md", "Refunds\n"));
    assert_eq!(check(&repo, state), Ok(DeliveryCheck::ChangedAfterValidation { since: head.clone(), paths: vec!["README.md".into()] }));
}

#[test]
fn the_implementer_cannot_deliver_while_something_is_owed_and_delivers_as_today_when_nothing_is() {
    let repo = Repo::new(base());
    implemented(&repo);
    let state = state_with(task(ExecutionRole::Implementer));
    let owed = check(&repo, state.clone()).unwrap();
    assert_eq!(owed.refusal(Some(ExecutionRole::Implementer)).unwrap().code, "validation_required");
    let unchanged = Repo::new(ledger_for(&Repo::new(base()), &sha('0')));
    assert_eq!(check(&unchanged, state), Ok(DeliveryCheck::Validated));
}

#[test]
fn a_refusal_for_a_stale_suite_says_the_fingerprint_the_ledger_expected_and_the_one_found() {
    let repo = Repo::new(ledger_for(&Repo::new(base()), &sha('0')));
    let expected = engine::load(&repo.tree(&sha('0'))).unwrap().recorded("billing/unit", engine::Kind::Suite).unwrap().inputs;
    let changed = repo.tree(&sha('0')).with("crates/billing/src/lib.rs", "pub fn refund() { /* changed */ }\n");
    repo.commit('1', changed);
    let found = engine::load(&repo.tree(&sha('1'))).unwrap().fingerprint("billing/unit", engine::Kind::Suite).unwrap();
    let refusal = check(&repo, state_with(task(ExecutionRole::Implementer))).unwrap().refusal(Some(ExecutionRole::Implementer)).unwrap();
    let line = format!("billing/unit (suite): the ledger expects {expected}, the commit has {found}");
    assert!(refusal.message.contains(&line), "{}", refusal.message);
}

#[test]
fn a_project_without_specs_is_never_gated() {
    let repo = Repo::new(Tree(BTreeMap::new()).with("src/lib.rs", "fn main() {}\n"));
    assert_eq!(check(&repo, state_with(task(ExecutionRole::Implementer))), Ok(DeliveryCheck::NotGated));
}

#[test]
fn an_implementer_cannot_deliver_while_a_change_of_the_specs_is_open() {
    let unchanged = Repo::new(ledger_for(&Repo::new(base()), &sha('0')));
    let mut task = task(ExecutionRole::Implementer);
    task.specs.amendments.push(alondra_domain_model::SpecAmendment { id: "a1".into(), reason: "Refund in two steps".into(), state: alondra_domain_model::AmendmentState::Requested,
        files: SpecFiles::new(), before: BTreeMap::new(), check: None, card: None, words: None, summary: None, by_user: None });
    assert_eq!(check(&unchanged, state_with(task)), Ok(DeliveryCheck::SpecChangeOpen));
}

#[test]
fn the_guard_reads_the_commit_of_the_delivered_pull_request_not_the_one_checked_out() {
    let repo = Repo::new(base());
    let head = implemented(&repo);
    let validated_commit = repo.commit('2', ledger_for(&repo, &head));
    let code = repo.tree(&validated_commit).with("crates/billing/src/lib.rs", "pub fn refund(paid: u32, _: u32) -> u32 { paid }\n");
    let pushed = repo.commit('3', code);
    repo.check_out(&validated_commit);
    let state = with_pr(validated(&repo, &head, true), "ana/app", 1, &pushed);
    assert!(!check(&repo, state).unwrap().admits(), "the pull request carries code no validator checked");
    let unknown = with_pr(validated(&repo, &head, true), "ana/site", 2, &sha('9'));
    assert!(check(&repo, unknown).is_err(), "a pull request whose commit Alondra cannot read is refused, whatever a remote says");

    repo.check_out(&sha('0'));
    let implementer = with_pr(state_with(task(ExecutionRole::Implementer)), "ana/app", 1, &head);
    let owed = check(&repo, implementer).unwrap();
    assert_eq!(owed.refusal(Some(ExecutionRole::Implementer)).unwrap().code, "suites_not_passed", "checking out main does not hide the pull request");
}

#[test]
fn a_branch_that_turns_specs_off_is_refused_on_its_pull_requests_commit() {
    let repo = Repo::new(base());
    let off = repo.tree(&sha('0')).with("alondra.toml", "format = 1\n\n[specs]\nenabled = false\n")
        .with("crates/billing/src/lib.rs", "pub fn refund(paid: u32, _: u32) -> u32 { paid }\n");
    let head = repo.commit('1', off);
    repo.check_out(&sha('0'));
    let state = with_pr(state_with(task(ExecutionRole::Implementer)), "ana/app", 1, &head);
    let refused = check(&repo, state).unwrap();
    assert_eq!(refused, DeliveryCheck::SpecsDiffer { unapproved: vec!["alondra.toml in pull request ana/app#1".into()], other: vec![], missing: vec![] });
    assert_eq!(refused.refusal(Some(ExecutionRole::Implementer)).unwrap().code, "specs_differ");
}

#[test]
fn a_pull_requests_commit_is_compared_with_the_base_github_reports_never_with_the_repositorys_references() {
    let repo = Repo::new(base());
    let off = repo.tree(&sha('0')).with("alondra.toml", "format = 1\n\n[specs]\nenabled = false\n")
        .with("crates/billing/src/lib.rs", "pub fn refund(paid: u32, _: u32) -> u32 { paid }\n");
    let head = repo.commit('1', off);
    *repo.own_base.lock().unwrap() = true;
    let state = with_pr(state_with(task(ExecutionRole::Implementer)), "ana/app", 1, &head);
    assert_eq!(check(&repo, state).unwrap(), DeliveryCheck::SpecsDiffer { unapproved: vec!["alondra.toml in pull request ana/app#1".into()], other: vec![], missing: vec![] },
        "the local default branch pointed at the commit itself changes nothing");
}

#[test]
fn a_commit_that_turns_specs_off_is_never_taken_without_comparing_it_with_its_base() {
    let repo = Repo::new(base());
    let off = repo.tree(&sha('0')).with("alondra.toml", "format = 1\n\n[specs]\nenabled = false\n")
        .with("crates/billing/src/lib.rs", "pub fn refund(paid: u32, _: u32) -> u32 { paid }\n");
    let head = repo.commit('1', off);
    let state = with_pr(state_with(task(ExecutionRole::Implementer)), "ana/app", 1, &head);
    let tips = state.open_prs(&state.tasks[&TaskId::from("t")]).map(|pr| (pr.id.clone(), github_base(&pr.base, sha('8')))).collect();
    let refused = spec_reading::read_delivery(&repo, &state, &"t".into(), &[], &tips).unwrap_err().to_string();
    assert!(refused.contains("ana/app#1") && refused.contains("cannot be read"), "{refused}");
    assert!(spec_reading::read_delivery(&repo, &state, &"t".into(), &[], &Default::default()).unwrap_err().to_string().contains("did not report the base branch"));
    *repo.no_base.lock().unwrap() = true;
    assert!(spec_reading::read_delivery(&repo, &state_with(task(ExecutionRole::Implementer)), &"t".into(), &[], &Default::default()).is_err(), "a worktree commit whose base cannot be read is not read");
}

/// A task in stages of `owner/app` whose only pull request is `owner/lib#2`, at a commit holding
/// `tree` that only a worktree of `owner/lib` has; the task holds that worktree when `held`.
fn other_repository(tree: Tree, held: bool) -> (Repo, DomainState) {
    let repo = Repo::new(base());
    implemented(&repo);
    repo.origins.lock().unwrap().insert(PathBuf::from("/worktree"), "owner/app".into());
    if held {
        repo.origins.lock().unwrap().insert(PathBuf::from("/lib"), "owner/lib".into());
    }
    repo.commits.lock().unwrap().insert(sha('a'), tree);
    repo.homes.lock().unwrap().insert(sha('a'), PathBuf::from("/lib"));
    (repo, with_pr(state_with(task(ExecutionRole::Implementer)), "owner/lib", 2, &sha('a')))
}

fn read_as_delivered(repo: &Repo, state: &DomainState) -> Result<Vec<CommitReading>, DomainError> {
    let tips: BTreeMap<_, _> = state.open_prs(&state.tasks[&TaskId::from("t")]).map(|pr| (pr.id.clone(), github_base(&pr.base, sha('0')))).collect();
    spec_reading::read_delivery(repo, state, &"t".into(), &[], &tips).map_err(|unread| delivery_not_read(&unread))
}

const APPROVED_OWNS: &str = "owns = [\"crates/billing/**\", \"crates/refunds/**\"]\n";
const MAIN_TESTS: &str = "tests = [\"crates/billing/tests/*.rs\", \"crates/billing/tests/more/*.rs\"]\n";
const BOUNDARY_PATH: &str = "specs/billing/boundary.toml";

fn boundary(owns: Option<&str>, tests: Option<&str>) -> String {
    let mut text = BOUNDARY.to_owned();
    if let Some(owns) = owns { text = text.replace("owns = [\"crates/billing/**\"]\n", owns) }
    if let Some(tests) = tests { text = text.replace("tests = [\"crates/billing/tests/*.rs\"]\n", tests) }
    text
}

/// A task whose approved specs add a line to the owns list of the billing boundary, from what
/// the base branch held when it was proposed.
fn approving_boundary() -> DomainState {
    let mut task = task(ExecutionRole::Implementer);
    let text = |text: String| Some(alondra_domain_model::specs::SpecContent::Text(text));
    let files = SpecFiles::from([(BOUNDARY_PATH.to_owned(), text(boundary(Some(APPROVED_OWNS), None)))]);
    let check = alondra_domain_model::SpecCheck { mode: alondra_domain_model::SpecMode::Committed, before: SpecFiles::from([(BOUNDARY_PATH.to_owned(), text(BOUNDARY.to_owned()))]), ..Default::default() };
    task.specs.approve(&InteractionId("plan-t".into()), 1, alondra_domain_model::SpecLevel::Light, &files, &check);
    state_with(task)
}

/// What Alondra reads of the pull request's commit holding `tree`, merged with main at `moved`,
/// a commit where main added a line to the tests list of the billing boundary.
fn read_merged(tree: impl Fn(&Repo, &str) -> Tree) -> Vec<alondra_domain_model::SpecFileChange> {
    let repo = Repo::new(base());
    let moved = repo.commit('5', repo.tree(&sha('0')).with(BOUNDARY_PATH, &boundary(None, Some(MAIN_TESTS))));
    let merged = repo.commit('6', tree(&repo, &moved));
    repo.forks.lock().unwrap().insert((merged.clone(), moved.clone()), moved.clone());
    let state = approving_boundary();
    let task = &state.tasks[&TaskId::from("t")];
    spec_reading::read_commit(&repo, Path::new("/worktree"), &spec_reading::ApprovedFiles::new(&repo, &state, task, Path::new("/worktree")), &merged, Some(&github_base("main", moved)))
        .unwrap().spec_changes
}

/// The task's own worktree holding the approved boundary as approved, and a worktree of
/// `owner/lib` with specs of its own, changed from its base and without the billing boundary.
fn with_lib_worktree() -> (Repo, DomainState) {
    let repo = Repo::new(base());
    let lib_base = Tree(BTreeMap::new()).with("alondra.toml", SETTINGS).with("specs/parser/grammar.feature", "Feature: Grammar\n");
    repo.commits.lock().unwrap().insert(sha('k'), lib_base.clone());
    repo.commits.lock().unwrap().insert(sha('l'), lib_base.with("specs/parser/grammar.feature", "Feature: Grammar of the config\n"));
    repo.checkouts.lock().unwrap().insert(PathBuf::from("/lib"), (sha('l'), sha('k')));
    repo.origins.lock().unwrap().insert(PathBuf::from("/worktree"), "owner/app".into());
    repo.origins.lock().unwrap().insert(PathBuf::from("/lib"), "owner/lib".into());
    repo.commit('1', repo.tree(&sha('0')).with(BOUNDARY_PATH, &boundary(Some(APPROVED_OWNS), None)));
    (repo, approving_boundary())
}

/// A task in stages that approved each `(path, before, approved)`.
fn approving(files: &[(&str, &str, &str)]) -> DomainState {
    let text = |text: &str| Some(alondra_domain_model::specs::SpecContent::Text(text.to_owned()));
    let approved = files.iter().map(|(path, _, approved)| ((*path).to_owned(), text(approved))).collect::<SpecFiles>();
    let before = files.iter().map(|(path, before, _)| ((*path).to_owned(), text(before))).collect::<SpecFiles>();
    let check = alondra_domain_model::SpecCheck { mode: alondra_domain_model::SpecMode::Committed, before, ..Default::default() };
    let mut task = task(ExecutionRole::Implementer);
    task.specs.approve(&InteractionId("plan-t".into()), 1, alondra_domain_model::SpecLevel::Light, &approved, &check);
    state_with(task)
}

fn numbered(number: u64) -> alondra_domain_model::PrId {
    alondra_domain_model::PrId(format!("github.com/ana/app#{number}"))
}

fn ended(mut state: DomainState, number: u64, as_: alondra_domain_model::PrState) -> DomainState {
    let pr = state.pull_requests.get_mut(&numbered(number)).unwrap();
    pr.state = as_;
    pr.merged_head = (as_ == alondra_domain_model::PrState::Merged).then(|| pr.head.clone());
    state
}

fn in_stack(mut state: DomainState, number: u64, branch: &str, base: &str) -> DomainState {
    let pr = state.pull_requests.get_mut(&numbered(number)).unwrap();
    (pr.branch, pr.base) = (Some(branch.into()), base.into());
    state
}

/// What the specs and the bases of a final delivery of `targets` refuse, the worktree at `head`
/// leaving its base at `base` and GitHub reporting each open pull request's base branch at `tips`.
fn refused_presenting(repo: &Repo, mut state: DomainState, targets: &[DeliveryTarget], (head, base): (&str, &str), tips: &[(u64, &str)]) -> Option<(String, String)> {
    let task_id = TaskId::from("t");
    repo.origins.lock().unwrap().insert("/worktree".into(), "ana/app".into());
    repo.checkouts.lock().unwrap().insert("/worktree".into(), (head.into(), base.into()));
    *repo.own_base.lock().unwrap() = head == base;
    if let Some(refused) = crate::spec_checks::delivery_refusal_with(repo, &state, &task_id, targets) {
        return Some((refused.code, refused.message));
    }
    let tips = tips.iter().map(|(number, tip)| (numbered(*number), github_base(&state.pull_requests[&numbered(*number)].base, (*tip).into()))).collect();
    for reading in spec_reading::read_delivery(repo, &state, &task_id, targets, &tips).expect("the delivery is read") {
        state.tasks.get_mut(&task_id).unwrap().validation.push_reading(reading);
    }
    let delivered = state.with_open_prs(&task_id, targets);
    let refused = state.delivery_check(&task_id, &delivered).refusal(Some(ExecutionRole::Implementer))?;
    ["specs_differ", "pr_base_unexpected", "validation_unread"].contains(&refused.code.as_str()).then_some((refused.code, refused.message))
}

/// `refused_presenting` every open pull request of the task, or a text when it has none.
fn refused_for_its_specs(repo: &Repo, state: DomainState, worktree: (&str, &str), tips: &[(u64, &str)]) -> Option<(String, String)> {
    let open: Vec<DeliveryTarget> = state.open_prs(&state.tasks[&TaskId::from("t")]).map(|pr| DeliveryTarget::PullRequest { pr_id: pr.id.clone(), head: pr.head.clone() }).collect();
    let targets = if open.is_empty() { vec![DeliveryTarget::Text { text: "Done".into() }] } else { open };
    refused_presenting(repo, state, &targets, worktree, tips)
}

const CODE: &str = "crates/billing/src/lib.rs";

/// Pull request #5 holding `first` in the billing boundary and #6, whose worktree is checked
/// out, holding `second`; `None` leaves it as main has it. The approved change adds a line to it.
fn two_pull_requests(first: Option<&str>, second: Option<&str>) -> Option<(String, String)> {
    let repo = Repo::new(base());
    let holding = |digit: char, text: Option<&str>| {
        let tree = repo.tree(&sha('0')).with(CODE, &format!("pub fn part_{digit}() {{}}\n"));
        repo.commit(digit, match text { Some(text) => tree.with(BOUNDARY_PATH, text), None => tree })
    };
    let (five, six) = (holding('1', first), holding('2', second));
    let state = with_pr(with_pr(approving(&[(BOUNDARY_PATH, BOUNDARY, &boundary(Some(APPROVED_OWNS), None))]), "ana/app", 5, &five), "ana/app", 6, &six);
    refused_for_its_specs(&repo, state, (&five, &sha('0')), &[(5, &sha('0')), (6, &sha('0'))])
}

/// The approved line, merged with pull request #5, that main changed afterwards.
fn merged_then_changed_on_main() -> (Repo, DomainState, String) {
    let repo = Repo::new(base());
    let approved = boundary(Some(APPROVED_OWNS), None);
    let merged = repo.commit('1', repo.tree(&sha('0')).with(BOUNDARY_PATH, &approved));
    let main = repo.commit('5', repo.tree(&sha('0')).with(BOUNDARY_PATH, &boundary(Some("owns = [\"crates/billing/**\", \"crates/refunds/mod.rs\"]\n"), None)));
    let state = with_pr(approving(&[(BOUNDARY_PATH, BOUNDARY, &approved)]), "ana/app", 5, &merged);
    (repo, ended(state, 5, alondra_domain_model::PrState::Merged), main)
}

/// The approved line merged with pull request #5 and reverted on main since: it applies again.
fn merged_then_reverted_on_main() -> (Repo, DomainState, String) {
    let (repo, state, _) = merged_then_changed_on_main();
    let main = repo.commit('4', repo.tree(&sha('0')).with(CODE, "pub fn moved_on() {}\n"));
    (repo, state, main)
}

#[test]
fn an_approved_file_the_task_below_merged_is_not_asked_of_the_one_stacked_on_it() {
    let (repo, mut state, main) = merged_then_reverted_on_main();
    let mut below = state.tasks[&TaskId::from("t")].clone();
    below.id = "below".into();
    let task = state.tasks.get_mut(&TaskId::from("t")).unwrap();
    (task.specs.approved, task.pr_id) = (None, None);
    task.stack = Some(alondra_domain_model::StackDependency { upstream_task: "below".into(), presentation_id: "result-below".into(), pr_id: numbered(5), head: sha('1') });
    state.pull_requests.get_mut(&numbered(5)).unwrap().task_id = "below".into();
    state.tasks.insert("below".into(), below);
    let head = repo.commit('6', repo.tree(&main).with(CODE, "pub fn other() {}\n"));
    let state = with_pr(state, "ana/app", 6, &head);
    assert_eq!(refused_for_its_specs(&repo, state, (&head, &main), &[(6, &main)]), None);
}

/// Pull request #5, merged at commit 2 with the approved line of the billing boundary, and commit
/// 1 of its history, which holds another line there and is what the task's worktree is at. The
/// engine lists the suite of billing as not validated on both.
fn at_a_merged_commit() -> (Repo, DomainState, String, String) {
    let repo = Repo::new(base());
    let approved = boundary(Some(APPROVED_OWNS), None);
    let earlier = repo.commit('1', repo.tree(&sha('0')).with(BOUNDARY_PATH, &boundary(Some("owns = [\"crates/billing/**\", \"crates/refunds/mod.rs\"]\n"), None)));
    let merged = repo.commit('2', repo.tree(&earlier).with(BOUNDARY_PATH, &approved));
    repo.forks.lock().unwrap().insert((earlier.clone(), merged.clone()), earlier.clone());
    repo.check_out(&earlier);
    let state = ended(with_pr(approving(&[(BOUNDARY_PATH, BOUNDARY, &approved)]), "ana/app", 5, &merged), 5, alondra_domain_model::PrState::Merged);
    (repo, state, earlier, merged)
}

/// What the daemon answers a text presented as the final result with the worktree at `head`,
/// which leaves main at commit 0.
fn presenting_text(repo: &Repo, state: DomainState, head: &str) -> Result<(), DomainError> {
    repo.origins.lock().unwrap().insert("/worktree".into(), "ana/app".into());
    repo.checkouts.lock().unwrap().insert("/worktree".into(), (head.into(), sha('0')));
    presenting(repo, state)
}

#[test]
fn a_result_is_compared_when_git_cannot_read_the_merged_commit_or_nothing_merged() {
    let (repo, state, earlier, merged) = at_a_merged_commit();
    let closed = ended(state.clone(), 5, alondra_domain_model::PrState::Closed);
    assert_eq!(presenting_text(&repo, closed, &earlier).unwrap_err().code, "specs_differ", "closed without merging");
    repo.failing.lock().unwrap().insert(merged);
    assert_eq!(presenting_text(&repo, state, &earlier).unwrap_err().code, "specs_differ", "the merged commit is unread");
}

#[test]
fn a_text_result_of_a_task_that_merged_nothing_owes_its_approved_files() {
    let repo = Repo::new(base());
    let state = approving(&[(BOUNDARY_PATH, BOUNDARY, &boundary(Some(APPROVED_OWNS), None))]);
    let (code, message) = refused_for_its_specs(&repo, state, (&sha('0'), &sha('0')), &[]).expect("refused");
    assert!(code == "specs_differ" && message.contains(BOUNDARY_PATH), "{message}");
}

const PARTIAL: &str = "specs/billing/partial.feature";

/// Pull request #1, on the branch `parser`, with the first approved file, and #2 above it, on
/// the branch `printer`, with both.
fn stack() -> (Repo, DomainState) {
    let repo = Repo::new(base());
    let owns = boundary(Some(APPROVED_OWNS), None);
    let partial = FEATURE.replace("10 EUR are refunded", "12 EUR are refunded");
    assert_ne!(partial, FEATURE);
    let low = repo.commit('1', repo.tree(&sha('0')).with(BOUNDARY_PATH, &owns));
    let high = repo.commit('2', repo.tree(&low).with(PARTIAL, &partial));
    let state = approving(&[(BOUNDARY_PATH, BOUNDARY, &owns), (PARTIAL, FEATURE, &partial)]);
    let state = with_pr(with_pr(state, "ana/app", 1, &low), "ana/app", 2, &high);
    (repo, in_stack(in_stack(state, 1, "parser", "main"), 2, "printer", "parser"))
}

fn at(number: u64, digit: char) -> DeliveryTarget {
    DeliveryTarget::PullRequest { pr_id: numbered(number), head: sha(digit) }
}

/// A worktree of `owner/lib` on `parse-config` in a folder of its own, and the command that
/// registers `owner/lib#2` for the task naming it.
fn named_worktree() -> (PathBuf, Repo, Command) {
    let top = PathBuf::from("/worktrees/lib/t");
    let repo = Repo::new(base());
    repo.origins.lock().unwrap().insert(top.clone(), "owner/lib".into());
    repo.branches.lock().unwrap().insert(top.clone(), "parse-config".into());
    let command = Command::RegisterPr {
        task_id: "t".into(), pr_id: alondra_domain_model::PrId("github.com/owner/lib#2".into()), host: "github.com".into(), repository: "owner/lib".into(),
        number: 2, head: sha('a'), base: "main".into(), allowed_methods: vec![alondra_domain_model::MergeMethod::Squash],
        branch: Some("parse-config".into()), worktree: Some("/worktrees/lib/t/.".into()),
    };
    (top, repo, command)
}

fn git_lists(_: &Path) -> Result<(), String> { Ok(()) }

fn named_refusal(repo: &Repo, state: &DomainState, registrable: &dyn Fn(&Path) -> Result<(), String>, mut command: Command) -> String {
    let before = command.clone();
    let refused = stamp_named_worktree(repo, registrable, state, &mut command).expect_err("the worktree is refused");
    assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("pr_worktree_refused", Some("worktree")));
    assert_eq!(command, before, "a refused command is left as it was");
    refused.message
}

#[test]
fn a_validator_never_delivers_code_of_its_own_even_after_its_round_moved_to_that_commit() {
    let repo = Repo::new(base());
    let handed_over = implemented(&repo);
    let own_code = repo.commit('3', repo.tree(&handed_over).with("crates/billing/src/lib.rs", "pub fn refund(paid: u32, _: u32) -> u32 { paid }\n"));
    let mut state = validated(&repo, &own_code, true);
    state.tasks.get_mut(&TaskId::from("t")).unwrap().validation.rounds[0].implemented = handed_over.clone();
    repo.commit('4', ledger_for(&repo, &own_code));
    assert_eq!(check(&repo, state), Ok(DeliveryCheck::ChangedAfterValidation { since: handed_over, paths: vec!["crates/billing/src/lib.rs".into()] }));
}

const CATALOG: &str = "crates/catalog/src/lib.rs";

/// The commit `c1` the implementer handed over, forked from `main` at the base commit, and the
/// commit `b2` main moved to, which changed only the catalog.
fn base_moved_on(repo: &Repo) -> (String, String) {
    let handed_over = implemented(repo);
    let moved = repo.commit('5', repo.tree(&sha('0')).with(CATALOG, "pub fn list() {}\n"));
    repo.forks.lock().unwrap().insert((handed_over.clone(), moved.clone()), sha('0'));
    (handed_over, moved)
}

/// What Alondra reads as changed after validation on `commit`, against main at `tip`, for the
/// round that validated `handed_over`.
fn changed_after_validation(repo: &Repo, handed_over: &str, commit: &str, tip: &str) -> Vec<String> {
    let state = validated(repo, handed_over, true);
    let task = &state.tasks[&TaskId::from("t")];
    let reading = spec_reading::read_commit(repo, Path::new("/worktree"), &spec_reading::ApprovedFiles::new(repo, &state, task, Path::new("/worktree")), commit, Some(&github_base("main", tip.to_owned()))).unwrap();
    reading.changed
}

#[test]
fn a_commit_the_branch_was_rebased_away_from_does_not_count_as_changed_after_validation() {
    let repo = Repo::new(base());
    let (handed_over, moved) = base_moved_on(&repo);
    let rebased = repo.commit('6', repo.tree(&moved).with("crates/billing/src/lib.rs", "pub fn refund(paid: u32, _: u32) -> u32 { paid }\n"));
    repo.forks.lock().unwrap().insert((rebased.clone(), handed_over.clone()), sha('0'));
    assert_eq!(changed_after_validation(&repo, &handed_over, &rebased, &moved), Vec::<String>::new());
}

const MONEY: &str = "crates/billing/src/money.rs";

/// Main moved from the base commit to `b2`, which changed the billing crate and with it the
/// fingerprint of its suite; the task's pull request is open at `handed_over`.
fn billing_moved_on(repo: &Repo, handed_over: &str) -> (DomainState, Tips) {
    let moved = repo.commit('5', repo.tree(&sha('0')).with(MONEY, "pub fn cents(amount: u32) -> u32 { amount * 100 }\n"));
    repo.forks.lock().unwrap().insert((handed_over.to_owned(), moved.clone()), sha('0'));
    let state = with_pr(validated(repo, handed_over, false), "owner/repo", 7, handed_over);
    let tips = state.open_prs(&state.tasks[&TaskId::from("t")]).map(|pr| (pr.id.clone(), github_base("main", moved.clone()))).collect();
    (state, tips)
}

fn suite_inputs(repo: &Repo, commit: &str) -> String {
    engine::load(&repo.tree(commit)).unwrap().fingerprint("billing/unit", engine::Kind::Suite).unwrap()
}

fn recorded_at(repo: &Repo, state: &DomainState, tips: &Tips) -> (String, Option<String>) {
    let mut command = record("billing/unit", ValidationKind::Suite);
    stamp_with(repo, &CommitReadings::default(), state, &mut command, tips).unwrap();
    let Command::RecordValidation { inputs, head, .. } = command else { unreachable!() };
    (inputs, head)
}

#[test]
fn a_pull_request_whose_worktree_is_gone_cannot_be_read() {
    let repo = Repo::new(base());
    let head = implemented(&repo);
    *repo.gone.lock().unwrap() = true;
    let state = with_pr(state_with(task(ExecutionRole::Implementer)), "ana/app", 1, &head);
    assert!(check(&repo, state).is_err());
    assert_eq!(check(&repo, state_with(task(ExecutionRole::Implementer))), Ok(DeliveryCheck::NotGated), "no worktree and no pull request deliver no commit");
}

/// What a final delivery of a pull request at `sha('a')` reads: the pull request's commit
/// against the base GitHub reports at `tip`, then the same commit at the task's worktree.
fn delivery_readings(tip: char) -> [CommitReading; 2] {
    readings_of('a', tip, &[])
}

/// The same delivery of `commit`, as a daemon that kept the ledger files its branch changed,
/// `stored`, wrote it: a reading now ignores what it kept of the ledger.
fn readings_of(commit: char, tip: char, stored: &[&str]) -> [CommitReading; 2] {
    let ledger: Vec<serde_json::Value> = stored.iter().map(|_| serde_json::json!({ "subject": "billing/unit", "kind": "suite", "inputs": "sha256:unit", "verdict": "met" })).collect();
    let reading = |worktree: bool, tip: Option<String>| serde_json::from_value(serde_json::json!({
        "commit": sha(commit), "worktree": worktree, "specs": true, "ledger": ledger, "stray": stored, "base": sha('b'), "tip": tip,
    })).expect("a reading as the daemon writes it");
    [reading(false, Some(sha(tip))), reading(true, None)]
}

/// A task without stages reads only its pull request at its first delivery; once that reading
/// says the project uses specs, the task validates itself and every next delivery also reads
/// the worktree's commit. The pull request's reading, already the task's last, changes nothing,
/// so the worktree's reading of the same commit comes at the same revision.
#[test]
fn a_final_delivery_presented_again_records_its_readings_again_whatever_changed_since() {
    use crate::engine_tests::engine_fixtures::owner::{Slice, TASK};
    let slice = Slice::new();
    let domain: &dyn Runtime = &*slice.domain;
    let task = TaskId::from(TASK);
    let [of_pr, _] = delivery_readings('c');
    record_reading(domain, &task, of_pr).unwrap();
    for (attempt, tip) in [(1, 'c'), (2, 'c'), (3, 'd'), (4, 'd')] {
        for reading in delivery_readings(tip) {
            record_reading(domain, &task, reading).unwrap_or_else(|error| panic!("attempt {attempt}: {error}"));
        }
        let state = domain.state();
        let held = &state.tasks[&task].validation;
        assert_eq!(held.reading_of(&sha('a'), false).and_then(|reading| reading.tip.clone()), Some(sha(tip)), "attempt {attempt}");
        assert!(held.reading_of(&sha('a'), true).is_some(), "attempt {attempt}");
    }
}

/// Alondra updates the branch of a delivered task with its base and takes the base's ledger
/// files: the commit delivered before showed the branch's own ledger changes, and Alondra
/// reads the updated commit's pull request on its own. The next delivery reads that pull
/// request again, a reading the task already holds, and then the worktree's at the same revision.
#[test]
fn a_delivery_after_its_branch_takes_the_bases_ledger_records_its_readings_again() {
    use crate::engine_tests::engine_fixtures::owner::{Slice, TASK};
    let slice = Slice::new();
    let domain: &dyn Runtime = &*slice.domain;
    let task = TaskId::from(TASK);
    for reading in readings_of('a', 'c', &["specs/ledger/task-flow/suites/views.toml"]) {
        record_reading(domain, &task, reading).unwrap();
    }
    let [updated, _] = readings_of('e', 'd', &[]);
    record_reading(domain, &task, updated).unwrap();
    for attempt in 1..=2 {
        for reading in readings_of('e', 'd', &[]) {
            record_reading(domain, &task, reading).unwrap_or_else(|error| panic!("attempt {attempt}: {error}"));
        }
        let state = domain.state();
        let held = &state.tasks[&task].validation;
        for worktree in [false, true] {
            let kept = held.reading_of(&sha('e'), worktree).unwrap_or_else(|| panic!("attempt {attempt}: no reading"));
            assert_eq!(kept.base, Some(sha('b')), "attempt {attempt}");
        }
    }
}

#[test]
fn a_reading_the_journal_refuses_says_why_and_never_that_the_worktree_is_unreadable() {
    let slice = crate::engine_tests::engine_fixtures::owner::Slice::new();
    let [reading, _] = delivery_readings('c');
    let refused = record_reading(&*slice.domain, &TaskId::from("t-gone"), reading).unwrap_err();
    assert_eq!(refused.code, "not_found", "{refused}");
}

/// What Alondra does with a task of a project whose specs Probata reads. The readings are the
/// ones the engine gives, as its own tests check them.
mod probata;

// spec: delivery-card/agent-actions/a-final-result-carries-its-buttons
// spec: delivery-card/agent-actions/an-action-done-on-other-code-is-not-done
#[test]
fn alondra_reads_the_commit_and_the_worktree_for_the_buttons_in_place_of_what_is_sent() {
    let repo = Repo::new(Tree(BTreeMap::new()));
    let delivered = repo.commit('1', Tree(BTreeMap::new()));
    let state = DomainState::new("epoch");
    let mut card = CardSpec::delivery("Review the result", &[], true);
    card.actions = Some(Box::new(alondra_domain_model::DeliveryActions { commit: Some(sha('9')), list: vec![] }));
    let mut present = Command::PresentResult { attachments: vec![], task_id: "t".into(), interaction_id: "r".into(), body: "Done".into(),
        is_final: true, nothing_to_review: false, targets: vec![], checklist: vec![], card };
    assert!(reads_the_worktree_for_actions(&present));
    stamp_actions(&repo, &state, &mut present).unwrap();
    let Command::PresentResult { card, .. } = &present else { unreachable!() };
    assert_eq!(card.actions.as_ref().unwrap().commit, Some(delivered));

    let moved = repo.commit('2', Tree(BTreeMap::new()));
    *repo.dirty.lock().unwrap() = vec!["src/lib.rs".into()];
    let mut report = Command::ReportAction { task_id: "t".into(), run: "r-a1".into(), outcome: alondra_domain_model::ActionOutcome::Done,
        text: "Installed".into(), head: Some(sha('1')), dirty: false };
    assert!(reads_the_worktree_for_actions(&report));
    stamp_actions(&repo, &state, &mut report).unwrap();
    let Command::ReportAction { head, dirty, .. } = report else { unreachable!() };
    assert_eq!((head, dirty), (Some(moved), true));
}
