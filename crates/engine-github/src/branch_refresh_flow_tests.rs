//! A pull request in the user's hands that conflicts only in derived files is brought up to date
//! by the merge loop: recorded before it is pushed, carried to the pushed head, merged without
//! asking again when nothing expired, handed back as exactly that list when something did.
use crate::domain_merges::tests::{HEAD, Home, accept, accepted, command, feedback, now, presented, problems, told, user};
use crate::domain_merges::{Checks, FakeGithub, MergeState, Merger, fake_key};
use crate::domain_runtime::DomainRuntime;
use alondra_domain_model::*;
use alondra_engine_doubles::branch_refresh::{ScriptedRefresher, Visit};
use alondra_engine_ports::branch_refresh::{BranchRefresher, Owed, Planned, Refresh, RefreshRequest};
use alondra_engine_ports::probata_reading::ProbataUnread;
use alondra_engine_ports::spec_worktrees::SpecWorktrees;
use std::sync::Arc;

const PUSHED: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const UNIT: &str = "specs/ledger/billing/suites/unit.toml";

/// A project that turns no specs on.
struct NoSpecs;

impl alondra_domain_model::specs::Files for NoSpecs {
    fn paths(&self) -> Vec<String> { vec![] }
    fn read(&self, _: &str) -> Option<Vec<u8>> { None }
}

/// A worktree of a project without specs that only says it exists, or that it was released, beside `others` on the branches they name and with one `at` a commit: any other reading would reach a method that panics.
#[derive(Default)]
struct OwnWorktree { released: bool, others: Vec<(&'static str, &'static str)>, at: Option<(&'static str, String)> }
impl SpecWorktrees for OwnWorktree {
    fn own(&self, _: &DomainState, _: &TaskId) -> Option<std::path::PathBuf> { (!self.released).then(|| "/worktree".into()) }
    fn repository(&self, _: &DomainState, _: &TaskId) -> Option<std::path::PathBuf> { Some("/repository".into()) }
    fn all(&self, _: &DomainState, _: &TaskId) -> Vec<std::path::PathBuf> { self.others.iter().map(|(folder, _)| folder.into()).collect() }
    fn checked_out_branch(&self, root: &std::path::Path) -> Option<String> { self.others.iter().find(|(folder, _)| root == std::path::Path::new(folder)).map(|(_, branch)| (*branch).to_owned()) }
    fn head(&self, _: &std::path::Path) -> Result<alondra_engine_ports::spec_worktrees::SpecSource, String> { unimplemented!() }
    fn base(&self, _: &std::path::Path) -> Result<alondra_engine_ports::spec_worktrees::SpecSource, String> { unimplemented!() }
    fn head_commit(&self, root: &std::path::Path) -> Result<String, String> {
        self.at.iter().find(|(folder, _)| root == std::path::Path::new(folder)).map(|(_, commit)| commit.clone()).ok_or_else(|| "this world reads no commits".into())
    }
    fn commit(&self, _: &std::path::Path, _: &str) -> Result<alondra_engine_ports::spec_worktrees::SpecSource, String> { Ok(Box::new(NoSpecs)) }
    fn base_commit(&self, _: &std::path::Path, _: &str) -> Result<String, String> { unimplemented!() }
    fn merge_base(&self, _: &std::path::Path, _: &str, _: &str) -> Result<String, String> { Err("this world reads no commits".into()) }
    fn changed(&self, _: &std::path::Path, _: &str, _: &str) -> Result<Vec<String>, String> { Err("this world reads no commits".into()) }
    fn uncommitted(&self, _: &std::path::Path) -> Result<Vec<String>, String> { unimplemented!() }
    fn settings(&self, _: &std::path::Path) -> Result<Option<Vec<u8>>, String> { unimplemented!() }
    fn file(&self, _: &std::path::Path, _: &str, _: usize) -> Result<Vec<u8>, String> { unimplemented!() }
    fn write(&self, _: &std::path::Path, _: &alondra_engine_ports::spec_worktrees::FileBytes) -> Result<std::collections::BTreeMap<String, String>, String> { unimplemented!() }
}

struct World {
    _home: Home,
    domain: Arc<DomainRuntime>,
    github: Arc<FakeGithub>,
    git: Arc<ScriptedRefresher>,
}

/// Pull request 7 delivered and accepted at `HEAD`, which GitHub says conflicts with `main`; the
/// task's worktree exists and, once the refresher is given a plan, publishing it moves GitHub.
fn conflicting(tag: &str) -> World {
    let (home, domain, github) = presented(tag, false);
    let github = Arc::new(github);
    let git = Arc::new(ScriptedRefresher::default());
    domain.ports().provide::<dyn SpecWorktrees>(Arc::new(OwnWorktree::default()));
    domain.ports().provide::<dyn BranchRefresher>(git.clone());
    let remote = github.clone();
    git.after_publishing(move |refresh| report(&remote, &refresh.new_head, MergeState::Clean));
    report(&github, HEAD, MergeState::Conflicting);
    accept(&domain);
    World { _home: home, domain, github, git }
}

/// What GitHub reports of pull request 7: its head and whether it merges.
fn builds_pushed() -> Planned {
    Planned::Ready(Refresh { new_head: PUSHED.into(), base_tip: "b".repeat(40), taken: vec![UNIT.into()] })
}

fn report(github: &FakeGithub, head: &str, merge_state: MergeState) {
    github.open(7, head, Checks::Passed);
    if let Some(Ok(status)) = github.statuses.lock().unwrap().get_mut(&7) {
        status.merge_state = merge_state;
        status.head_ref = "task".into();
    }
}

async fn rounds(world: &World, merger: &mut Merger, count: usize) {
    for _ in 0..count {
        merger.merge_due(&*world.domain, &*world.github).await.unwrap();
    }
}

fn refresh_state(world: &World) -> Option<BranchRefreshState> {
    world.domain.state().unwrap().branch_refreshes.get(&PrId::from("pr")).map(|refresh| refresh.state)
}

fn delivered_at(world: &World) -> String {
    let state = world.domain.state().unwrap();
    let InteractionPayload::Delivery { targets, .. } = &state.interactions[&InteractionId::from("d")].payload else { panic!("a delivery") };
    let [DeliveryTarget::PullRequest { head, .. }] = targets.as_slice() else { panic!("one pull request") };
    head.clone()
}

// spec: branch-update/delivered-pr/accepted-merges-without-the-node
#[tokio::test]
async fn an_accepted_pull_request_whose_only_conflicts_are_derived_is_merged_at_its_new_head_without_the_node() {
    let world = conflicting("merges");
    world.git.plans(builds_pushed());
    let mut merger = now();
    rounds(&world, &mut merger, 3).await;
    assert_eq!(*world.github.merged.lock().unwrap(), vec![(7, PUSHED.to_owned(), MergeMethod::Squash)]);
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Settled));
    assert_eq!(world.git.publications().len(), 1);
    assert!(feedback(&world.domain).is_empty(), "the node is handed nothing back");
    assert!(problems(&world.domain).is_empty(), "the user is asked nothing");
    assert!(!told(&world.domain).iter().any(|message| message.contains("conflict")), "{:?}", told(&world.domain));
}

// spec: branch-update/delivered-pr/accepted-with-expired-goes-back-listing-them
#[tokio::test]
async fn an_accepted_pull_request_with_an_expired_judgment_goes_back_naming_only_that_judgment() {
    let world = conflicting("expired");
    world.git.plans(builds_pushed());
    world.git.expires(Ok(Owed { judgments: vec!["billing.refunds/receipt-capture".into()], ..Default::default() }));
    let mut merger = now();
    rounds(&world, &mut merger, 3).await;
    assert!(world.github.merged.lock().unwrap().is_empty());
    let handed_back = feedback(&world.domain);
    assert_eq!(handed_back.len(), 1, "{handed_back:?}");
    assert!(handed_back[0].contains("billing.refunds/receipt-capture") && handed_back[0].contains(PUSHED) && handed_back[0].contains("nothing to resolve"), "{}", handed_back[0]);
    assert!(!handed_back[0].contains("conflicts with"), "{}", handed_back[0]);
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Settled));
}

// spec: probata-delivery/probata-delivery/an-update-that-reopens-checks
#[tokio::test]
async fn a_probata_task_whose_update_reopened_a_check_goes_back_naming_it_with_nothing_to_commit() {
    let world = conflicting("probata-expired");
    let reading = CommitReading { commit: HEAD.into(), worktree: false, specs: true, owed: vec![], problems: vec![], since: None, changed: vec![],
        base: Some("b".repeat(40)), tip: Some("b".repeat(40)), pr_base: Some("main".into()), default_branch: Some("main".into()), spec_changes: vec![], uncovered: vec![], uncovered_count: 0,
        rejected: vec![], repository: None, merged: None, shared_ledger: Some(alondra_domain_model::delivery_validation::SharedLedger::default()) };
    command(&world.domain, Actor::System, "probata-reading", Command::RecordCommitReading { task_id: "t".into(), reading });
    world.git.plans(builds_pushed());
    world.git.expires(Ok(Owed { judgments: vec!["billing/refund-what-is-left [agent]".into()], ..Default::default() }));
    let mut merger = now();
    rounds(&world, &mut merger, 3).await;
    assert!(world.github.merged.lock().unwrap().is_empty());
    let handed_back = feedback(&world.domain);
    assert_eq!(handed_back.len(), 1, "{handed_back:?}");
    assert!(handed_back[0].contains("billing/refund-what-is-left [agent]") && handed_back[0].contains(PUSHED), "{}", handed_back[0]);
    assert!(handed_back[0].contains("spec_run") && handed_back[0].contains("there is nothing to commit"), "{}", handed_back[0]);
    assert!(!handed_back[0].contains("commit the ledger"), "{}", handed_back[0]);
}

// spec: branch-update/delivered-pr/real-conflict-goes-back-as-before
#[tokio::test]
async fn an_accepted_pull_request_with_a_conflict_outside_derived_files_goes_back_as_before() {
    let world = conflicting("real");
    world.git.plans(Planned::NotDerived { conflicted: vec!["crates/billing/src/lib.rs".into()] });
    let mut merger = now();
    rounds(&world, &mut merger, 1).await;
    let handed_back = feedback(&world.domain);
    assert_eq!(handed_back.len(), 1, "{handed_back:?}");
    assert!(handed_back[0].contains(": it has conflicts with main: rebase its branch on main and resolve them."), "{}", handed_back[0]);
    assert!(world.git.publications().is_empty() && refresh_state(&world).is_none());
    assert!(world.github.merged.lock().unwrap().is_empty());
}

// spec: branch-update/delivered-pr/awaiting-review-is-brought-up-to-date
#[tokio::test]
async fn a_delivered_pull_request_the_user_has_not_decided_on_is_left_alone_and_the_node_is_told_nothing() {
    let (_home, domain, github) = presented("undecided", false);
    let world = World { _home, domain, github: Arc::new(github), git: Arc::new(ScriptedRefresher::default()) };
    world.domain.ports().provide::<dyn SpecWorktrees>(Arc::new(OwnWorktree::default()));
    world.domain.ports().provide::<dyn BranchRefresher>(world.git.clone());
    world.git.plans(builds_pushed());
    report(&world.github, HEAD, MergeState::Conflicting);
    let mut merger = now();
    rounds(&world, &mut merger, 3).await;
    assert!(world.git.planned_requests().is_empty() && world.git.publications().is_empty());
    assert_eq!(refresh_state(&world), None, "no branch update is recorded");
    assert!(feedback(&world.domain).is_empty() && told(&world.domain).is_empty(), "{:?}", told(&world.domain));
    assert!(world.github.merged.lock().unwrap().is_empty());
}

// spec: branch-update/delivered-pr/derived-conflict-can-be-accepted
#[tokio::test]
async fn the_user_can_accept_a_pull_request_whose_only_conflicts_are_derived_and_no_other_conflict() {
    let conflicts = MergeVerdict::Blocked { blockers: vec![MergeBlocker::Conflicts] };
    let elsewhere = Planned::NotDerived { conflicted: vec!["crates/billing/src/lib.rs".into()] };
    for (tag, plan, expected) in [("derived", builds_pushed(), MergeVerdict::mergeable()), ("code", elsewhere, conflicts.clone())] {
        let (_home, domain, github) = presented(tag, false);
        let git = Arc::new(ScriptedRefresher::default());
        domain.ports().provide::<dyn SpecWorktrees>(Arc::new(OwnWorktree::default()));
        domain.ports().provide::<dyn BranchRefresher>(git.clone());
        git.plans(plan);
        report(&github, HEAD, MergeState::Conflicting);
        github.verdicts.lock().unwrap().insert(7, Ok(conflicts.clone()));
        crate::domain_verdicts::refresh(&*domain, &github, true, &mut Default::default()).await.unwrap();
        assert_eq!(domain.state().unwrap().merge_verdicts[&PrId::from("pr")].verdict, expected, "{tag}");
        assert!(git.publications().is_empty(), "nothing is pushed before the user accepts");
    }
}

/// What the user can do with `pr`, which GitHub says conflicts, when git answers each of `plans`, and
/// what was asked of git.
async fn accepting(domain: &DomainRuntime, github: &FakeGithub, pr: &str, plans: Vec<Planned>) -> (MergeVerdict, Vec<RefreshRequest>) {
    accepting_in(OwnWorktree::default(), domain, github, pr, plans).await
}

async fn accepting_in(worktree: OwnWorktree, domain: &DomainRuntime, github: &FakeGithub, pr: &str, plans: Vec<Planned>) -> (MergeVerdict, Vec<RefreshRequest>) {
    let git = Arc::new(ScriptedRefresher::default());
    domain.ports().provide::<dyn SpecWorktrees>(Arc::new(worktree));
    domain.ports().provide::<dyn BranchRefresher>(git.clone());
    plans.into_iter().for_each(|planned| git.plans(planned));
    let pr = domain.state().unwrap().pull_requests[&PrId::from(pr)].clone();
    if let Some(Ok(status)) = github.statuses.lock().unwrap().get_mut(&pr.number) {
        status.head_ref = "task".into();
    }
    github.verdicts.lock().unwrap().insert(pr.number, Ok(conflicts()));
    let verdict = crate::domain_verdicts::read(domain, github, &pr).await.unwrap();
    assert!(git.publications().is_empty(), "nothing is pushed before the user accepts");
    (verdict, git.planned_requests())
}

fn conflicts() -> MergeVerdict {
    MergeVerdict::Blocked { blockers: vec![MergeBlocker::Conflicts] }
}

fn targets(domain: &DomainRuntime, pr: &str, base: &str) {
    let pr = domain.state().unwrap().pull_requests[&PrId::from(pr)].clone();
    command(domain, Actor::System, &format!("{}-targets-{base}", pr.id), Command::ObservePrState { pr_id: pr.id, head: pr.head, base: base.into(), state: PrState::Open, merged_head: None });
}

/// Another pull request of task `t`, from `branch`, merged into `main`: the head it merged at.
fn merged_sibling(domain: &DomainRuntime, branch: &str) -> String {
    let merged = "9".repeat(40);
    command(domain, Actor::Agent { agent_id: "a".into() }, "register-sibling", Command::RegisterPr {
        task_id: "t".into(), pr_id: "sibling".into(), host: "github.com".into(), repository: "owner/repo".into(),
        number: 9, head: merged.clone(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: Some(branch.into()), worktree: None
    });
    command(domain, Actor::System, "sibling-merged", Command::ObservePrState {
        pr_id: "sibling".into(), head: merged.clone(), base: "main".into(), state: PrState::Merged, merged_head: Some(merged.clone()),
    });
    merged
}

// spec: branch-update/delivered-pr/conflict-merging-would-not-resolve-is-the-nodes
#[tokio::test]
async fn a_pull_request_into_another_branch_cannot_be_accepted_while_it_conflicts() {
    let (_home, domain, github) = presented("release-button", false);
    targets(&domain, "pr", "release");
    let (verdict, asked) = accepting(&domain, &github, "pr", vec![builds_pushed()]).await;
    assert_eq!((verdict, asked.len()), (conflicts(), 0));

    let merged = merged_sibling(&domain, "parser");
    let (verdict, asked) = accepting(&domain, &github, "pr", vec![Planned::NotStacked, builds_pushed()]).await;
    assert_eq!(verdict, conflicts(), "another pull request of the task merged into main, and this branch does not carry it");
    assert_eq!(asked.iter().map(|request| request.merged_below.clone()).collect::<Vec<_>>(), [vec![merged]]);
}

// spec: branch-update/delivered-pr/conflict-merging-would-not-resolve-is-the-nodes
#[tokio::test]
async fn a_pull_request_stacked_on_one_still_open_cannot_be_accepted_while_it_conflicts() {
    let (_home, domain, github) = crate::domain_merges::tests::stacked_open("main");
    let (verdict, asked) = accepting(&domain, &github, "pr-down", vec![builds_pushed()]).await;
    assert_eq!((verdict, asked.len()), (conflicts(), 0));
    targets(&domain, "pr-down", "main");
    let (verdict, asked) = accepting(&domain, &github, "pr-down", vec![builds_pushed()]).await;
    assert_eq!((verdict, asked.len()), (conflicts(), 0), "whatever branch it targets");
}

// spec: branch-update/delivered-pr/derived-conflict-can-be-accepted
#[tokio::test]
async fn a_pull_request_whose_base_just_merged_is_judged_by_its_replay_onto_the_default_branch() {
    let elsewhere = Planned::NotDerived { conflicted: vec!["crates/billing/src/lib.rs".into()] };
    for (plan, expected) in [(builds_pushed(), MergeVerdict::mergeable()), (elsewhere, conflicts())] {
        let (_home, domain, github) = crate::domain_merges::tests::stacked("main");
        let (verdict, asked) = accepting(&domain, &github, "pr-down", vec![plan]).await;
        assert_eq!(verdict, expected);
        assert_eq!(asked.iter().map(|request| (request.base.as_str(), request.merged_below.clone())).collect::<Vec<_>>(), [("main", vec![HEAD.to_owned()])]);
    }
}

// spec: branch-update/delivered-pr/derived-conflict-can-be-accepted
#[tokio::test]
async fn a_pull_request_that_merging_moves_onto_the_default_branch_is_judged_there_when_nothing_is_left_to_replay() {
    let elsewhere = Planned::NotDerived { conflicted: vec!["crates/billing/src/lib.rs".into()] };
    for (plan, expected) in [(builds_pushed(), MergeVerdict::mergeable()), (Planned::UpToDate, MergeVerdict::mergeable()), (elsewhere, conflicts())] {
        let (_home, domain, github) = crate::domain_merges::tests::stacked("main");
        let (verdict, _) = accepting(&domain, &github, "pr-down", vec![Planned::NotStacked, plan.clone()]).await;
        assert_eq!(verdict, expected, "stacked on another task's: {plan:?}");

        let (_home, domain, github) = presented("built-on-a-sibling", false);
        targets(&domain, "pr", "parser");
        merged_sibling(&domain, "parser");
        let (verdict, _) = accepting(&domain, &github, "pr", vec![Planned::NotStacked, plan.clone()]).await;
        assert_eq!(verdict, expected, "built on its own task's: {plan:?}");
    }
}

// spec: branch-update/delivered-pr/unusable-worktree-keeps-the-conflict
#[tokio::test]
async fn a_conflict_stays_while_the_tasks_worktree_has_changes_or_is_at_another_commit() {
    use alondra_engine_ports::branch_refresh::{DIRTY_WORKTREE, WORKTREE_ELSEWHERE};
    for unusable in [DIRTY_WORKTREE, WORKTREE_ELSEWHERE] {
        let (_home, domain, github) = presented("unusable", false);
        let (verdict, asked) = accepting(&domain, &github, "pr", vec![Planned::OwnWork(unusable.into())]).await;
        assert_eq!((verdict, asked.iter().map(|request| request.released).collect::<Vec<_>>()), (conflicts(), vec![false]), "{unusable}");
    }
}

// spec: branch-update/delivered-pr/unusable-worktree-keeps-the-conflict
#[tokio::test]
async fn a_conflict_stays_when_the_tasks_folder_is_gone_and_alondra_did_not_release_it() {
    let (_home, domain, github) = presented("folder-gone", false);
    let (verdict, asked) = accepting_in(OwnWorktree { released: true, ..Default::default() }, &domain, &github, "pr", vec![builds_pushed()]).await;
    assert_eq!((verdict, asked.len()), (conflicts(), 0));
}

// spec: branch-update/delivered-pr/derived-conflict-can-be-accepted
#[tokio::test]
async fn a_released_folder_kept_outside_its_repository_is_judged_from_the_repository_recorded_there() {
    let (home, domain, github) = presented("released-elsewhere", false);
    let home = home.0.canonicalize().unwrap();
    let (repository, storage, folder) = (home.join("app"), home.join("volume"), home.join("volume/app/refunds"));
    alondra_engine_doubles::worktrees::repository(&repository);
    std::fs::create_dir_all(storage.join("app")).unwrap();
    let record = serde_json::json!({ "repository": repository, "root": { "path": storage, "volume_id": "test-volume" } });
    std::fs::write(storage.join("app/.alondra-repository.json"), record.to_string()).unwrap();
    alondra_engine_doubles::worktrees::make_worktree(&repository, &folder).unwrap();
    let path = folder.to_str().unwrap().to_owned();
    command(&domain, Actor::System, "worktree", Command::RecordTaskWorktree { task_id: "t".into(), path: path.clone(), origin: WorktreeOrigin::Task, branch: Some("refunds".into()) });
    std::fs::remove_dir_all(&folder).unwrap();
    command(&domain, Actor::System, "released", Command::ReleaseTaskWorktree { task_id: "t".into(), path, end: WorktreeEnd::ReleasedWhileIdle });

    let (verdict, asked) = accepting_in(OwnWorktree { released: true, ..Default::default() }, &domain, &github, "pr", vec![builds_pushed()]).await;

    assert_eq!(verdict, MergeVerdict::mergeable());
    assert_eq!(asked.iter().map(|request| (request.worktree.clone(), request.released)).collect::<Vec<_>>(), [(repository, true)]);
}

// spec: branch-update/delivered-pr/derived-conflict-can-be-accepted
#[tokio::test]
async fn a_conflict_is_planned_again_only_when_the_head_or_the_base_moves() {
    let (_home, domain, github) = presented("told-again", false);
    let git = Arc::new(ScriptedRefresher::default());
    domain.ports().provide::<dyn SpecWorktrees>(Arc::new(OwnWorktree::default()));
    domain.ports().provide::<dyn BranchRefresher>(git.clone());
    report(&github, HEAD, MergeState::Conflicting);
    github.verdicts.lock().unwrap().insert(7, Ok(conflicts()));
    let code = || Planned::NotDerived { conflicted: vec!["crates/billing/src/lib.rs".into()] };
    let moved = "c".repeat(40);
    let told = async |head: &str, tip: &str, plan: Planned| {
        git.has_at("main", tip);
        git.plans(plan);
        let pr = PullRequest { head: head.into(), ..domain.state().unwrap().pull_requests[&PrId::from("pr")].clone() };
        let verdict = crate::domain_verdicts::read(&*domain, &github, &pr).await.unwrap();
        (verdict, git.planned_requests().len())
    };

    assert_eq!(told(HEAD, "base", builds_pushed()).await, (MergeVerdict::mergeable(), 1));
    assert_eq!(told(HEAD, "base", code()).await, (MergeVerdict::mergeable(), 1), "nothing moved");
    assert_eq!(told(HEAD, &moved, code()).await, (conflicts(), 2), "the base moved");
    assert_eq!(told(HEAD, &moved, builds_pushed()).await, (conflicts(), 2), "nothing moved");
    assert_eq!(told(&moved, &moved, builds_pushed()).await.1, 3, "the head moved");
}

// spec: branch-update/delivered-pr/derived-conflict-can-be-accepted
#[tokio::test]
async fn a_conflict_that_could_not_be_told_is_planned_again() {
    let (_home, domain, github) = presented("not-told", false);
    let git = Arc::new(ScriptedRefresher::default());
    domain.ports().provide::<dyn SpecWorktrees>(Arc::new(OwnWorktree::default()));
    domain.ports().provide::<dyn BranchRefresher>(git.clone());
    git.has_at("main", "base");
    git.plans(Planned::OwnWork("the worktree has uncommitted changes".into()));
    git.plans(builds_pushed());
    report(&github, HEAD, MergeState::Conflicting);
    github.verdicts.lock().unwrap().insert(7, Ok(conflicts()));
    let pr = domain.state().unwrap().pull_requests[&PrId::from("pr")].clone();

    assert_eq!(crate::domain_verdicts::read(&*domain, &github, &pr).await.unwrap(), conflicts());
    assert_eq!(crate::domain_verdicts::read(&*domain, &github, &pr).await.unwrap(), MergeVerdict::mergeable());
}

// spec: branch-update/delivered-pr/unknown-default-branch-keeps-the-conflict
#[tokio::test]
async fn a_conflict_stays_when_the_default_branch_cannot_be_read() {
    let (_home, domain, github) = presented("no-default", false);
    *github.default_base.lock().unwrap() = Err("GitHub does not answer".into());
    let (verdict, asked) = accepting(&domain, &github, "pr", vec![builds_pushed()]).await;
    assert_eq!((verdict, asked.len()), (conflicts(), 0));
}

/// Moves pull request `pr` to another base while git is still telling which files conflict.
struct MovesTheBase(Arc<DomainRuntime>);

impl BranchRefresher for MovesTheBase {
    fn plan(&self, request: &RefreshRequest) -> Planned {
        command(&self.0, Actor::System, "base-moved", Command::ObservePrState {
            pr_id: "pr".into(), head: request.head.clone(), base: "next".into(), state: PrState::Open, merged_head: None,
        });
        Planned::Unavailable("the worktree is elsewhere".into())
    }

    fn publish(&self, _: &RefreshRequest, _: &Refresh) -> Result<(), String> { unimplemented!() }
    fn remote_head(&self, _: &std::path::Path, _: &str) -> Result<Option<String>, String> { Ok(None) }
    fn follow(&self, _: &std::path::Path, _: &str, _: &str) -> Result<(), ProbataUnread> { unimplemented!() }
    fn expired(&self, _: &std::path::Path, _: &str) -> Result<Owed, String> { unimplemented!() }
}

// spec: branch-update/delivered-pr/merge-answer-about-another-base-is-left-out
#[tokio::test]
async fn a_verdict_about_a_base_the_pull_request_no_longer_has_is_left_out() {
    let (_home, domain, github) = presented("base-moves", false);
    domain.ports().provide::<dyn SpecWorktrees>(Arc::new(OwnWorktree::default()));
    domain.ports().provide::<dyn BranchRefresher>(Arc::new(MovesTheBase(domain.clone())));
    report(&github, HEAD, MergeState::Conflicting);
    let before = domain.state().unwrap().merge_verdicts[&PrId::from("pr")].verdict.clone();
    github.verdicts.lock().unwrap().insert(7, Ok(MergeVerdict::Blocked { blockers: vec![MergeBlocker::Conflicts] }));
    crate::domain_verdicts::refresh(&*domain, &github, true, &mut Default::default()).await.unwrap();
    let state = domain.state().unwrap();
    assert_eq!(state.pull_requests[&PrId::from("pr")].base, "next");
    assert_eq!(state.merge_verdicts[&PrId::from("pr")].verdict, before);
}

// spec: branch-update/delivered-pr/merge-answer-about-another-base-is-left-out
#[tokio::test]
async fn a_pull_request_whose_base_moves_is_asked_about_again_without_waiting_for_the_next_full_round() {
    let (_home, domain, github) = presented("base-asked-again", false);
    let answers = |verdict: MergeVerdict| { github.verdicts.lock().unwrap().insert(7, Ok(verdict)); };
    let recorded = || domain.state().unwrap().merge_verdicts[&PrId::from("pr")].verdict.clone();
    let conflicts = MergeVerdict::Blocked { blockers: vec![MergeBlocker::Conflicts] };
    let mut rounds = Default::default();
    answers(conflicts.clone());
    crate::domain_verdicts::refresh(&*domain, &github, true, &mut rounds).await.unwrap();
    answers(MergeVerdict::mergeable());
    crate::domain_verdicts::refresh(&*domain, &github, false, &mut rounds).await.unwrap();
    assert_eq!(recorded(), conflicts, "nothing changed, so nothing is asked");
    command(&domain, Actor::System, "base-moved", Command::ObservePrState {
        pr_id: "pr".into(), head: HEAD.into(), base: "next".into(), state: PrState::Open, merged_head: None,
    });
    crate::domain_verdicts::refresh(&*domain, &github, false, &mut rounds).await.unwrap();
    assert_eq!(recorded(), MergeVerdict::mergeable());
}

// spec: branch-update/delivered-pr/restart-after-the-push
#[tokio::test]
async fn a_restart_between_the_push_and_its_record_carries_the_delivery_to_the_pushed_head() {
    let world = conflicting("after-push");
    command(&world.domain, Actor::System, "plan", Command::RecordBranchRefresh { pr_id: "pr".into(), from_head: HEAD.into(), to_head: PUSHED.into() });
    report(&world.github, PUSHED, MergeState::Clean);
    let mut merger = now();
    rounds(&world, &mut merger, 3).await;
    assert_eq!(delivered_at(&world), PUSHED);
    assert!(accepted(&world.domain), "the acceptance moved with the delivery");
    assert_eq!(*world.github.merged.lock().unwrap(), vec![(7, PUSHED.to_owned(), MergeMethod::Squash)]);
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Settled));
    assert!(world.git.publications().is_empty(), "nothing is pushed again");
}

// spec: branch-update/delivered-pr/restart-after-the-push
#[tokio::test]
async fn a_planned_update_whose_pushed_head_github_reports_is_carried_and_settled_without_pushing_again() {
    use alondra_engine_ports::github::PrMerger as _;
    let world = conflicting("carried");
    command(&world.domain, Actor::System, "plan", Command::RecordBranchRefresh { pr_id: "pr".into(), from_head: HEAD.into(), to_head: PUSHED.into() });
    report(&world.github, PUSHED, MergeState::Clean);
    let pr = world.domain.state().unwrap().pull_requests[&PrId::from("pr")].clone();
    let status = world.github.status(&pr).await.unwrap();
    let outcome = crate::branch_refresh_flow::bring_up_to_date(&*world.domain, &*world.github, &pr, &status).await.unwrap();
    assert_eq!(outcome, alondra_engine_ports::branch_refresh::Outcome::Settled { head: PUSHED.into(), updated: true, owed: Owed::default() });
    assert_eq!(delivered_at(&world), PUSHED);
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Settled));
    assert!(world.git.planned_requests().is_empty(), "nothing is pushed again");
}

// spec: branch-update/delivered-pr/accepted-merges-without-the-node
#[tokio::test]
async fn an_update_github_does_not_report_yet_is_waited_for_and_never_dropped_nor_handed_back() {
    let world = conflicting("lagging");
    world.git.after_publishing(|_| {});
    world.git.plans(builds_pushed());
    let mut merger = now();
    rounds(&world, &mut merger, 3).await;
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Planned));
    assert_eq!(feedback(&world.domain), Vec::<String>::new());
    assert_eq!(world.git.planned_requests().len(), 1, "the update already pushed is not planned again");
    assert!(!world.github.pushed.lock().unwrap().is_empty(), "what was read of the repository before the push is out of date");
    report(&world.github, PUSHED, MergeState::Clean);
    rounds(&world, &mut merger, 3).await;
    assert_eq!(*world.github.merged.lock().unwrap(), vec![(7, PUSHED.to_owned(), MergeMethod::Squash)]);
    assert_eq!(world.git.publications().len(), 1);
    assert_eq!(feedback(&world.domain), Vec::<String>::new());
}

// spec: branch-update/delivered-pr/unanswered-remote-keeps-the-update
#[tokio::test]
async fn an_update_is_kept_while_the_remote_does_not_say_where_the_branch_is() {
    let world = conflicting("silent-remote");
    world.git.after_publishing(|_| {});
    world.git.silences_the_remote();
    world.git.plans(builds_pushed());
    let mut merger = now();
    rounds(&world, &mut merger, 3).await;
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Planned));
    assert_eq!(world.git.publications().len(), 1, "nothing is pushed again");
    assert!(world.github.merged.lock().unwrap().is_empty() && feedback(&world.domain).is_empty());
    report(&world.github, PUSHED, MergeState::Clean);
    rounds(&world, &mut merger, 3).await;
    assert_eq!(*world.github.merged.lock().unwrap(), vec![(7, PUSHED.to_owned(), MergeMethod::Squash)]);
    assert_eq!(world.git.publications().len(), 1);
}

// spec: branch-update/delivered-pr/accepted-with-expired-goes-back-listing-them
#[tokio::test]
async fn an_update_settled_once_the_tasks_folder_is_released_still_says_what_expired() {
    use alondra_engine_ports::github::PrMerger as _;
    let world = conflicting("released");
    world.domain.ports().provide::<dyn SpecWorktrees>(Arc::new(OwnWorktree { released: true, ..Default::default() }));
    let expired = Owed { judgments: vec!["billing.refunds/receipt-capture".into()], ..Default::default() };
    world.git.expires(Ok(expired.clone()));
    command(&world.domain, Actor::System, "plan", Command::RecordBranchRefresh { pr_id: "pr".into(), from_head: HEAD.into(), to_head: PUSHED.into() });
    report(&world.github, PUSHED, MergeState::Clean);
    let pr = world.domain.state().unwrap().pull_requests[&PrId::from("pr")].clone();
    let status = world.github.status(&pr).await.unwrap();
    let outcome = crate::branch_refresh_flow::bring_up_to_date(&*world.domain, &*world.github, &pr, &status).await.unwrap();
    assert_eq!(outcome, alondra_engine_ports::branch_refresh::Outcome::Settled { head: PUSHED.into(), updated: true, owed: expired });
}

// spec: branch-update/delivered-pr/restart-before-the-push
#[tokio::test]
async fn a_restart_before_the_push_drops_the_update_and_goes_on_as_before() {
    let world = conflicting("before-push");
    world.git.plans(Planned::OwnWork("the worktree is not at the pull request's head".into()));
    command(&world.domain, Actor::System, "plan", Command::RecordBranchRefresh { pr_id: "pr".into(), from_head: HEAD.into(), to_head: PUSHED.into() });
    let mut merger = now();
    rounds(&world, &mut merger, 2).await;
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Dropped));
    assert_eq!(delivered_at(&world), HEAD);
    let handed_back = feedback(&world.domain);
    assert_eq!(handed_back.len(), 1, "{handed_back:?}");
    assert!(handed_back[0].contains("conflicts with main"), "{}", handed_back[0]);
}

// spec: branch-update/delivered-pr/stacked-goes-back-as-before
#[tokio::test]
async fn a_pull_request_stacked_on_one_still_open_is_not_brought_up_to_date() {
    use alondra_engine_ports::github::PrMerger as _;
    let (_home, domain, github) = crate::domain_merges::tests::stacked_open("main");
    let github = Arc::new(github);
    let git = Arc::new(ScriptedRefresher::default());
    domain.ports().provide::<dyn SpecWorktrees>(Arc::new(OwnWorktree::default()));
    domain.ports().provide::<dyn BranchRefresher>(git.clone());
    git.plans(builds_pushed());
    if let Some(Ok(child)) = github.statuses.lock().unwrap().get_mut(&8) {
        child.merge_state = MergeState::Conflicting;
    }
    let pr = domain.state().unwrap().pull_requests[&PrId::from("pr-down")].clone();
    let status = github.status(&pr).await.unwrap();
    let outcome = crate::branch_refresh_flow::bring_up_to_date(&*domain, &*github, &pr, &status).await.unwrap();
    assert_eq!(outcome, alondra_engine_ports::branch_refresh::Outcome::AsPushed("the pull request is stacked on another".into()));
    now().merge_due(&*domain, &*github).await.unwrap();
    assert!(git.planned_requests().is_empty() && domain.state().unwrap().branch_refreshes.is_empty());
    assert!(github.merged.lock().unwrap().is_empty());
    let handed_back = feedback_of(&domain, "d-down");
    assert_eq!(handed_back.len(), 1, "{handed_back:?}");
    assert!(handed_back[0].contains(&format!("conflicts with {}", status.base)), "{}", handed_back[0]);
}

#[tokio::test]
async fn an_update_another_caller_is_pushing_is_neither_dropped_nor_started_again() {
    use alondra_engine_ports::github::PrMerger as _;
    let world = conflicting("claimed");
    command(&world.domain, Actor::System, "planned", Command::RecordBranchRefresh { pr_id: "pr".into(), from_head: HEAD.into(), to_head: PUSHED.into() });
    let pr = world.domain.state().unwrap().pull_requests[&PrId::from("pr")].clone();
    let status = world.github.status(&pr).await.unwrap();
    let pushing = world.domain.ports().branch_update_claims().claim(&pr.id).unwrap();
    let outcome = crate::branch_refresh_flow::bring_up_to_date(&*world.domain, &*world.github, &pr, &status).await.unwrap();
    assert_eq!(outcome, alondra_engine_ports::branch_refresh::Outcome::Pending);
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Planned));
    drop(pushing);
    assert!(world.domain.ports().branch_update_claims().claim(&pr.id).is_some());
}

/// Whether the worktree of task `t` is kept for its pull request.
fn keeps_folder(domain: &DomainRuntime) -> bool {
    domain.ports().branch_update_claims().use_worktree(&domain.state().unwrap(), &"t".into())
}

/// Builds the update and notes whether the folder was kept meanwhile.
struct NotesTheFolder { domain: Arc<DomainRuntime>, kept: std::sync::Mutex<Vec<bool>> }

impl BranchRefresher for NotesTheFolder {
    fn plan(&self, _: &RefreshRequest) -> Planned {
        self.kept.lock().unwrap().push(keeps_folder(&self.domain));
        builds_pushed()
    }
    fn publish(&self, _: &RefreshRequest, _: &Refresh) -> Result<(), String> {
        self.kept.lock().unwrap().push(keeps_folder(&self.domain));
        Ok(())
    }
    fn remote_head(&self, _: &std::path::Path, _: &str) -> Result<Option<String>, String> { Ok(Some(PUSHED.into())) }
    fn follow(&self, _: &std::path::Path, _: &str, _: &str) -> Result<(), ProbataUnread> { Ok(()) }
    fn expired(&self, _: &std::path::Path, _: &str) -> Result<Owed, String> { Ok(Owed::default()) }
}

// spec: task-close/idle-worktree-release/branch-update-keeps-folder
#[tokio::test]
async fn the_folder_is_kept_from_the_plan_of_an_update_until_github_reports_its_head() {
    let world = conflicting("keeps-folder");
    let git = Arc::new(NotesTheFolder { domain: world.domain.clone(), kept: Default::default() });
    world.domain.ports().provide::<dyn BranchRefresher>(git.clone());
    assert!(!keeps_folder(&world.domain));
    let mut merger = now();

    rounds(&world, &mut merger, 1).await;
    assert_eq!(*git.kept.lock().unwrap(), [true, true], "while it is built and pushed");
    assert!(keeps_folder(&world.domain), "pushed, and GitHub still reports the head before it");
    rounds(&world, &mut now(), 1).await;
    assert!(keeps_folder(&world.domain), "a restart does not let it go");

    report(&world.github, PUSHED, MergeState::Clean);
    rounds(&world, &mut merger, 1).await;
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Pushed));
    assert!(keeps_folder(&world.domain), "reported, and what the ledger lacks there is not read yet");
    rounds(&world, &mut merger, 1).await;
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Settled));
    assert!(!keeps_folder(&world.domain));
}

// spec: branch-update/delivered-pr/other-base-goes-back-as-before
#[tokio::test]
async fn a_pull_request_that_does_not_target_the_default_branch_goes_back_as_before() {
    let world = conflicting("release");
    command(&world.domain, Actor::System, "base", Command::ObservePrState { pr_id: "pr".into(), head: HEAD.into(), base: "release".into(), state: PrState::Open, merged_head: None });
    command(&world.domain, user(), "accept-again", Command::AcceptDelivery { presentation_id: "d".into(),
        targets: vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: HEAD.into() }] });
    if let Some(Ok(status)) = world.github.statuses.lock().unwrap().get_mut(&7) {
        status.base = "release".into();
    }
    let mut merger = now();
    rounds(&world, &mut merger, 2).await;
    assert!(world.git.planned_requests().is_empty() && refresh_state(&world).is_none());
    let handed_back = feedback(&world.domain);
    assert_eq!(handed_back.len(), 1, "{handed_back:?}");
    assert!(handed_back[0].contains(": it has conflicts with release: "), "{}", handed_back[0]);
}

/// The stacked pull requests of `domain_merges::tests::stacked`, the lower one merged: the refresher
/// answers `planned` for the one above, and publishing it moves GitHub.
fn restackable(planned: Planned) -> (Home, Arc<DomainRuntime>, Arc<FakeGithub>, Arc<ScriptedRefresher>) {
    let (home, domain, github) = crate::domain_merges::tests::stacked("main");
    let github = Arc::new(github);
    let git = Arc::new(ScriptedRefresher::default());
    domain.ports().provide::<dyn SpecWorktrees>(Arc::new(OwnWorktree::default()));
    domain.ports().provide::<dyn BranchRefresher>(git.clone());
    git.plans(planned);
    git.plans(Planned::NotStacked);
    let remote = github.clone();
    git.after_publishing(move |refresh| {
        if let Some(Ok(child)) = remote.statuses.lock().unwrap().get_mut(&8) {
            child.head = refresh.new_head.clone();
            child.merge_state = MergeState::Clean;
        }
    });
    (home, domain, github, git)
}

// spec: branch-update/stacked-pr/stacked-task-restacked
#[tokio::test]
async fn an_accepted_stacked_task_is_replayed_before_its_base_moves_and_merged_at_the_new_head() {
    let (_home, domain, github, git) = restackable(builds_pushed());
    let mut merger = now();
    for _ in 0..3 {
        merger.merge_due(&*domain, &*github).await.unwrap();
    }
    assert_eq!(git.planned_requests()[0].merged_below, [HEAD]);
    assert_eq!(git.planned_requests()[0].base, "main");
    assert_eq!(git.publications().len(), 1);
    assert_eq!(*github.calls.lock().unwrap(), vec!["retarget 8 main".to_owned(), "merge 8".into()]);
    assert_eq!(*github.merged.lock().unwrap(), vec![(8, PUSHED.to_owned(), MergeMethod::Squash)]);
    assert!(feedback_of(&domain, "d-down").is_empty());
}

// spec: branch-update/stacked-pr/real-conflict-goes-back
#[tokio::test]
async fn a_conflict_replaying_a_stacked_pull_request_goes_back_naming_its_files() {
    let (_home, domain, github, git) = restackable(Planned::NotDerived { conflicted: vec!["src/lib.rs".into()] });
    now().merge_due(&*domain, &*github).await.unwrap();
    assert!(git.publications().is_empty() && github.merged.lock().unwrap().is_empty());
    let handed_back = feedback_of(&domain, "d-down");
    assert_eq!(handed_back.len(), 1, "{handed_back:?}");
    assert!(handed_back[0].contains("conflicts with main in src/lib.rs") && handed_back[0].contains(&format!("--onto origin/main {HEAD}")), "{}", handed_back[0]);
}

fn feedback_of(domain: &DomainRuntime, delivery: &str) -> Vec<String> {
    let InteractionPayload::Delivery { feedback, .. } = &domain.state().unwrap().interactions[&InteractionId::from(delivery)].payload else { panic!("a delivery") };
    feedback.iter().map(|f| f.body.clone()).collect()
}

// spec: branch-update/stacked-pr/expired-entry-goes-back-naming-it
#[tokio::test]
async fn an_entry_that_expired_on_the_replayed_branch_goes_back_naming_only_it() {
    let (_home, domain, github, git) = restackable(builds_pushed());
    git.expires(Ok(Owed { judgments: vec!["lib/unit".into()], ..Default::default() }));
    let mut merger = now();
    for _ in 0..3 {
        merger.merge_due(&*domain, &*github).await.unwrap();
    }
    assert!(github.merged.lock().unwrap().is_empty());
    let handed_back = feedback_of(&domain, "d-down");
    assert_eq!(handed_back.len(), 1, "{handed_back:?}");
    assert!(handed_back[0].contains("lib/unit") && handed_back[0].contains("nothing to resolve") && !handed_back[0].contains("conflicts with"), "{}", handed_back[0]);
}

// spec: branch-update/stacked-pr/restart-after-the-push
#[tokio::test]
async fn a_restart_between_the_push_of_a_replay_and_its_record_merges_once_at_the_pushed_head() {
    let (_home, domain, github, git) = restackable(Planned::NotStacked);
    command(&domain, Actor::System, "plan", Command::RecordBranchRefresh { pr_id: "pr-down".into(), from_head: "2".repeat(40), to_head: PUSHED.into() });
    if let Some(Ok(child)) = github.statuses.lock().unwrap().get_mut(&8) {
        child.head = PUSHED.into();
    }
    let mut merger = now();
    for _ in 0..3 {
        merger.merge_due(&*domain, &*github).await.unwrap();
    }
    assert_eq!(*github.merged.lock().unwrap(), vec![(8, PUSHED.to_owned(), MergeMethod::Squash)]);
    assert!(git.publications().is_empty(), "nothing is pushed again");
}

/// The worktree of pull request 8 follows its replay and is read there, in that order.
fn followed_and_read(worktree: &str) -> [Visit; 2] {
    [Visit::Followed { worktree: worktree.into(), from: "2".repeat(40), to: PUSHED.into() }, Visit::Read { worktree: worktree.into(), commit: PUSHED.into() }]
}

// spec: branch-update/stacked-pr/a-rebased-pull-request-that-probata-reads-is-read-in-its-own-worktree-moved-to-the-rebased-head
#[tokio::test]
async fn a_replayed_pull_request_is_read_in_the_worktree_on_its_branch_and_no_other_worktree_moves() {
    let (_home, domain, github, git) = restackable(builds_pushed());
    domain.ports().provide::<dyn SpecWorktrees>(Arc::new(OwnWorktree { others: vec![("/worktree/above", "above"), ("/worktree/down", "down")], ..Default::default() }));
    command(&domain, Actor::System, "branch-down", Command::ObservePrAddress { pr_id: "pr-down".into(),
        read: PrRead::Address { repository: "owner/repo".into() }, read_started_at: 2_000,
        verdict: PrAddressVerdict::Confirmed { key: fake_key(8), locator: ProviderLocator("PR_8".into()), current_repository: "owner/repo".into(), branch: Some("down".into()) } });
    let mut merger = now();
    for _ in 0..3 {
        merger.merge_due(&*domain, &*github).await.unwrap();
    }
    assert_eq!(git.visits()[..2], followed_and_read("/worktree/down"));
    assert!(git.visits().iter().all(|visit| matches!(visit, Visit::Followed { worktree, .. } | Visit::Read { worktree, .. } if worktree == std::path::Path::new("/worktree/down"))), "{:?}", git.visits());
    assert_eq!(*github.merged.lock().unwrap(), vec![(8, PUSHED.to_owned(), MergeMethod::Squash)]);
    assert!(feedback_of(&domain, "d-down").is_empty());
}

// spec: branch-update/stacked-pr/a-rebased-pull-request-that-probata-reads-is-read-in-its-own-worktree-moved-to-the-rebased-head
#[tokio::test]
async fn a_replayed_pull_request_whose_branch_no_worktree_has_is_read_in_the_one_at_the_replaced_head() {
    let (_home, domain, github, git) = restackable(builds_pushed());
    domain.ports().provide::<dyn SpecWorktrees>(Arc::new(OwnWorktree { others: vec![("/worktree/above", "above"), ("/worktree/down", "HEAD")], at: Some(("/worktree/down", "2".repeat(40))), ..Default::default() }));
    let mut merger = now();
    for _ in 0..3 {
        merger.merge_due(&*domain, &*github).await.unwrap();
    }
    assert_eq!(git.visits()[..2], followed_and_read("/worktree/down"));
}

// spec: branch-update/stacked-pr/a-worktree-with-uncommitted-changes-keeps-them-when-its-pull-request-is-rebased
#[tokio::test]
async fn a_replayed_pull_request_whose_worktree_has_uncommitted_changes_goes_back_naming_them() {
    let (_home, domain, github, git) = restackable(builds_pushed());
    git.stays(ProbataUnread::NotClean(vec!["README.md".into()]));
    git.expires(Err(ProbataUnread::NotCheckedOut { head: "2".repeat(40) }.to_string()));
    let mut merger = now();
    for _ in 0..3 {
        merger.merge_due(&*domain, &*github).await.unwrap();
    }
    assert!(github.merged.lock().unwrap().is_empty());
    let handed_back = feedback_of(&domain, "d-down");
    assert_eq!(handed_back.len(), 1, "{handed_back:?}");
    assert!(handed_back[0].contains("changes in no commit: README.md"), "{}", handed_back[0]);
}

// spec: branch-update/stacked-pr/a-restart-after-the-push-still-reads-the-rebased-head-in-the-worktree-moved-to-it
#[tokio::test]
async fn after_a_restart_the_worktree_follows_the_pushed_replay_before_it_is_read() {
    let (_home, domain, github, git) = restackable(Planned::NotStacked);
    command(&domain, Actor::System, "plan", Command::RecordBranchRefresh { pr_id: "pr-down".into(), from_head: "2".repeat(40), to_head: PUSHED.into() });
    if let Some(Ok(child)) = github.statuses.lock().unwrap().get_mut(&8) {
        child.head = PUSHED.into();
    }
    let mut merger = now();
    for _ in 0..3 {
        merger.merge_due(&*domain, &*github).await.unwrap();
    }
    assert_eq!(git.visits()[..2], followed_and_read("/worktree"));
    assert_eq!(*github.merged.lock().unwrap(), vec![(8, PUSHED.to_owned(), MergeMethod::Squash)]);
    assert!(git.publications().is_empty(), "nothing is pushed again");
}

/// Replays each pull request once, to a head of its own, and moves GitHub to it.
struct Restacking {
    github: Arc<FakeGithub>,
    pushed: std::sync::Mutex<Vec<u64>>,
}

impl BranchRefresher for Restacking {
    fn plan(&self, request: &RefreshRequest) -> Planned {
        if request.merged_below.is_empty() {
            return Planned::UpToDate;
        }
        if request.head.starts_with('f') {
            return Planned::NotStacked;
        }
        Planned::Ready(Refresh { new_head: format!("f{}", &request.head[1..]), base_tip: "b".repeat(40), taken: vec![] })
    }

    fn publish(&self, request: &RefreshRequest, refresh: &Refresh) -> Result<(), String> {
        let number: u64 = request.head_ref.trim_start_matches('b').parse().map_err(|_| "no such branch".to_owned())?;
        if let Some(Ok(status)) = self.github.statuses.lock().unwrap().get_mut(&number) {
            status.head = refresh.new_head.clone();
        }
        self.pushed.lock().unwrap().push(number);
        Ok(())
    }

    fn remote_head(&self, _: &std::path::Path, _: &str) -> Result<Option<String>, String> { Ok(None) }

    fn follow(&self, _: &std::path::Path, _: &str, _: &str) -> Result<(), ProbataUnread> { Ok(()) }

    fn expired(&self, _: &std::path::Path, _: &str) -> Result<Owed, String> {
        Ok(Owed::default())
    }
}

/// Task `t` delivers pull request 7 and, each on the branch of the one before, those up to `top`.
fn train(tag: &str, top: u64) -> (Home, Arc<DomainRuntime>, Arc<FakeGithub>, Arc<Restacking>, Vec<DeliveryTarget>) {
    let (home, domain, github) = presented(tag, false);
    let github = Arc::new(github);
    let git = Arc::new(Restacking { github: github.clone(), pushed: Default::default() });
    domain.ports().provide::<dyn SpecWorktrees>(Arc::new(OwnWorktree::default()));
    domain.ports().provide::<dyn BranchRefresher>(git.clone());
    let mut targets = vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: HEAD.into() }];
    for number in 7..=top {
        let head = if number == 7 { HEAD.to_owned() } else { format!("{number:040}") };
        if number > 7 {
            let pr_id = PrId(format!("pr{number}"));
            command(&domain, Actor::Agent { agent_id: "a".into() }, &format!("register-{number}"), Command::RegisterPr {
                task_id: "t".into(), pr_id: pr_id.clone(), host: "github.com".into(), repository: "owner/repo".into(),
                number, head: head.clone(), base: format!("b{}", number - 1), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
            });
            targets.push(DeliveryTarget::PullRequest { pr_id, head: head.clone() });
        }
        github.open(number, &head, Checks::Passed);
        read_branch(&domain, number, &format!("b{number}"));
        if let Some(Ok(status)) = github.statuses.lock().unwrap().get_mut(&number) {
            status.head_ref = format!("b{number}");
            status.base = if number == 7 { "main".into() } else { format!("b{}", number - 1) };
        }
    }
    command(&domain, Actor::Agent { agent_id: "a".into() }, "present-train", Command::PresentResult {
        checklist: vec![], attachments: vec![], task_id: "t".into(), interaction_id: "d-train".into(),
        body: "The train is ready".into(), targets: targets.clone(), is_final: true, nothing_to_review: false,
        card: CardSpec::delivery("Review the change", &[], true),
    });
    (home, domain, github, git, targets)
}

/// Alondra read pull request `number` of the train on GitHub, which tells the branch it comes from.
fn read_branch(domain: &DomainRuntime, number: u64, branch: &str) {
    let pr_id = if number == 7 { PrId::from("pr") } else { PrId(format!("pr{number}")) };
    command(domain, Actor::System, &format!("branch-{number}"), Command::ObservePrAddress { pr_id,
        read: alondra_domain_model::PrRead::Address { repository: "owner/repo".into() }, read_started_at: 2_000,
        verdict: alondra_domain_model::PrAddressVerdict::Confirmed { key: fake_key(number), locator: alondra_domain_model::ProviderLocator(format!("PR_{number}")),
            current_repository: "owner/repo".into(), branch: Some(branch.into()) } });
}

// spec: branch-update/stacked-pr/long-train-one-push-each
// spec: branch-update/stacked-pr/restacked-and-merged
#[tokio::test]
async fn a_train_of_nine_accepted_pull_requests_merges_in_order_with_one_push_each_and_no_message() {
    let (_home, domain, github, git, targets) = train("train", 15);
    command(&domain, user(), "accept-train", Command::AcceptDelivery { presentation_id: "d-train".into(), targets });
    let before = told(&domain).len();
    let mut merger = now();
    for _ in 0..40 {
        merger.merge_due(&*domain, &*github).await.unwrap();
    }
    let merged: Vec<u64> = github.merged.lock().unwrap().iter().map(|(number, ..)| *number).collect();
    assert_eq!(merged, (7..=15).collect::<Vec<_>>());
    assert_eq!(*git.pushed.lock().unwrap(), (8..=15).collect::<Vec<_>>());
    assert_eq!(*github.retargets.lock().unwrap(), (8..=15).map(|number| (number, "main".to_owned())).collect::<Vec<_>>());
    assert!(feedback_of(&domain, "d-train").is_empty());
    assert!(!told(&domain)[before..].iter().any(|message| message.contains("conflict")), "{:?}", told(&domain));
}

// spec: branch-update/stacked-pr/awaiting-review-is-restacked
#[tokio::test]
async fn a_stacked_pull_request_the_user_has_not_decided_on_is_replayed_and_stays_theirs_to_decide() {
    let (_home, domain, github, git, _) = train("undecided", 8);
    command(&domain, Actor::System, "bottom-merged", Command::ObservePrState {
        pr_id: "pr".into(), head: HEAD.into(), base: "main".into(), state: PrState::Merged, merged_head: Some(HEAD.into()),
    });
    if let Some(Ok(status)) = github.statuses.lock().unwrap().get_mut(&7) {
        status.state = PrState::Merged;
    }
    let mut merger = now();
    for _ in 0..3 {
        merger.merge_due(&*domain, &*github).await.unwrap();
    }
    assert_eq!(*git.pushed.lock().unwrap(), [8]);
    let state = domain.state().unwrap();
    let pr = &state.pull_requests[&PrId::from("pr8")];
    assert!(pr.head.starts_with('f') && pr.base == "main", "{pr:?}");
    let InteractionPayload::Delivery { targets, acceptance, .. } = &state.interactions[&InteractionId::from("d-train")].payload else { panic!("a delivery") };
    assert!(targets.contains(&DeliveryTarget::PullRequest { pr_id: "pr8".into(), head: pr.head.clone() }), "{targets:?}");
    assert!(acceptance.is_none() && github.merged.lock().unwrap().is_empty());
    assert!(feedback_of(&domain, "d-train").is_empty());
}

#[tokio::test]
async fn a_pull_request_into_another_branch_the_user_has_not_decided_on_keeps_its_base_when_a_sibling_merges() {
    for plan in [Planned::NotStacked, builds_pushed()] {
        let (_home, domain, github) = presented("undecided-release", false);
        targets(&domain, "pr", "release");
        if let Some(Ok(status)) = github.statuses.lock().unwrap().get_mut(&7) {
            status.base = "release".into();
        }
        merged_sibling(&domain, "parser");
        let git = Arc::new(ScriptedRefresher::default());
        domain.ports().provide::<dyn SpecWorktrees>(Arc::new(OwnWorktree::default()));
        domain.ports().provide::<dyn BranchRefresher>(git.clone());
        git.plans(plan.clone());
        now().merge_due(&*domain, &github).await.unwrap();
        assert!(github.retargets.lock().unwrap().is_empty(), "{plan:?}");
        assert!(git.publications().is_empty(), "{plan:?}");
    }
}

#[tokio::test]
async fn a_pull_request_the_user_has_not_decided_on_waits_for_the_one_it_is_built_on_to_merge() {
    let (_home, domain, github, git, _) = train("undecided-chain", 9);
    command(&domain, Actor::System, "bottom-merged", Command::ObservePrState {
        pr_id: "pr".into(), head: HEAD.into(), base: "main".into(), state: PrState::Merged, merged_head: Some(HEAD.into()),
    });
    if let Some(Ok(status)) = github.statuses.lock().unwrap().get_mut(&7) {
        status.state = PrState::Merged;
    }
    now().merge_due(&*domain, &*github).await.unwrap();
    assert_eq!(*git.pushed.lock().unwrap(), [8]);
    assert_eq!(*github.retargets.lock().unwrap(), [(8, "main".to_owned())], "9 is built on 8, which is still open");
}
