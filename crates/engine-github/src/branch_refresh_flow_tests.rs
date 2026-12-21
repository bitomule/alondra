//! A pull request in the user's hands that conflicts only in derived files is brought up to date
//! by the merge loop: recorded before it is pushed, carried to the pushed head, merged without
//! asking again when nothing expired, handed back as exactly that list when something did.
use crate::domain_merges::tests::{HEAD, Home, accept, accepted, command, feedback, now, presented, problems, told, user};
use crate::domain_merges::{Checks, FakeGithub, MergeState, Merger};
use crate::domain_runtime::DomainRuntime;
use alondra_domain_model::*;
use alondra_engine_doubles::branch_refresh::ScriptedRefresher;
use alondra_engine_ports::branch_refresh::{BranchRefresher, Owed, Planned, Refresh};
use alondra_engine_ports::spec_worktrees::SpecWorktrees;
use std::sync::Arc;

const PUSHED: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const UNIT: &str = "specs/ledger/billing/suites/unit.toml";

/// A worktree that only says it exists: reading a commit of it fails, and any other reading would reach a method that panics.
struct OwnWorktree;
impl SpecWorktrees for OwnWorktree {
    fn own(&self, _: &DomainState, _: &TaskId) -> Option<std::path::PathBuf> { Some("/worktree".into()) }
    fn repository(&self, _: &DomainState, _: &TaskId) -> Option<std::path::PathBuf> { unimplemented!() }
    fn all(&self, _: &DomainState, _: &TaskId) -> Vec<std::path::PathBuf> { unimplemented!() }
    fn head(&self, _: &std::path::Path) -> Result<alondra_engine_ports::spec_worktrees::SpecSource, String> { unimplemented!() }
    fn base(&self, _: &std::path::Path) -> Result<alondra_engine_ports::spec_worktrees::SpecSource, String> { unimplemented!() }
    fn head_commit(&self, _: &std::path::Path) -> Result<String, String> { unimplemented!() }
    fn commit(&self, _: &std::path::Path, _: &str) -> Result<alondra_engine_ports::spec_worktrees::SpecSource, String> { Err("this world reads no commits".into()) }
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
    domain.ports().provide::<dyn SpecWorktrees>(Arc::new(OwnWorktree));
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

// spec: branch-update.delivered-pr/accepted-merges-without-the-node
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

// spec: branch-update.delivered-pr/accepted-with-expired-goes-back-listing-them
#[tokio::test]
async fn an_accepted_pull_request_with_an_expired_judgment_goes_back_naming_only_that_judgment() {
    let world = conflicting("expired");
    world.git.plans(builds_pushed());
    world.git.expires(Ok(Owed { suites: vec![], judgments: vec!["billing.refunds/receipt-capture".into()] }));
    let mut merger = now();
    rounds(&world, &mut merger, 3).await;
    assert!(world.github.merged.lock().unwrap().is_empty());
    let handed_back = feedback(&world.domain);
    assert_eq!(handed_back.len(), 1, "{handed_back:?}");
    assert!(handed_back[0].contains("billing.refunds/receipt-capture") && handed_back[0].contains(PUSHED) && handed_back[0].contains("nothing to resolve"), "{}", handed_back[0]);
    assert!(!handed_back[0].contains("conflicts with"), "{}", handed_back[0]);
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Settled));
}

// spec: branch-update.delivered-pr/real-conflict-goes-back-as-before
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

// spec: branch-update.delivered-pr/awaiting-review-is-brought-up-to-date
#[tokio::test]
async fn a_delivered_pull_request_the_user_has_not_decided_on_is_left_alone_and_the_node_is_told_nothing() {
    let (_home, domain, github) = presented("undecided", false);
    let world = World { _home, domain, github: Arc::new(github), git: Arc::new(ScriptedRefresher::default()) };
    world.domain.ports().provide::<dyn SpecWorktrees>(Arc::new(OwnWorktree));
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

// spec: branch-update.delivered-pr/restart-after-the-push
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

// spec: branch-update.delivered-pr/restart-after-the-push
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

// spec: branch-update.delivered-pr/restart-before-the-push
#[tokio::test]
async fn a_restart_before_the_push_drops_the_update_and_goes_on_as_before() {
    let world = conflicting("before-push");
    world.git.plans(Planned::Unavailable("the worktree is not at the pull request's head".into()));
    command(&world.domain, Actor::System, "plan", Command::RecordBranchRefresh { pr_id: "pr".into(), from_head: HEAD.into(), to_head: PUSHED.into() });
    let mut merger = now();
    rounds(&world, &mut merger, 2).await;
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Dropped));
    assert_eq!(delivered_at(&world), HEAD);
    let handed_back = feedback(&world.domain);
    assert_eq!(handed_back.len(), 1, "{handed_back:?}");
    assert!(handed_back[0].contains("conflicts with main"), "{}", handed_back[0]);
}

// spec: branch-update.delivered-pr/stacked-goes-back-as-before
#[tokio::test]
async fn a_pull_request_stacked_on_another_goes_back_as_before() {
    let (_home, domain, github) = crate::domain_merges::tests::stacked("main");
    let github = Arc::new(github);
    let git = Arc::new(ScriptedRefresher::default());
    domain.ports().provide::<dyn SpecWorktrees>(Arc::new(OwnWorktree));
    domain.ports().provide::<dyn BranchRefresher>(git.clone());
    git.plans(builds_pushed());
    if let Some(Ok(child)) = github.statuses.lock().unwrap().get_mut(&8) {
        child.merge_state = MergeState::Conflicting;
    }
    let mut merger = now();
    merger.merge_due(&*domain, &*github).await.unwrap();
    assert!(git.planned_requests().is_empty() && github.merged.lock().unwrap().is_empty());
    assert!(domain.state().unwrap().branch_refreshes.is_empty());
    let InteractionPayload::Delivery { feedback, .. } = &domain.state().unwrap().interactions[&InteractionId::from("d-down")].payload else { panic!("a delivery") };
    assert!(feedback.iter().any(|f| f.body.contains(": it has conflicts with main:")), "{feedback:?}");
}

// spec: branch-update.delivered-pr/other-base-goes-back-as-before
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

const BOUNDARY: &str = include_str!("../../../specs/branch-update/boundary.toml");

/// The files the flow reaches that another component owns, and which component owns them.
const REACHED: [(&str, &str); 2] = [("crate::domain_github", "github-reads"), ("alondra_engine_ports::spec_reading", "task-flow")];

// spec: branch-update.boundary/depends-only-on-spec-engine
#[test]
fn every_file_of_another_component_the_branch_update_flow_reaches_belongs_to_a_declared_dependency() {
    let listed = BOUNDARY.lines().find_map(|line| line.strip_prefix("depends_on")).expect("the boundary lists what it depends on");
    let declared: Vec<&str> = listed.split('"').skip(1).step_by(2).collect();
    let flow = include_str!("branch_refresh_flow.rs");
    for (reached, owner) in REACHED {
        assert!(!flow.contains(reached) || declared.contains(&owner), "{reached} belongs to {owner}, which the boundary does not declare");
    }
}
