use super::*;
use alondra_domain_model::specs::{self, Files, SpecFile, SpecFiles, SpecLevel};
use alondra_domain_model::{CardKind, CardSpec, ContentKind, Hold, InteractionId, TaskId, ValidationKind};
use alondra_domain_model::{Instruction, MergeBlocker, MergeMethod, MergeVerdict, ProviderPrKey, PullRequest};
use alondra_engine_doubles::github::Offline;
use alondra_engine_ports::branch_refresh::{BranchRefresher, Planned, Refresh};
use alondra_engine_ports::github::{Pending, PrMerger, Status};
use alondra_engine_ports::spec_worktrees::{FileBytes, SpecSource, SpecWorktrees};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

#[path = "validation_calls_tests/branch_update_tests.rs"]
mod branch_update_tests;
#[path = "validation_calls_tests/github_reads_tests.rs"]
mod github_reads_tests;
#[path = "validation_calls_tests/pr_records_tests.rs"]
mod pr_records_tests;

const SETTINGS: &str = "format = 1\n\n[specs]\nenabled = true\n";
const BOUNDARY: &str = "id = \"billing\"\nowns = [\"crates/billing/**\"]\n\n[[suite]]\nid = \"unit\"\nrun = [\"true\"]\ntests = [\"crates/billing/tests/*.rs\"]\n";
const FEATURE: &str = "@spec:billing.partial\nFeature: Partial refunds\n\n  @id:part\n  Scenario: Part of an order\n    Given a paid order of 30 EUR\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n\n  @id:alone @boundary:dependencies\n  Scenario: Billing uses no other component\n    Given the billing crate\n    When its dependencies are listed\n    Then none is another component\n";
const TESTS: &str = "// spec: billing.partial/part\n#[test]\nfn part() { assert_eq!(refund(30, 10), 10); }\n\n// spec: billing.partial/alone\n#[test]\nfn alone() { assert!(dependencies().is_empty()); }\n";
const TASK: &str = "vt";
const BASE: &str = "0000000000000000000000000000000000000000";
const HEAD: &str = "1111111111111111111111111111111111111111";
const WAITS: std::time::Duration = std::time::Duration::from_secs(60);
const MCP_GIVES_UP_AFTER: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(Clone)]
struct Tree(BTreeMap<String, Vec<u8>>);
impl Files for Tree {
    fn paths(&self) -> Vec<String> { self.0.keys().cloned().collect() }
    fn read(&self, path: &str) -> Option<Vec<u8>> { self.0.get(path).cloned() }
}
fn tree(code: &str) -> Tree {
    Tree([("alondra.toml", SETTINGS), ("specs/billing/boundary.toml", BOUNDARY), ("specs/billing/partial.feature", FEATURE),
        ("crates/billing/tests/refunds.rs", TESTS), ("crates/billing/src/lib.rs", code)]
        .into_iter().map(|(path, text)| (path.to_owned(), text.as_bytes().to_vec())).collect())
}

/// The task's repository in git: its base and the commit it validates, with git held up while
/// `slow` is set, the number of times each commit's files were read, and how many times each
/// call that is never kept between calls was asked.
#[derive(Default)]
struct SlowGit {
    slow: (Mutex<bool>, Condvar),
    reads: Mutex<BTreeMap<String, usize>>,
    asked: Mutex<BTreeMap<&'static str, usize>>,
    /// Whether the task has a second worktree, on the branch `printer`.
    second: Mutex<bool>,
}
impl SlowGit {
    fn hold(&self, slow: bool) {
        *self.slow.0.lock().unwrap() = slow;
        self.slow.1.notify_all();
    }
    fn git(&self) {
        let held = self.slow.0.lock().unwrap();
        drop(self.slow.1.wait_while(held, |slow| *slow).unwrap());
    }
    fn reads(&self, commit: &str) -> usize {
        self.reads.lock().unwrap().get(commit).copied().unwrap_or(0)
    }
    fn ask(&self, call: &'static str) {
        *self.asked.lock().unwrap().entry(call).or_default() += 1;
        self.git();
    }
    /// Each ready_for_validation asks once for uncommitted work and each record once for the
    /// commit its worktree is at, before git lets them go on, so this counts the calls that ran
    /// their own work.
    fn asked(&self, call: &str) -> usize {
        self.asked.lock().unwrap().get(call).copied().unwrap_or(0)
    }
}
/// Lets git go on when the test ends, failed or not, so no read is left waiting.
struct Released(Arc<SlowGit>);
impl Drop for Released {
    fn drop(&mut self) {
        self.0.hold(false);
    }
}

impl SpecWorktrees for SlowGit {
    fn own(&self, _: &alondra_domain_model::DomainState, _: &TaskId) -> Option<PathBuf> { Some(PathBuf::from("/worktree")) }
    fn repository(&self, _: &alondra_domain_model::DomainState, _: &TaskId) -> Option<PathBuf> { Some(PathBuf::from("/worktree")) }
    fn all(&self, _: &alondra_domain_model::DomainState, _: &TaskId) -> Vec<PathBuf> {
        let second = self.second.lock().unwrap().then(|| PathBuf::from("/second"));
        std::iter::once(PathBuf::from("/worktree")).chain(second).collect()
    }
    fn checked_out_branch(&self, root: &Path) -> Option<String> { Some(if root == Path::new("/second") { "printer" } else { "parser" }.into()) }
    fn head(&self, root: &Path) -> Result<SpecSource, String> { self.commit(root, HEAD) }
    fn base(&self, root: &Path) -> Result<SpecSource, String> { self.commit(root, BASE) }
    fn head_commit(&self, _: &Path) -> Result<String, String> { self.ask("head_commit"); Ok(HEAD.into()) }
    fn commit(&self, _: &Path, commit: &str) -> Result<SpecSource, String> {
        self.git();
        *self.reads.lock().unwrap().entry(commit.to_owned()).or_default() += 1;
        if commit != HEAD { return Ok(Box::new(tree("pub fn refund() {}\n"))); }
        let mut head = tree("pub fn refund(paid: u32, part: u32) -> u32 { part.min(paid) }\n");
        let entry = specs::engine::load(&head).unwrap().suite_passed("billing", "unit").unwrap();
        head.0.insert(entry.path, entry.bytes);
        Ok(Box::new(head))
    }
    fn base_commit(&self, _: &Path, _: &str) -> Result<String, String> { self.ask("base_commit"); Ok(BASE.into()) }
    fn merge_base(&self, _: &Path, _: &str, _: &str) -> Result<String, String> { self.ask("merge_base"); Ok(BASE.into()) }
    fn changed(&self, _: &Path, _: &str, _: &str) -> Result<Vec<String>, String> { self.git(); Ok(vec!["crates/billing/src/lib.rs".into()]) }
    fn uncommitted(&self, _: &Path) -> Result<Vec<String>, String> { self.ask("uncommitted"); Ok(vec![]) }
    fn settings(&self, _: &Path) -> Result<Option<Vec<u8>>, String> { Ok(Some(SETTINGS.as_bytes().to_vec())) }
    fn file(&self, _: &Path, path: &str, _: usize) -> Result<Vec<u8>, String> { Err(format!("{path} is not read here")) }
    fn write(&self, _: &Path, _: &FileBytes) -> Result<BTreeMap<String, String>, String> { Ok(BTreeMap::new()) }
}

impl Fixture {
    fn run_as(&mut self, actor: Actor, command: Command) {
        self.next_id += 1;
        let state = self.domain.state().unwrap();
        let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(),
            command_id: format!("vertical-{}", self.next_id).into(), expected_revision: state.revision, command };
        let kind = serde_json::to_value(&envelope.command).unwrap()["kind"].clone();
        self.domain.execute(&actor, &envelope, None, || Ok(())).unwrap_or_else(|error| panic!("{kind}: {error:?}"));
    }

    /// Task `vt` without stages, at work on agent-a, whose plan and specs the user approved,
    /// in a repository whose git is `git`.
    async fn approved(&mut self, git: Arc<SlowGit>) {
        self.domain.ports().provide::<dyn SpecWorktrees>(git);
        self.producer(true, json!({"kind":"create_request", "request_id":"request-vt", "body":"Refund part of an order"})).await;
        let cwd = self.home.to_str().unwrap().to_owned();
        self.producer(true, json!({"kind":"create_task", "task_id":TASK, "request_id":"request-vt", "title":"Refund part of an order",
            "agent_id":"agent-a", "review_prs":false, "dependencies":[], "stack":null,
            "launch":{"name":"app/vt", "cwd":cwd, "model":"sonnet", "reason":"clear change", "mission":"Implement the requested change.\nVerify its behavior with the relevant tests."}})).await;
        self.run_as(Actor::System, Command::RecordTaskStages { task_id: TASK.into(), staged: false, reason: "Simple work".into(), selections: BTreeMap::new() });
        let (path, text) = ("specs/billing/partial.feature", FEATURE.replace("receives 10 EUR", "receives exactly 10 EUR"));
        let changes: SpecFiles = [(path.to_owned(), Some(text.as_str().into()))].into_iter().collect();
        let check = specs::check(&tree("pub fn refund() {}\n"), &changes, &specs::NoImages);
        self.run_as(Actor::Agent { agent_id: "agent-a".into() }, Command::ProposeSpecs { task_id: TASK.into(), level: SpecLevel::Light,
            files: vec![SpecFile::of(path.into(), Some(text.as_str().into()))], check, summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) });
        let body = "- [ ] Refund part of an order (billing.partial/part)\n";
        let card = CardSpec::new(CardKind::Review, "Review the plan").content(ContentKind::Plan, body);
        self.run_as(Actor::System, Command::HoldHook { interaction_id: "vt-plan".into(), task_id: TASK.into(), agent_id: "agent-a".into(), hold: Hold::Plan,
            body: body.into(), options: Hold::Plan.options_offering(false), card });
        self.run_as(Actor::User { user_id: "fixture-user".into() }, Command::AnswerQuestion { attachments: vec![],
            interaction_id: "vt-plan".into(), option_id: Hold::APPROVE.into(), inputs: Default::default() });
        let due = self.domain.state().unwrap().tasks[&TaskId::from(TASK)].specs.due();
        self.run_as(Actor::System, Command::RecordSpecsWritten { task_id: TASK.into(),
            written: due.iter().map(|(path, text)| (path.clone(), specs::fingerprint(text.as_ref()))).collect() });
    }

    /// `approved`, with its round of validation open on HEAD.
    async fn validating(&mut self, git: Arc<SlowGit>) {
        self.approved(git).await;
        let ready = self.ready();
        let (status, body) = self.post(&self.agent, &ready).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(self.rounds(), [(HEAD.to_owned(), true)]);
    }

    /// Holds git up and shortens the answer to the node's wait, so a call that waits on git is
    /// answered still under way. Setting up the round runs under Alondra's own wait: a short
    /// one is spent before a busy machine finishes the first read.
    fn hold_git(&self, git: &SlowGit) {
        self.answering_within(ANSWER_WITHIN);
        git.hold(true);
    }

    fn ready(&mut self) -> Value {
        let mut envelope = self.envelope(json!({"kind":"ready_for_validation", "task_id":TASK}));
        envelope["expected_revision"] = json!(0);
        envelope
    }

    /// What the MCP server sends for a record: a new command id on every send.
    fn record(&mut self, subject: &str, check: &str) -> Value {
        let mut envelope = self.envelope(json!({"kind":"record_validation", "task_id":TASK, "subject":subject, "check":check, "verdict":"met",
            "reasoning":"The test checks the refunded amount", "nearest_wrong":"Refunding the whole order"}));
        envelope["expected_revision"] = json!(0);
        envelope
    }

    /// What the MCP server sends for a list of results: one record per item the round owes,
    /// each as the validator would record it.
    fn record_batch(&mut self, results: Vec<Value>) -> Value {
        let mut envelope = self.envelope(json!({"kind":"record_validations", "task_id":TASK, "results":results}));
        envelope["expected_revision"] = json!(0);
        envelope
    }

    /// A result for every validation of the round, the judged one unmet.
    fn owed_results(&self) -> Vec<Value> {
        let state = self.domain.state().unwrap();
        state.tasks[&TaskId::from(TASK)].validation.current().unwrap().items.iter().map(|item| {
            let verdict = if item.kind == ValidationKind::Judged { "unmet" } else { "met" };
            let mut result = json!({"subject":item.subject, "check":item.kind.as_str(), "verdict":verdict});
            if item.kind.judgment() { result["reasoning"] = json!("The test checks the refunded amount"); }
            if item.kind == ValidationKind::Adequate { result["nearest_wrong"] = json!("Refunding the whole order"); }
            if item.kind == ValidationKind::Suite { result["output"] = json!("test result: ok. 12 passed"); }
            result
        }).collect()
    }

    fn all_records(&self) -> Vec<alondra_domain_model::ValidationRecord> {
        self.domain.state().unwrap().tasks[&TaskId::from(TASK)].validation.records.clone()
    }

    fn records(&self, subject: &str, kind: ValidationKind) -> Vec<alondra_domain_model::ValidationRecord> {
        let state = self.domain.state().unwrap();
        state.tasks[&TaskId::from(TASK)].validation.records.iter().filter(|record| record.subject == subject && record.kind == kind).cloned().collect()
    }

    fn rounds(&self) -> Vec<(String, bool)> {
        let state = self.domain.state().unwrap();
        state.tasks[&TaskId::from(TASK)].validation.rounds.iter()
            .map(|round| (round.head.clone(), round.state == alondra_domain_model::RoundState::Validating)).collect()
    }

    /// Sends `envelope` as the node's MCP server does, which gives up after the 30 seconds the
    /// spec names. Git is held for the whole call, so an answer at all shows Alondra did not
    /// wait on it; the bound only ends a call that did, and a busy machine cannot spend it.
    async fn send(&self, envelope: &Value) -> (StatusCode, Value) {
        let node = reqwest::Client::builder().timeout(MCP_GIVES_UP_AFTER).build().unwrap();
        self.post_with(&node, &self.agent, envelope).await.unwrap_or_else(|error| panic!("no answer while git was held: {error}"))
    }

    async fn until(&self, what: &str, done: impl Fn(&Self) -> bool) {
        tokio::time::timeout(WAITS, async {
            while !done(self) {
                tokio::time::sleep(ANSWER_WITHIN).await;
            }
        }).await.unwrap_or_else(|_| panic!("{what}"));
    }
}

/// Lets git go on once the call sent with it has had time to join the work under way; it gets
/// the same outcome when it joins after the work ended.
async fn release(git: &SlowGit) {
    tokio::time::sleep(ANSWER_WITHIN).await;
    git.hold(false);
}

fn code(answer: &(StatusCode, Value)) -> (StatusCode, &str) {
    (answer.0, answer.1["code"].as_str().unwrap_or_default())
}

/// GitHub reports that the pull request conflicts, and only once git is reading its commit.
struct ConflictsOnceCommitsAreRead(Arc<SlowGit>, Mutex<Option<bool>>);

impl PrMerger for ConflictsOnceCommitsAreRead {
    fn verdict<'a>(&'a self, _: &'a PullRequest) -> Pending<'a, MergeVerdict> {
        Box::pin(async move {
            let reading = tokio::time::timeout(WAITS, async {
                while self.0.asked("merge_base") == 0 {
                    tokio::time::sleep(ANSWER_WITHIN).await;
                }
            }).await.is_ok();
            *self.1.lock().unwrap() = Some(reading);
            Ok(MergeVerdict::Blocked { blockers: vec![MergeBlocker::Conflicts] })
        })
    }
    fn default_branch<'a>(&'a self, _: &'a PullRequest) -> Pending<'a, String> { Box::pin(async { Ok("main".to_owned()) }) }
    fn status<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, Status> { Offline.status(pr) }
    fn retarget<'a>(&'a self, pr: &'a PullRequest, key: &'a ProviderPrKey, base: &'a str) -> Pending<'a, ()> { Offline.retarget(pr, key, base) }
    fn merge<'a>(&'a self, pr: &'a PullRequest, key: &'a ProviderPrKey, head: &'a str, method: MergeMethod) -> Pending<'a, ()> { Offline.merge(pr, key, head, method) }
    fn merge_bypassing<'a>(&'a self, pr: &'a PullRequest, key: &'a ProviderPrKey, head: &'a str, method: MergeMethod) -> Pending<'a, ()> { Offline.merge_bypassing(pr, key, head, method) }
    fn in_queue<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, bool> { Offline.in_queue(pr) }
    fn is_draft<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, bool> { Offline.is_draft(pr) }
    fn ready<'a>(&'a self, pr: &'a PullRequest, key: &'a ProviderPrKey) -> Pending<'a, ()> { Offline.ready(pr, key) }
    fn required_checks<'a>(&'a self, pr: &'a PullRequest, base: &'a str) -> Pending<'a, Vec<String>> { Offline.required_checks(pr, base) }
    fn bypassable_checks<'a>(&'a self, pr: &'a PullRequest, base: &'a str) -> Pending<'a, Vec<String>> { Offline.bypassable_checks(pr, base) }
    fn can_merge<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, bool> { Offline.can_merge(pr) }
}

/// GitHub says that the pull request conflicts and that the default branch is `main`.
struct Conflicting;

impl PrMerger for Conflicting {
    fn verdict<'a>(&'a self, _: &'a PullRequest) -> Pending<'a, MergeVerdict> { Box::pin(async { Ok(MergeVerdict::Blocked { blockers: vec![MergeBlocker::Conflicts] }) }) }
    fn default_branch<'a>(&'a self, _: &'a PullRequest) -> Pending<'a, String> { Box::pin(async { Ok("main".to_owned()) }) }
    fn status<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, Status> { Offline.status(pr) }
    fn retarget<'a>(&'a self, pr: &'a PullRequest, key: &'a ProviderPrKey, base: &'a str) -> Pending<'a, ()> { Offline.retarget(pr, key, base) }
    fn merge<'a>(&'a self, pr: &'a PullRequest, key: &'a ProviderPrKey, head: &'a str, method: MergeMethod) -> Pending<'a, ()> { Offline.merge(pr, key, head, method) }
    fn merge_bypassing<'a>(&'a self, pr: &'a PullRequest, key: &'a ProviderPrKey, head: &'a str, method: MergeMethod) -> Pending<'a, ()> { Offline.merge_bypassing(pr, key, head, method) }
    fn in_queue<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, bool> { Offline.in_queue(pr) }
    fn is_draft<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, bool> { Offline.is_draft(pr) }
    fn ready<'a>(&'a self, pr: &'a PullRequest, key: &'a ProviderPrKey) -> Pending<'a, ()> { Offline.ready(pr, key) }
    fn required_checks<'a>(&'a self, pr: &'a PullRequest, base: &'a str) -> Pending<'a, Vec<String>> { Offline.required_checks(pr, base) }
    fn bypassable_checks<'a>(&'a self, pr: &'a PullRequest, base: &'a str) -> Pending<'a, Vec<String>> { Offline.bypassable_checks(pr, base) }
    fn can_merge<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, bool> { Offline.can_merge(pr) }
}

fn only_derived() -> Planned {
    Planned::Ready(Refresh { new_head: HEAD.into(), base_tip: BASE.into(), taken: vec!["specs/ledger/billing/suites/unit.toml".into()] })
}

impl Fixture {
    /// The task registered pull request 7 into `base`.
    async fn targeting(&mut self, base: &str) {
        self.task("pr-task", true).await;
        self.register(base).await;
    }

    async fn register(&mut self, base: &str) {
        self.producer(false, json!({"kind":"register_pr", "task_id":"pr-task", "pr_id":"pr-1", "host":"github.com", "repository":"example/project",
            "number":7, "head":REGISTERED, "base":base, "allowed_methods":["squash"]})).await;
    }

    fn github_says(&self, base: &str, mergeable: &str, state: &str) {
        self.pr_view.answer(Some(json!({"state":"OPEN", "headRefOid":REGISTERED, "headRefName":"work-7", "baseRefName":base, "baseRefOid":BASE,
            "mergeable":mergeable, "mergeStateStatus":state})));
    }

    fn run_json(&self, actor: Actor, id: &str, mut command: Value) {
        alondra_domain_model::derive_wire_card(command.as_object_mut().unwrap());
        let state = self.domain.state().unwrap();
        self.domain.execute(&actor, &CommandEnvelope {
            protocol_version: 2, data_epoch: state.data_epoch.clone(), command_id: id.into(), expected_revision: state.revision,
            command: serde_json::from_value(command).unwrap(),
        }, None, || Ok(())).unwrap();
    }

    /// Another task, of another agent, delivers pull request 8 into `main`.
    async fn other_task_delivers(&mut self) {
        self.create_task("other-task", true).await;
        let other = || Actor::Agent { agent_id: "agent-b".into() };
        self.run_json(Actor::System, "agent-b", json!({"kind":"register_agent", "agent_id":"agent-b", "name":"Agent B", "at":0}));
        self.run_json(Actor::User { user_id: "fixture-user".into() }, "assign-b", json!({"kind":"assign_task", "task_id":"other-task", "agent_id":"agent-b"}));
        self.run_json(other(), "register-b", json!({"kind":"register_pr", "task_id":"other-task", "pr_id":"pr-2", "host":"github.com", "repository":"example/project",
            "number":8, "head":REGISTERED, "base":"main", "allowed_methods":["squash"]}));
        self.run_json(other(), "present-b", json!({"kind":"present_result", "task_id":"other-task", "interaction_id":"other-delivery",
            "body":"Code ready", "is_final":true, "targets":[{"kind":"pull_request", "pr_id":"pr-2", "head":REGISTERED}]}));
    }

    /// The task registered pull request 7 into `main`, stacked on the one of another task, still open.
    async fn stacked_on_one_still_open(&mut self) {
        self.other_task_delivers().await;
        self.run_json(Actor::Agent { agent_id: "agent-b".into() }, "ready-b", json!({"kind":"publish_stack_readiness", "task_id":"other-task",
            "presentation_id":"other-delivery", "pr_id":"pr-2", "head":REGISTERED, "ready":true}));
        let cwd = self.home.to_str().unwrap().to_owned();
        self.producer(true, json!({"kind":"create_request", "request_id":"request-pr-task", "body":"Work on pr-task"})).await;
        self.producer(true, json!({"kind":"create_task", "task_id":"pr-task", "request_id":"request-pr-task", "title":"Task pr-task",
            "agent_id":null, "review_prs":true, "dependencies":[],
            "stack":{"upstream_task":"other-task", "presentation_id":"other-delivery", "pr_id":"pr-2", "head":REGISTERED},
            "launch":{"name":"app/pr-task", "cwd":cwd, "model":"sonnet", "reason":"clear change", "mission":"Implement the requested change.\nVerify its behavior with the relevant tests."}})).await;
        self.user(json!({"kind":"assign_task", "task_id":"pr-task", "agent_id":"agent-a"}));
        self.register("main").await;
    }

    /// The task registered pull request 7 at `place`: into that branch, or stacked on an open one.
    async fn placed(&mut self, place: &str) -> &'static str {
        match place {
            STACKED => {
                self.stacked_on_one_still_open().await;
                "main"
            }
            "release" => {
                self.targeting("release").await;
                "release"
            }
            _ => {
                self.targeting("main").await;
                "main"
            }
        }
    }

    fn left_as_pushed(&self, git: &alondra_engine_doubles::branch_refresh::ScriptedRefresher) -> bool {
        git.publications().is_empty() && self.domain.state().unwrap().branch_refreshes.is_empty()
    }

    /// GitHub says the pull request conflicts with `base`, and git that only derived files do.
    fn conflicts_in_derived_files(&self, base: &str) -> Arc<alondra_engine_doubles::branch_refresh::ScriptedRefresher> {
        self.conflicts(base, vec![only_derived(); 8])
    }

    /// GitHub says every pull request conflicts with `base`, and git answers each of `plans`.
    fn conflicts(&self, base: &str, plans: Vec<Planned>) -> Arc<alondra_engine_doubles::branch_refresh::ScriptedRefresher> {
        let git = Arc::new(alondra_engine_doubles::branch_refresh::ScriptedRefresher::default());
        plans.into_iter().for_each(|planned| git.plans(planned));
        self.domain.ports().provide::<dyn SpecWorktrees>(Arc::new(SlowGit::default()));
        self.domain.ports().provide::<dyn BranchRefresher>(git.clone());
        self.work.use_pr_merger(Arc::new(Conflicting));
        self.github_says(base, "CONFLICTING", "DIRTY");
        git
    }

    fn conflicts_handed_back(&self, delivery: &str) -> usize {
        let state = self.domain.state().unwrap();
        let InteractionPayload::Delivery { feedback, .. } = &state.interactions[&delivery.into()].payload else { panic!("a delivery") };
        feedback.iter().filter(|feedback| feedback.instruction == Instruction::Conflicts).count()
    }
}

const STACKED: &str = "stacked on one still open";

// spec: node-calls/validation-calls/slow-record-answers-pending [unit]
#[tokio::test]
async fn a_record_that_waits_on_git_is_answered_still_under_way_within_the_wait() {
    assert_eq!(crate::delivery_review::Limits::default().answer_within, std::time::Duration::from_secs(20), "Alondra answers within 20 seconds");
    let mut fixture = Fixture::start().await;
    let git = Arc::new(SlowGit::default());
    let _released = Released(git.clone());
    fixture.validating(git.clone()).await;
    fixture.hold_git(&git);
    let record = fixture.record("billing/unit", "suite");

    let answer = fixture.send(&record).await;

    assert_eq!(code(&answer), (StatusCode::CONFLICT, "validation_pending"), "{}", answer.1);
    let said = answer.1["message"].as_str().unwrap();
    assert!(said.starts_with("Nothing is recorded yet") && said.contains("Send the same call again") && said.contains("joins the reading under way"), "{said}");
    assert!(fixture.records("billing/unit", ValidationKind::Suite).is_empty());
    git.hold(false);
    fixture.finish().await;
}

// spec: node-calls/validation-calls/cut-record-is-recorded-once [unit]
// spec: node-calls/validation-calls/cut-record-is-recorded-once-2 [unit]
#[tokio::test]
async fn a_record_whose_call_was_cut_is_recorded_once_and_sending_it_again_answers_its_outcome() {
    let mut fixture = Fixture::start().await;
    let git = Arc::new(SlowGit::default());
    let _released = Released(git.clone());
    fixture.validating(git.clone()).await;
    fixture.answering_within(WAITS);
    git.hold(true);
    let first = fixture.record("billing/unit", "suite");

    tokio::select! {
        answer = fixture.post(&fixture.agent, &first) => panic!("git is held, so nothing answers yet: {answer:?}"),
        () = fixture.until("Alondra waits on git for the record", |fixture| fixture.daemon.delivery_reviews().listening() == 1) => {}
    }
    fixture.until("Alondra stopped waiting for the node that gave up", |fixture| fixture.daemon.delivery_reviews().listening() == 0).await;
    git.hold(false);
    fixture.until("the cut record is stored", |fixture| !fixture.records("billing/unit", ValidationKind::Suite).is_empty()).await;

    let [recorded] = fixture.records("billing/unit", ValidationKind::Suite).try_into().unwrap();
    let head = specs::engine::load(&*git.commit(Path::new("/worktree"), HEAD).unwrap()).unwrap();
    let read = head.fingerprint("billing/unit", ValidationKind::Suite.engine().unwrap()).unwrap();
    assert_eq!((recorded.verdict, recorded.inputs.as_str()), (alondra_domain_model::ValidationVerdict::Met, read.as_str()), "met, at the fingerprint Alondra read of HEAD");
    let revision = fixture.domain.state().unwrap().revision;
    let again = fixture.record("billing/unit", "suite");
    assert_ne!(again["command_id"], first["command_id"]);

    let answer = fixture.post(&fixture.agent, &again).await;

    assert_eq!(answer.0, StatusCode::OK, "{}", answer.1);
    assert_eq!(fixture.domain.state().unwrap().revision, revision, "the second send got the first one's outcome and stored nothing");
    assert_eq!(fixture.records("billing/unit", ValidationKind::Suite).len(), 1);
    fixture.finish().await;
}

// spec: node-calls/validation-calls/resend-joins-the-reading [unit]
#[tokio::test]
async fn a_record_sent_again_while_it_waits_on_git_joins_it() {
    let mut fixture = Fixture::start().await;
    let git = Arc::new(SlowGit::default());
    let _released = Released(git.clone());
    fixture.validating(git.clone()).await;
    let (reads, bases) = (git.reads(HEAD), git.asked("head_commit"));
    fixture.hold_git(&git);
    let first = fixture.record("billing/unit", "suite");
    assert_eq!(code(&fixture.send(&first).await), (StatusCode::CONFLICT, "validation_pending"));
    let again = fixture.record("billing/unit", "suite");
    fixture.answering_within(WAITS);

    let (second, ()) = tokio::join!(fixture.post(&fixture.agent, &again), release(&git));

    assert_eq!(second.0, StatusCode::OK, "{}", second.1);
    assert_eq!(fixture.records("billing/unit", ValidationKind::Suite).len(), 1);
    assert_eq!(git.reads(HEAD), reads, "the round's commit was read once, before either send");
    assert_eq!(git.asked("head_commit"), bases + 1, "one record ran for both sends");
    fixture.finish().await;
}

// spec: node-calls/validation-calls/another-record-runs-on-its-own [unit]
#[tokio::test]
async fn a_different_record_never_takes_the_outcome_of_another() {
    let mut fixture = Fixture::start().await;
    let git = Arc::new(SlowGit::default());
    let _released = Released(git.clone());
    fixture.validating(git.clone()).await;
    fixture.hold_git(&git);
    let unit = fixture.record("billing/unit", "suite");
    let part = fixture.record("billing.partial/part", "adequate");

    assert_eq!(code(&fixture.send(&unit).await), (StatusCode::CONFLICT, "validation_pending"));
    assert_eq!(code(&fixture.send(&part).await), (StatusCode::CONFLICT, "validation_pending"));
    git.hold(false);

    fixture.until("both records are stored", |fixture| fixture.records("billing/unit", ValidationKind::Suite).len() == 1
        && fixture.records("billing.partial/part", ValidationKind::Adequate).len() == 1).await;
    fixture.finish().await;
}

// spec: node-calls/validation-calls/ready-sent-again-joins [unit]
#[tokio::test]
async fn asking_for_validation_again_while_the_first_call_waits_on_git_joins_it() {
    let mut fixture = Fixture::start().await;
    let git = Arc::new(SlowGit::default());
    let _released = Released(git.clone());
    fixture.approved(git.clone()).await;
    let checks = git.asked("uncommitted");
    fixture.hold_git(&git);
    let first = fixture.ready();
    assert_eq!(code(&fixture.send(&first).await), (StatusCode::CONFLICT, "validation_pending"));
    let again = fixture.ready();
    fixture.answering_within(WAITS);

    let ((status, body), ()) = tokio::join!(fixture.post(&fixture.agent, &again), release(&git));

    assert_eq!(status, StatusCode::OK, "the second call gets the first one's outcome, not validation_open: {body}");
    assert_eq!(fixture.rounds(), [(HEAD.to_owned(), true)], "one round, open on HEAD");
    assert_eq!(git.asked("uncommitted"), checks + 1, "one ready_for_validation ran for both calls");
    fixture.finish().await;
}

// spec: node-calls/validation-calls/own-round-answer [unit]
#[tokio::test]
async fn the_agent_that_validates_its_own_round_is_told_to_validate_it_and_not_to_end_its_turn() {
    let mut fixture = Fixture::start().await;
    let git = Arc::new(SlowGit::default());
    let _released = Released(git.clone());
    fixture.approved(git.clone()).await;
    let ready = fixture.ready();

    let (status, body) = fixture.post(&fixture.agent, &ready).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    let notice = body["notice"].as_str().unwrap_or_else(|| panic!("the answer carries what to do next: {body}"));
    assert!(notice.contains("is yours") && notice.contains("validate your own work") && notice.contains("no other agent takes it over"), "{notice}");
    assert!(notice.contains("Run and judge each check") && notice.contains("record each with record_validation") && notice.contains("deliver with present_result"), "{notice}");
    assert!(notice.contains("do not end your turn"), "{notice}");
    assert!(!notice.to_lowercase().replace("do not end your turn", "").contains("end your turn"), "{notice}");
    fixture.finish().await;
}

// spec: node-calls/validation-calls/reading-holds-back-no-other-call [unit]
#[tokio::test]
async fn records_waiting_on_git_do_not_hold_back_another_call() {
    let mut fixture = Fixture::start().await;
    let git = Arc::new(SlowGit::default());
    let _released = Released(git.clone());
    fixture.validating(git.clone()).await;
    fixture.hold_git(&git);
    let unit = fixture.record("billing/unit", "suite");
    let part = fixture.record("billing.partial/part", "adequate");
    assert_eq!(code(&fixture.send(&unit).await), (StatusCode::CONFLICT, "validation_pending"));
    assert_eq!(code(&fixture.send(&part).await), (StatusCode::CONFLICT, "validation_pending"));
    let mut ask = fixture.envelope(json!({"kind":"ask_question", "interaction_id":"vt-question", "scope":{"kind":"task","task_id":TASK},
        "recipient":{"kind":"user"}, "body":"Round refunds down or up?", "blocking":false,
        "options":[{"id":"down","label":"Round down"},{"id":"up","label":"Round up"}]}));
    ask["expected_revision"] = json!(0);

    let asked = tokio::time::timeout(WAITS, fixture.post(&fixture.agent, &ask)).await.expect("the question is not held back by the readings");

    assert_eq!(asked.0, StatusCode::OK, "{}", asked.1);
    assert!(fixture.domain.state().unwrap().interactions.contains_key(&InteractionId::from("vt-question")));
    assert!(fixture.records("billing/unit", ValidationKind::Suite).is_empty() && fixture.records("billing.partial/part", ValidationKind::Adequate).is_empty(),
        "both records still wait on git");
    git.hold(false);
    fixture.finish().await;
}

// spec: node-calls/validation-batch/batch-records-every-item [unit]
#[tokio::test]
async fn a_list_of_results_is_recorded_in_one_call_each_with_its_own_verdict() {
    let mut fixture = Fixture::start().await;
    let git = Arc::new(SlowGit::default());
    let _released = Released(git.clone());
    fixture.validating(git.clone()).await;
    let mut results = fixture.owed_results();
    results.push(json!({"subject":"billing/unit", "check":"suite", "verdict":"met", "output":"test result: ok. 12 passed"}));
    assert!(results.iter().any(|result| result["check"] == "adequate"), "the round owes an adequacy: {results:?}");
    let batch = fixture.record_batch(results.clone());

    let (status, body) = fixture.post(&fixture.agent, &batch).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    let records = fixture.all_records();
    assert_eq!(records.len(), results.len());
    for result in &results {
        let kept = records.iter().find(|record| record.subject == result["subject"].as_str().unwrap() && record.kind.as_str() == result["check"].as_str().unwrap()).expect("every item is recorded");
        assert_eq!(kept.verdict.as_str(), result["verdict"].as_str().unwrap(), "{result}");
        assert_eq!(kept.reasoning.as_deref(), result["reasoning"].as_str(), "{result}");
        assert_eq!(kept.nearest_wrong.as_deref(), result["nearest_wrong"].as_str(), "{result}");
    }
    let states: Vec<_> = fixture.domain.state().unwrap().tasks[&TaskId::from(TASK)].validation.current().unwrap().items.iter().map(|item| item.state).collect();
    assert!(states.iter().all(|state| *state != alondra_domain_model::ValidationState::Running), "every item of the round has its verdict: {states:?}");
    fixture.finish().await;
}

// spec: node-calls/validation-batch/one-wrong-item-refuses-the-batch [unit]
#[tokio::test]
async fn one_wrong_item_refuses_the_whole_list_and_every_wrong_item_is_named() {
    let mut fixture = Fixture::start().await;
    let git = Arc::new(SlowGit::default());
    let _released = Released(git.clone());
    fixture.validating(git.clone()).await;
    let revision = fixture.domain.state().unwrap().revision;
    let batch = fixture.record_batch(vec![
        json!({"subject":"billing/unit", "check":"suite", "verdict":"met", "output":"test result: ok. 12 passed"}),
        json!({"subject":"billing.partial/part", "check":"adequate", "verdict":"met", "reasoning":"The test checks the refunded amount"}),
        json!({"subject":"billing.nothing/here", "check":"judged", "verdict":"met", "reasoning":"It holds"}),
    ]);

    let (status, body) = fixture.post(&fixture.agent, &batch).await;

    assert_ne!(status, StatusCode::OK, "{body}");
    assert_eq!(body["code"], json!("invalid_batch"), "{body}");
    let said = body["message"].as_str().unwrap();
    assert!(said.contains("item 2 billing.partial/part") && said.contains("field nearest_wrong"), "{said}");
    assert!(said.contains("item 3 billing.nothing/here") && said.contains("code unknown_subject"), "{said}");
    assert!(!said.contains("item 1"), "the right item is not named: {said}");
    assert!(fixture.all_records().is_empty(), "nothing of the list was recorded");
    assert_eq!(fixture.domain.state().unwrap().revision, revision);
    fixture.finish().await;
}

// spec: node-calls/validation-batch/one-reading-per-batch [unit]
#[tokio::test]
async fn the_commit_is_read_once_for_a_whole_list() {
    let mut fixture = Fixture::start().await;
    let git = Arc::new(SlowGit::default());
    let _released = Released(git.clone());
    fixture.validating(git.clone()).await;
    let (reads, bases) = (git.reads(HEAD), git.asked("head_commit"));
    let results = fixture.owed_results();
    let batch = fixture.record_batch(results.clone());

    let (status, body) = fixture.post(&fixture.agent, &batch).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(fixture.all_records().len(), results.len());
    assert_eq!(git.reads(HEAD), reads, "the files of the round's commit were not read again");
    assert_eq!(git.asked("head_commit"), bases + 1, "one reading of the commit served every result of the list");
    fixture.finish().await;
}

// spec: node-calls/validation-batch/list-limits [unit]
#[tokio::test]
async fn a_list_outside_its_limits_is_refused_whole() {
    let mut fixture = Fixture::start().await;
    let git = Arc::new(SlowGit::default());
    let _released = Released(git.clone());
    fixture.validating(git.clone()).await;
    let revision = fixture.domain.state().unwrap().revision;
    let unit = json!({"subject":"billing/unit", "check":"suite", "verdict":"met"});
    let cases = [
        (vec![], "results holds 1 to 100 items"),
        (vec![unit.clone(); 101], "results holds 1 to 100 items"),
        (vec![unit.clone(), unit.clone()], "item 2 repeats item 1: billing/unit (suite)"),
    ];
    for (results, message) in cases {
        let batch = fixture.record_batch(results);

        let (status, body) = fixture.post(&fixture.agent, &batch).await;

        assert_ne!(status, StatusCode::OK, "{body}");
        assert_eq!((body["code"].as_str(), body["subject"].as_str()), (Some("invalid_input"), Some("results")), "{body}");
        assert!(body["message"].as_str().unwrap().contains(message), "{body}");
    }
    assert!(fixture.all_records().is_empty());
    assert_eq!(fixture.domain.state().unwrap().revision, revision);
    fixture.finish().await;
}

// spec: node-calls/validation-batch/single-form-still-records [unit]
#[tokio::test]
async fn a_single_record_with_its_fields_at_the_top_level_is_recorded_as_before() {
    let mut fixture = Fixture::start().await;
    let git = Arc::new(SlowGit::default());
    let _released = Released(git.clone());
    fixture.validating(git.clone()).await;
    let single = fixture.record("billing/unit", "suite");

    let (status, body) = fixture.post(&fixture.agent, &single).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    let [kept] = fixture.all_records().try_into().unwrap();
    assert_eq!((kept.subject.as_str(), kept.kind, kept.verdict), ("billing/unit", ValidationKind::Suite, alondra_domain_model::ValidationVerdict::Met));
    fixture.finish().await;
}

// spec: node-calls/validation-batch/cut-batch-is-recorded-once [unit]
#[tokio::test]
async fn a_list_whose_call_was_cut_is_recorded_once_when_it_is_sent_again() {
    let mut fixture = Fixture::start().await;
    let git = Arc::new(SlowGit::default());
    let _released = Released(git.clone());
    fixture.validating(git.clone()).await;
    let bases = git.asked("head_commit");
    fixture.hold_git(&git);
    let results = fixture.owed_results();
    let first = fixture.record_batch(results.clone());
    assert_eq!(code(&fixture.send(&first).await), (StatusCode::CONFLICT, "validation_pending"));
    let again = fixture.record_batch(results.clone());
    assert_ne!(again["command_id"], first["command_id"]);
    fixture.answering_within(WAITS);

    let (second, ()) = tokio::join!(fixture.post(&fixture.agent, &again), release(&git));

    assert_eq!(second.0, StatusCode::OK, "{}", second.1);
    let records = fixture.all_records();
    assert_eq!(records.len(), results.len(), "one record of each, none twice");
    assert_eq!(git.asked("head_commit"), bases + 1, "one list ran for both sends");
    fixture.finish().await;
}
