//! A pull request in the user's hands that conflicts only in derived files is brought up to date
//! by the merge loop: recorded before it is pushed, carried to the pushed head, merged without
//! asking again when nothing expired, handed back as exactly that list when something did.
use crate::domain_merges::tests::{HEAD, Home, accept, accepted, command, feedback, now, observe_verdict, presented, presented_prs, problems, targets, told, user};
use crate::domain_merges::{Checks, FakeGithub, MergeState, Merger};
use crate::domain_runtime::DomainRuntime;
use alondra_domain_model::*;
use alondra_engine_doubles::branch_refresh::ScriptedRefresher;
use alondra_engine_ports::branch_refresh::{BranchRefresher, Combination, Listing, Planned, Refresh};
use alondra_engine_ports::spec_worktrees::SpecWorktrees;
use std::sync::Arc;

const PUSHED: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const UNIT: &str = "specs/ledger/billing/suites/unit.toml";

/// A worktree that only says whether it exists: a reading that went further would reach a method that panics.
struct OwnWorktree(bool);
impl SpecWorktrees for OwnWorktree {
    fn own(&self, _: &DomainState, _: &TaskId) -> Option<std::path::PathBuf> { self.0.then(|| "/worktree".into()) }
    fn repository(&self, _: &DomainState, _: &TaskId) -> Option<std::path::PathBuf> { unimplemented!() }
    fn all(&self, _: &DomainState, _: &TaskId) -> Vec<std::path::PathBuf> { unimplemented!() }
    fn head(&self, _: &std::path::Path) -> Result<alondra_engine_ports::spec_worktrees::SpecSource, String> { unimplemented!() }
    fn base(&self, _: &std::path::Path) -> Result<alondra_engine_ports::spec_worktrees::SpecSource, String> { unimplemented!() }
    fn head_commit(&self, _: &std::path::Path) -> Result<String, String> { unimplemented!() }
    fn commit(&self, _: &std::path::Path, _: &str) -> Result<alondra_engine_ports::spec_worktrees::SpecSource, String> { unimplemented!() }
    fn base_commit(&self, _: &std::path::Path, _: &str) -> Result<String, String> { unimplemented!() }
    fn merge_base(&self, _: &std::path::Path, _: &str, _: &str) -> Result<String, String> { unimplemented!() }
    fn changed(&self, _: &std::path::Path, _: &str, _: &str) -> Result<Vec<String>, String> { unimplemented!() }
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
    let world = delivered(tag, false);
    accept(&world.domain);
    world
}

/// Pull request 7 delivered at `HEAD` as `conflicting` says, by a request whose work Alondra merges
/// without the user's review when `auto_merge`, and not accepted yet.
fn delivered(tag: &str, auto_merge: bool) -> World {
    let (home, domain, github) = presented(tag, auto_merge);
    let github = Arc::new(github);
    let git = Arc::new(ScriptedRefresher::default());
    domain.ports().provide::<dyn SpecWorktrees>(Arc::new(OwnWorktree(true)));
    domain.ports().provide::<dyn BranchRefresher>(git.clone());
    let remote = github.clone();
    git.after_publishing(move |refresh| report(&remote, &refresh.new_head, MergeState::Clean));
    report(&github, HEAD, MergeState::Conflicting);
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
async fn an_accepted_pull_request_with_an_expired_entry_goes_back_naming_only_that_entry() {
    let world = conflicting("expired");
    world.git.plans(builds_pushed());
    world.git.expires(Ok(vec!["billing/unit".into()]));
    let mut merger = now();
    rounds(&world, &mut merger, 3).await;
    assert!(world.github.merged.lock().unwrap().is_empty());
    let handed_back = feedback(&world.domain);
    assert_eq!(handed_back.len(), 1, "{handed_back:?}");
    assert!(handed_back[0].contains("billing/unit") && handed_back[0].contains(PUSHED) && handed_back[0].contains("nothing to resolve"), "{}", handed_back[0]);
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
    assert!(handed_back[0].contains("conflicts with main"), "{}", handed_back[0]);
    assert!(world.git.publications().is_empty() && refresh_state(&world).is_none());
    assert!(world.github.merged.lock().unwrap().is_empty());
}

// spec: branch-update.delivered-pr/restart-after-the-push
#[tokio::test]
async fn a_restart_between_the_push_and_its_record_carries_the_delivery_to_the_pushed_head() {
    let world = conflicting("after-push");
    command(&world.domain, Actor::System, "plan", Command::RecordBranchRefresh { pr_id: "pr".into(), from_head: HEAD.into(), to_head: PUSHED.into(), added: None });
    report(&world.github, PUSHED, MergeState::Clean);
    let mut merger = now();
    rounds(&world, &mut merger, 3).await;
    assert_eq!(delivered_at(&world), PUSHED);
    assert!(accepted(&world.domain), "the acceptance moved with the delivery");
    assert_eq!(*world.github.merged.lock().unwrap(), vec![(7, PUSHED.to_owned(), MergeMethod::Squash)]);
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Settled));
    assert!(world.git.planned_requests().is_empty(), "nothing is pushed again");
}

// spec: branch-update.delivered-pr/restart-after-the-push
#[tokio::test]
async fn a_planned_update_whose_pushed_head_github_reports_is_carried_and_settled_without_pushing_again() {
    use alondra_engine_ports::github::PrMerger as _;
    let world = conflicting("carried");
    command(&world.domain, Actor::System, "plan", Command::RecordBranchRefresh { pr_id: "pr".into(), from_head: HEAD.into(), to_head: PUSHED.into(), added: None });
    report(&world.github, PUSHED, MergeState::Clean);
    let pr = world.domain.state().unwrap().pull_requests[&PrId::from("pr")].clone();
    let status = world.github.status(&pr).await.unwrap();
    let outcome = crate::branch_refresh_flow::bring_up_to_date(&*world.domain, &*world.github, &pr, &status).await.unwrap();
    assert_eq!(outcome, alondra_engine_ports::branch_refresh::Outcome::Current { head: PUSHED.into() });
    assert_eq!(delivered_at(&world), PUSHED);
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Settled));
    assert!(world.git.planned_requests().is_empty(), "nothing is pushed again");
}

// spec: branch-update.delivered-pr/restart-before-the-push
#[tokio::test]
async fn a_restart_before_the_push_drops_the_update_and_goes_on_as_before() {
    let world = conflicting("before-push");
    world.git.plans(Planned::Unavailable("the worktree is not at the pull request's head".into()));
    world.git.branch_at(Ok(Some(HEAD.into())));
    command(&world.domain, Actor::System, "plan", Command::RecordBranchRefresh { pr_id: "pr".into(), from_head: HEAD.into(), to_head: PUSHED.into(), added: None });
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
    domain.ports().provide::<dyn SpecWorktrees>(Arc::new(OwnWorktree(true)));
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
    assert!(feedback.iter().any(|f| f.body.contains("conflicts with")), "{feedback:?}");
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
    assert!(handed_back[0].contains("conflicts with release"), "{}", handed_back[0]);
}

const TIP: &str = "cccccccccccccccccccccccccccccccccccccccc";

/// Pull request 7 delivered and accepted at `HEAD` with no conflict, while `main` moved to `TIP`,
/// which the head does not hold.
fn moved(tag: &str) -> World {
    let world = conflicting(tag);
    report(&world.github, HEAD, MergeState::Clean);
    world.git.base_at(Ok(TIP.into()));
    world
}

fn merged(world: &World) -> Vec<(u64, String, MergeMethod)> {
    world.github.merged.lock().unwrap().clone()
}

fn refuses_merges(world: &World, refused: bool) {
    let mut merges = world.github.merges.lock().unwrap();
    if refused {
        merges.insert(7, Err("Something went wrong".into()));
    } else {
        merges.remove(&7);
    }
}

fn nothing_owed() -> Combination {
    Combination::Read { combined: Listing::Owed(vec![]), tip: Listing::Owed(vec![]) }
}

// spec: branch-update.combined-read/combination-holds-merges-at-the-head
#[tokio::test]
async fn a_pull_request_whose_combination_with_the_moved_base_reads_as_validated_is_merged_at_its_head() {
    let world = moved("combination-holds");
    world.git.combines(nothing_owed());
    rounds(&world, &mut now(), 1).await;
    assert_eq!(world.git.combinations(), vec![(HEAD.to_owned(), TIP.to_owned())]);
    assert_eq!(merged(&world), vec![(7, HEAD.to_owned(), MergeMethod::Squash)]);
    assert!(world.git.planned_requests().is_empty() && world.git.publications().is_empty(), "the branch is not touched");
    assert!(feedback(&world.domain).is_empty() && problems(&world.domain).is_empty());
    assert!(!told(&world.domain).iter().any(|message| message.contains("combin") || message.contains("up to date")), "{:?}", told(&world.domain));
}

// spec: branch-update.combined-read/combination-breaks-a-rule-goes-back
#[tokio::test]
async fn a_pull_request_whose_combination_breaks_a_rule_of_the_specs_goes_back_naming_it() {
    let world = moved("combination-breaks");
    command(&world.domain, user(), "merge-setting", Command::SetBranchUpdate { update: BranchUpdate::Merge });
    let problem = "specs/billing/late.feature:2: cites the decision refund-what-is-left, which does not exist";
    world.git.combines(Combination::Read { combined: Listing::Unloadable(vec![problem.into()]), tip: Listing::Owed(vec![]) });
    world.git.plans(builds_pushed());
    world.git.expires(Err(problem.into()));
    rounds(&world, &mut now(), 3).await;
    assert!(merged(&world).is_empty());
    assert_eq!(world.git.publications().len(), 1, "the branch is brought up to date once");
    assert_eq!(world.git.planned_requests()[0].method, BranchUpdate::Merge, "the user's setting, not the default");
    let handed_back = feedback(&world.domain);
    assert_eq!(handed_back.len(), 1, "{handed_back:?}");
    for said in ["do not load", "specs/billing/late.feature", "refund-what-is-left", PUSHED, "nothing to resolve"] {
        assert!(handed_back[0].contains(said), "{said}: {}", handed_back[0]);
    }
}

// spec: branch-update.combined-read/base-debt-does-not-hold-back
#[tokio::test]
async fn what_the_tip_of_the_base_already_lists_does_not_hold_the_pull_request_back() {
    let world = moved("base-debt");
    world.git.combines(Combination::Read { combined: Listing::Owed(vec!["shipping/unit".into()]),
        tip: Listing::Owed(vec!["billing/unit".into(), "shipping/unit".into()]) });
    rounds(&world, &mut now(), 1).await;
    assert_eq!(merged(&world), vec![(7, HEAD.to_owned(), MergeMethod::Squash)]);
    assert!(feedback(&world.domain).is_empty() && world.git.publications().is_empty());
}

// spec: branch-update.combined-read/head-holds-the-base-is-not-read
#[tokio::test]
async fn a_pull_request_whose_head_holds_the_tip_of_its_base_is_merged_without_reading_a_combination() {
    let world = moved("head-holds");
    world.git.head_holds(TIP);
    rounds(&world, &mut now(), 1).await;
    assert!(world.git.combinations().is_empty());
    assert_eq!(merged(&world), vec![(7, HEAD.to_owned(), MergeMethod::Squash)]);
}

// spec: branch-update.combined-read/repository-without-specs-merges-as-before
#[tokio::test]
async fn a_pull_request_of_a_repository_without_specs_is_merged_as_before() {
    let world = moved("without-specs");
    let reading: CommitReading = serde_json::from_value(serde_json::json!({ "commit": HEAD, "specs": false, "base": "b".repeat(40) })).unwrap();
    command(&world.domain, Actor::System, "read", Command::RecordCommitReading { task_id: "t".into(), reading });
    rounds(&world, &mut now(), 1).await;
    assert!(world.git.combinations().is_empty() && world.git.fetches() == 0);
    assert_eq!(merged(&world), vec![(7, HEAD.to_owned(), MergeMethod::Squash)]);
}

// spec: branch-update.combined-read/stacked-merges-as-before
#[tokio::test]
async fn a_pull_request_stacked_on_another_is_merged_without_reading_a_combination() {
    let (_home, domain, github) = crate::domain_merges::tests::stacked("main");
    let git = Arc::new(ScriptedRefresher::default());
    domain.ports().provide::<dyn SpecWorktrees>(Arc::new(OwnWorktree(true)));
    domain.ports().provide::<dyn BranchRefresher>(git.clone());
    git.base_at(Ok(TIP.into()));
    let child = "2".repeat(40);
    command(&domain, Actor::System, "child-on-main", Command::ObservePrState { pr_id: "pr-down".into(), head: child.clone(), base: "main".into(), state: PrState::Open, merged_head: None });
    if let Some(Ok(status)) = github.statuses.lock().unwrap().get_mut(&8) {
        status.base = "main".into();
    }
    now().merge_due(&*domain, &github).await.unwrap();
    assert!(!git.combinations().iter().any(|(head, _)| *head == child), "{:?}", git.combinations());
    assert!(github.merged.lock().unwrap().iter().any(|(number, head, _)| *number == 8 && *head == child), "{:?}", github.merged.lock().unwrap());
}

// spec: branch-update.combined-read/one-reading-per-head-and-tip
#[tokio::test]
async fn looking_again_at_the_same_head_and_tip_reads_the_combination_once() {
    let world = moved("once");
    world.git.combines(nothing_owed());
    refuses_merges(&world, true);
    let mut merger = now();
    rounds(&world, &mut merger, 4).await;
    assert!(merged(&world).is_empty());
    refuses_merges(&world, false);
    rounds(&world, &mut merger, 1).await;
    assert_eq!(world.git.combinations().len(), 1, "{:?}", world.git.combinations());
    assert_eq!(merged(&world), vec![(7, HEAD.to_owned(), MergeMethod::Squash)]);
}

// spec: branch-update.combined-read/new-tip-is-read-again
#[tokio::test]
async fn a_base_that_moves_again_before_the_merge_is_read_again_with_its_new_tip() {
    let world = moved("new-tip");
    let (a1, b2) = ("a1".repeat(20), "b2".repeat(20));
    world.git.base_at(Ok(a1.clone()));
    world.git.combines(nothing_owed());
    refuses_merges(&world, true);
    let mut merger = now();
    rounds(&world, &mut merger, 1).await;
    world.git.base_at(Ok(b2.clone()));
    refuses_merges(&world, false);
    rounds(&world, &mut merger, 1).await;
    assert_eq!(world.git.combinations(), vec![(HEAD.to_owned(), a1), (HEAD.to_owned(), b2)]);
    assert_eq!(merged(&world), vec![(7, HEAD.to_owned(), MergeMethod::Squash)]);
}

// spec: branch-update.combined-read/unfetchable-base-is-not-merged
#[tokio::test]
async fn a_base_alondra_cannot_fetch_leaves_the_pull_request_unmerged_at_that_look() {
    let world = moved("unfetchable");
    world.git.combines(nothing_owed());
    world.git.next_fetch(Err("could not read from the remote".into()));
    let mut merger = now();
    rounds(&world, &mut merger, 1).await;
    assert!(merged(&world).is_empty() && world.git.combinations().is_empty());
    assert!(feedback(&world.domain).is_empty() && problems(&world.domain).is_empty() && told(&world.domain).is_empty());
    rounds(&world, &mut merger, 1).await;
    assert_eq!(world.git.fetches(), 2);
    assert_eq!(world.git.combinations(), vec![(HEAD.to_owned(), TIP.to_owned())]);
    assert_eq!(merged(&world), vec![(7, HEAD.to_owned(), MergeMethod::Squash)]);
}

// spec: branch-update.combined-read/restart-reads-once-more
#[tokio::test]
async fn a_restart_costs_one_more_reading_and_nothing_else() {
    let world = moved("restart");
    world.git.combines(nothing_owed());
    refuses_merges(&world, true);
    rounds(&world, &mut now(), 1).await;
    refuses_merges(&world, false);
    rounds(&world, &mut now(), 1).await;
    assert_eq!(world.git.combinations().len(), 2);
    assert_eq!(merged(&world), vec![(7, HEAD.to_owned(), MergeMethod::Squash)]);
    assert!(feedback(&world.domain).is_empty() && world.git.publications().is_empty() && problems(&world.domain).is_empty());
}

// spec: branch-update.combined-read/new-tip-is-read-again
#[tokio::test]
async fn a_new_tip_whose_combination_adds_something_holds_the_pull_request_back() {
    let world = moved("new-tip-adds");
    let (a1, b2) = ("a1".repeat(20), "b2".repeat(20));
    world.git.base_at(Ok(a1.clone()));
    world.git.combines(nothing_owed());
    refuses_merges(&world, true);
    let mut merger = now();
    rounds(&world, &mut merger, 1).await;
    world.git.base_at(Ok(b2.clone()));
    world.git.combines(Combination::Read { combined: Listing::Owed(vec!["billing/unit".into()]), tip: Listing::Owed(vec![]) });
    world.git.plans(builds_pushed());
    world.git.expires(Ok(vec!["billing/unit".into()]));
    refuses_merges(&world, false);
    rounds(&world, &mut merger, 2).await;
    assert_eq!(world.git.combinations(), vec![(HEAD.to_owned(), a1), (HEAD.to_owned(), b2)]);
    assert!(merged(&world).is_empty(), "{:?}", merged(&world));
    let handed_back = feedback(&world.domain);
    assert_eq!(handed_back.len(), 1, "{handed_back:?}");
    assert!(handed_back[0].contains("billing/unit") && handed_back[0].contains(PUSHED), "{}", handed_back[0]);
}

// spec: branch-update.combined-read/failing-reading-raises-one-card
#[tokio::test]
async fn a_combination_alondra_keeps_failing_to_read_raises_one_card_and_withdraws_it_once_a_reading_works() {
    let world = moved("failing-reading");
    let (first, error) = ("fatal: unable to access the remote: timed out", "fatal: 'origin' does not appear to be a git repository");
    world.git.combines(nothing_owed());
    world.git.next_fetch(Err(first.into()));
    world.git.next_fetch(Err("fatal: could not read Username: terminal prompts disabled".into()));
    world.git.next_fetch(Err(error.into()));
    world.git.base_at(Err("fatal: later".into()));
    let mut merger = now();
    rounds(&world, &mut merger, 2).await;
    assert!(problems(&world.domain).is_empty(), "two failed looks raise nothing yet");
    rounds(&world, &mut merger, 1).await;
    assert!(merged(&world).is_empty());
    let raised = problems(&world.domain);
    assert_eq!(raised.len(), 1, "{raised:?}");
    assert_eq!(raised[0].card.effective_title(), "Alondra can't merge PR #7: it could not read it combined with main");
    let card = format!("{:?}", raised[0].card);
    assert!(card.contains(error) && !card.contains(first) && card.contains("git fetch origin main"), "the last error: {card}");
    assert_eq!(raised[0].scope, Scope::Task { task_id: "t".into() });
    rounds(&world, &mut merger, 2).await;
    assert_eq!(problems(&world.domain).len(), 1, "it stays one card while the reading keeps failing");
    assert!(feedback(&world.domain).is_empty() && told(&world.domain).is_empty() && merged(&world).is_empty());
    world.git.base_at(Ok(TIP.into()));
    rounds(&world, &mut merger, 1).await;
    assert_eq!(merged(&world), vec![(7, HEAD.to_owned(), MergeMethod::Squash)]);
    assert!(problems(&world.domain).iter().all(|card| card.withdrawn));
    assert!(feedback(&world.domain).is_empty());
}

// spec: branch-update.combined-read/conflicted-combination-goes-to-github
#[tokio::test]
async fn a_combination_git_reports_in_conflict_goes_on_to_the_merge_github_decides() {
    let world = moved("conflicted-combination");
    world.git.combines(Combination::Conflicted);
    rounds(&world, &mut now(), 1).await;
    assert_eq!(world.git.combinations(), vec![(HEAD.to_owned(), TIP.to_owned())]);
    assert_eq!(merged(&world), vec![(7, HEAD.to_owned(), MergeMethod::Squash)]);
    assert!(world.git.planned_requests().is_empty() && world.git.publications().is_empty(), "the branch is never pushed to");
    assert!(feedback(&world.domain).is_empty() && problems(&world.domain).is_empty());
}

// spec: branch-update.combined-read/no-own-worktree-merges-as-before
#[tokio::test]
async fn a_pull_request_whose_task_has_no_worktree_of_its_own_is_merged_without_reading() {
    let world = moved("no-worktree");
    world.domain.ports().provide::<dyn SpecWorktrees>(Arc::new(OwnWorktree(false)));
    world.git.combines(Combination::Read { combined: Listing::Owed(vec!["billing/unit".into()]), tip: Listing::Owed(vec![]) });
    rounds(&world, &mut now(), 1).await;
    assert!(world.git.combinations().is_empty() && world.git.fetches() == 0);
    assert_eq!(merged(&world), vec![(7, HEAD.to_owned(), MergeMethod::Squash)]);
    assert!(feedback(&world.domain).is_empty() && problems(&world.domain).is_empty());
}

// spec: branch-update.combined-read/updated-head-owing-nothing-merges-there
#[tokio::test]
async fn a_pull_request_whose_updated_head_owes_nothing_is_merged_there_without_a_message() {
    let world = moved("updated-owes-nothing");
    world.git.combines(Combination::Read { combined: Listing::Owed(vec!["billing/unit".into()]), tip: Listing::Owed(vec![]) });
    world.git.plans(builds_pushed());
    world.git.expires(Ok(vec![]));
    let (remote, git) = (world.github.clone(), Arc::downgrade(&world.git));
    world.git.after_publishing(move |refresh| {
        report(&remote, &refresh.new_head, MergeState::Clean);
        if let Some(git) = git.upgrade() { git.head_holds(TIP) }
    });
    rounds(&world, &mut now(), 4).await;
    assert_eq!(world.git.publications().len(), 1);
    assert_eq!(merged(&world), vec![(7, PUSHED.to_owned(), MergeMethod::Squash)]);
    assert_eq!(world.git.combinations(), vec![(HEAD.to_owned(), TIP.to_owned())], "the updated head holds the tip");
    assert!(feedback(&world.domain).is_empty() && problems(&world.domain).is_empty());
    assert!(!told(&world.domain).iter().any(|message| message.contains("billing/unit") || message.contains("up to date") || message.contains("combin")),
        "{:?}", told(&world.domain));
}

/// A card for pull request 7 whose combined reading failed 3 times, raised by a merge loop that
/// then stopped, as the daemon does on a restart.
async fn left_by_a_restart(world: &World) {
    world.git.combines(nothing_owed());
    world.git.base_at(Err("fatal: 'origin' does not appear to be a git repository".into()));
    rounds(world, &mut now(), 3).await;
    assert_eq!(problems(&world.domain).iter().filter(|card| !card.withdrawn).count(), 1);
}

// spec: branch-update.combined-read/failing-reading-raises-one-card
#[tokio::test]
async fn a_card_raised_before_a_restart_is_withdrawn_once_a_reading_works() {
    let world = moved("card-across-restart");
    left_by_a_restart(&world).await;
    world.git.base_at(Ok(TIP.into()));
    rounds(&world, &mut now(), 1).await;
    assert_eq!(merged(&world), vec![(7, HEAD.to_owned(), MergeMethod::Squash)]);
    assert!(problems(&world.domain).iter().all(|card| card.withdrawn), "{:?}", problems(&world.domain));
}

// spec: branch-update.combined-read/failing-reading-raises-one-card
#[tokio::test]
async fn a_card_raised_before_a_restart_goes_when_its_pull_request_is_no_longer_merged() {
    for looked_after_restart in [false, true] {
        let world = moved("card-of-a-pr-not-due");
        left_by_a_restart(&world).await;
        let mut merger = now();
        if looked_after_restart {
            rounds(&world, &mut merger, 1).await;
            assert_eq!(problems(&world.domain).iter().filter(|card| !card.withdrawn).count(), 1, "still failing: the card stays");
        }
        command(&world.domain, user(), "changes", Command::SubmitFeedback { merge_failure: None, attachments: vec![], presentation_id: "d".into(),
            targets: targets(), body: "One more fix".into(), instruction: Instruction::Changes });
        rounds(&world, &mut merger, 1).await;
        assert!(merged(&world).is_empty());
        assert!(problems(&world.domain).iter().all(|card| card.withdrawn), "looked after restart {looked_after_restart}: {:?}", problems(&world.domain));
    }
}

// spec: branch-update.combined-read/failing-reading-raises-one-card
#[tokio::test]
async fn a_default_branch_github_keeps_failing_to_report_raises_the_same_card() {
    let world = moved("default-branch-unread");
    world.git.combines(nothing_owed());
    *world.github.default_failure.lock().unwrap() = Some("HTTP 502: Bad Gateway".into());
    let mut merger = now();
    rounds(&world, &mut merger, 3).await;
    assert!(merged(&world).is_empty() && world.git.fetches() == 0);
    let raised = problems(&world.domain);
    assert_eq!(raised.len(), 1, "{raised:?}");
    assert_eq!(raised[0].card.effective_title(), "Alondra can't merge PR #7: it could not read it combined with main");
    assert!(format!("{:?}", raised[0].card).contains("HTTP 502: Bad Gateway"));
    *world.github.default_failure.lock().unwrap() = None;
    rounds(&world, &mut merger, 1).await;
    assert_eq!(merged(&world), vec![(7, HEAD.to_owned(), MergeMethod::Squash)]);
    assert!(problems(&world.domain).iter().all(|card| card.withdrawn));
}

// spec: branch-update.combined-read/failing-reading-raises-one-card
#[tokio::test]
async fn a_card_raised_before_a_restart_goes_when_the_first_look_after_it_settles_the_pull_request_before_reading() {
    let world = delivered("auto-card-across-restart", true);
    report(&world.github, HEAD, MergeState::Clean);
    world.git.base_at(Ok(TIP.into()));
    left_by_a_restart(&world).await;
    if let Some(Ok(status)) = world.github.statuses.lock().unwrap().get_mut(&7) {
        status.state = PrState::Closed;
    }
    rounds(&world, &mut now(), 2).await;
    assert!(merged(&world).is_empty());
    assert_eq!(world.domain.state().unwrap().pull_requests[&PrId::from("pr")].state, PrState::Closed);
    assert!(problems(&world.domain).iter().all(|card| card.withdrawn), "{:?}", problems(&world.domain));
}

fn open_cards(world: &World) -> Vec<String> {
    problems(&world.domain).into_iter().filter(|card| !card.withdrawn).map(|card| card.card.effective_title().to_owned()).collect()
}

// spec: branch-update.combined-read/failing-reading-raises-one-card
#[tokio::test]
async fn a_card_withdrawn_before_a_restart_is_not_taken_over_by_the_next_process() {
    let world = moved("withdrawn-not-taken-over");
    left_by_a_restart(&world).await;
    refuses_merges(&world, true);
    world.git.base_at(Ok(TIP.into()));
    rounds(&world, &mut now(), 1).await;
    assert!(merged(&world).is_empty() && open_cards(&world).is_empty(), "the reading worked: {:?}", open_cards(&world));
    world.git.base_at(Err("fatal: 'origin' does not appear to be a git repository".into()));
    rounds(&world, &mut now(), 3).await;
    assert_eq!(open_cards(&world), vec!["Alondra can't merge PR #7: it could not read it combined with main".to_owned()]);
}

// spec: branch-update.combined-read/failing-reading-raises-one-card
#[tokio::test]
async fn two_pull_requests_of_one_task_whose_readings_fail_each_have_their_own_card() {
    let (seven, eight) = ("github.com/owner/repo#7", "github.com/owner/repo#8");
    let (home, domain, github) = presented_prs(false, &[(seven, 7), (eight, 8)]);
    for pr in [seven, eight] {
        observe_verdict(&domain, pr, HEAD, MergeVerdict::mergeable());
    }
    command(&domain, user(), "accept-both", Command::AcceptDelivery { presentation_id: "d".into(),
        targets: [seven, eight].map(|pr| DeliveryTarget::PullRequest { pr_id: pr.into(), head: HEAD.into() }).to_vec() });
    let git = Arc::new(ScriptedRefresher::default());
    domain.ports().provide::<dyn SpecWorktrees>(Arc::new(OwnWorktree(true)));
    domain.ports().provide::<dyn BranchRefresher>(git.clone());
    let world = World { _home: home, domain, github: Arc::new(github), git };
    world.git.combines(nothing_owed());
    world.git.base_at(Err("fatal: 'origin' does not appear to be a git repository".into()));
    let mut merger = now();
    rounds(&world, &mut merger, 3).await;
    let mut cards = open_cards(&world);
    cards.sort();
    assert_eq!(cards, ["Alondra can't merge PR #7: it could not read it combined with main", "Alondra can't merge PR #8: it could not read it combined with main"]);
    world.git.base_at(Ok(TIP.into()));
    world.git.next_fetch(Err("fatal: 'origin' does not appear to be a git repository".into()));
    rounds(&world, &mut merger, 1).await;
    assert_eq!(merged(&world), vec![(8, HEAD.to_owned(), MergeMethod::Squash)], "pull request 7 is looked at first and its fetch fails");
    assert_eq!(open_cards(&world), ["Alondra can't merge PR #7: it could not read it combined with main"]);
}

// spec: branch-update.combined-read/failing-reading-raises-one-card
#[tokio::test]
async fn a_reading_that_works_withdraws_the_card_while_the_update_it_started_is_pending() {
    let world = moved("card-while-update-pending");
    world.git.base_at(Err("fatal: 'origin' does not appear to be a git repository".into()));
    let mut merger = now();
    rounds(&world, &mut merger, 3).await;
    assert_eq!(open_cards(&world).len(), 1);
    world.git.base_at(Ok(TIP.into()));
    world.git.combines(Combination::Read { combined: Listing::Owed(vec!["billing/unit".into()]), tip: Listing::Owed(vec![]) });
    world.git.plans(builds_pushed());
    world.git.after_publishing(|_| {});
    rounds(&world, &mut merger, 1).await;
    assert_eq!(world.git.publications().len(), 1);
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Planned), "GitHub has not reported the pushed head yet");
    assert!(merged(&world).is_empty() && feedback(&world.domain).is_empty());
    assert!(open_cards(&world).is_empty(), "the reading worked: {:?}", open_cards(&world));
}

// spec: branch-update.combined-read/failing-reading-raises-one-card
#[tokio::test]
async fn a_default_branch_githubs_spent_api_limit_holds_back_raises_no_card() {
    let world = moved("default-branch-limited");
    world.git.combines(nothing_owed());
    *world.github.default_failure.lock().unwrap() = Some(crate::domain_github::GhFailure::RateLimited(
        alondra_engine_ports::github_limit::RateLimit::primary("API rate limit exceeded for user ID 1.")));
    let mut merger = now();
    rounds(&world, &mut merger, 5).await;
    assert!(merged(&world).is_empty() && world.git.fetches() == 0);
    assert!(problems(&world.domain).is_empty(), "the limit resets by itself: {:?}", open_cards(&world));
    assert!(feedback(&world.domain).is_empty() && told(&world.domain).is_empty());
    *world.github.default_failure.lock().unwrap() = None;
    rounds(&world, &mut merger, 1).await;
    assert_eq!(merged(&world), vec![(7, HEAD.to_owned(), MergeMethod::Squash)]);
}

// spec: branch-update.combined-read/failing-reading-raises-one-card
#[tokio::test]
async fn githubs_api_limit_spent_while_the_combination_is_read_does_not_hand_the_pull_request_back() {
    let world = moved("limit-while-updating");
    world.git.combines(Combination::Read { combined: Listing::Owed(vec!["billing/unit".into()]), tip: Listing::Owed(vec![]) });
    world.git.plans(builds_pushed());
    world.git.expires(Ok(vec![]));
    let (remote, git) = (world.github.clone(), Arc::downgrade(&world.git));
    world.git.after_publishing(move |refresh| {
        report(&remote, &refresh.new_head, MergeState::Clean);
        if let Some(git) = git.upgrade() { git.head_holds(TIP) }
    });
    let github = Arc::downgrade(&world.github);
    *world.github.on_default.lock().unwrap() = Some(Box::new(move || {
        let Some(github) = github.upgrade() else { return };
        let limited = Arc::downgrade(&github);
        *github.on_default.lock().unwrap() = Some(Box::new(move || {
            let Some(github) = limited.upgrade() else { return };
            *github.default_failure.lock().unwrap() = Some(crate::domain_github::GhFailure::RateLimited(
                alondra_engine_ports::github_limit::RateLimit::primary("API rate limit exceeded for user ID 1.")));
        }));
    }));
    let mut merger = now();
    rounds(&world, &mut merger, 3).await;
    assert_eq!(world.git.publications().len(), 1);
    assert!(merged(&world).is_empty());
    assert!(feedback(&world.domain).is_empty() && told(&world.domain).is_empty(), "the limit resets by itself: {:?}", told(&world.domain));
    assert!(problems(&world.domain).is_empty(), "{:?}", open_cards(&world));
    *world.github.default_failure.lock().unwrap() = None;
    rounds(&world, &mut merger, 1).await;
    assert_eq!(merged(&world), vec![(7, PUSHED.to_owned(), MergeMethod::Squash)]);
}

/// GitHub's spent API limit hands no delivery back (F-GH-8), on the conflict path too.
#[tokio::test]
async fn a_conflicting_pull_request_whose_default_branch_githubs_spent_limit_holds_back_waits_without_going_back() {
    let world = conflicting("conflict-limited");
    world.git.plans(builds_pushed());
    *world.github.default_failure.lock().unwrap() = Some(crate::domain_github::GhFailure::RateLimited(
        alondra_engine_ports::github_limit::RateLimit::primary("API rate limit exceeded for user ID 1.")));
    let mut merger = now();
    rounds(&world, &mut merger, 3).await;
    assert!(merged(&world).is_empty() && world.git.publications().is_empty());
    assert!(feedback(&world.domain).is_empty() && told(&world.domain).is_empty(), "the limit resets by itself: {:?}", told(&world.domain));
    assert!(problems(&world.domain).is_empty(), "{:?}", open_cards(&world));
    *world.github.default_failure.lock().unwrap() = None;
    rounds(&world, &mut merger, 3).await;
    assert_eq!(merged(&world), vec![(7, PUSHED.to_owned(), MergeMethod::Squash)]);
}

fn limited_tip_and_billing_added() -> Combination {
    Combination::Read { combined: Listing::Owed(vec!["billing/unit".into(), "shipping/unit".into()]), tip: Listing::Owed(vec!["shipping/unit".into()]) }
}

/// Pull request 7 brought up to date at its first look, whose pushed head GitHub reports only after
/// that look, and whose updated head lists the base's debt besides what the combination added.
async fn reported_on_a_later_look(tag: &str, restart: bool) -> World {
    let world = moved(tag);
    world.git.combines(limited_tip_and_billing_added());
    world.git.plans(builds_pushed());
    world.git.expires(Ok(vec!["billing/unit".into(), "shipping/unit".into()]));
    world.git.after_publishing(|_| {});
    let mut merger = now();
    rounds(&world, &mut merger, 1).await;
    assert_eq!(world.git.publications().len(), 1);
    assert!(feedback(&world.domain).is_empty(), "GitHub has not reported the pushed head yet");
    report(&world.github, PUSHED, MergeState::Clean);
    world.git.head_holds(TIP);
    let mut merger = if restart { now() } else { merger };
    rounds(&world, &mut merger, 2).await;
    world
}

// spec: branch-update.combined-read/later-settled-update-names-only-what-it-added
#[tokio::test]
async fn an_update_github_reports_on_a_later_look_hands_back_only_what_the_combination_added() {
    for restart in [false, true] {
        let world = reported_on_a_later_look(if restart { "later-look-restart" } else { "later-look" }, restart).await;
        assert!(merged(&world).is_empty(), "{:?}", merged(&world));
        let handed_back = feedback(&world.domain);
        assert_eq!(handed_back.len(), 1, "{handed_back:?}");
        assert!(handed_back[0].contains("billing/unit") && handed_back[0].contains(PUSHED), "{}", handed_back[0]);
        assert!(!handed_back[0].contains("shipping/unit"), "the base's own debt: {}", handed_back[0]);
        assert_eq!(refresh_state(&world), Some(BranchRefreshState::Settled));
    }
}

// spec: branch-update.combined-read/failing-update-counts-toward-the-card
#[tokio::test]
async fn an_update_alondra_keeps_failing_to_make_raises_the_same_card_and_hands_nothing_back() {
    let world = moved("failing-update");
    let (first, last) = ("fatal: unable to access the remote: timed out", "error: failed to push some refs: the remote hung up");
    world.git.combines(Combination::Read { combined: Listing::Owed(vec!["billing/unit".into()]), tip: Listing::Owed(vec![]) });
    world.git.plans(Planned::Failed(first.into()));
    world.git.plans(Planned::Failed("fatal: could not read from remote repository".into()));
    world.git.plans(builds_pushed());
    world.git.publishes(Err(last.into()));
    let mut merger = now();
    rounds(&world, &mut merger, 2).await;
    assert!(problems(&world.domain).is_empty(), "two failed looks raise nothing yet");
    rounds(&world, &mut merger, 1).await;
    assert!(merged(&world).is_empty());
    assert!(feedback(&world.domain).is_empty() && told(&world.domain).is_empty(), "{:?}", told(&world.domain));
    let raised = problems(&world.domain);
    assert_eq!(raised.len(), 1, "{raised:?}");
    assert_eq!(raised[0].card.effective_title(), "Alondra can't merge PR #7: it could not read it combined with main");
    let card = format!("{:?}", raised[0].card);
    assert!(card.contains(last) && !card.contains(first), "the last error: {card}");
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Dropped), "the failed push left nothing to settle");
    world.git.plans(builds_pushed());
    world.git.expires(Ok(vec![]));
    let (remote, git) = (world.github.clone(), Arc::downgrade(&world.git));
    world.git.after_publishing(move |refresh| {
        report(&remote, &refresh.new_head, MergeState::Clean);
        if let Some(git) = git.upgrade() { git.head_holds(TIP) }
    });
    rounds(&world, &mut merger, 3).await;
    assert_eq!(merged(&world), vec![(7, PUSHED.to_owned(), MergeMethod::Squash)]);
    assert!(problems(&world.domain).iter().all(|card| card.withdrawn));
    assert!(feedback(&world.domain).is_empty());
}

// spec: branch-update.delivered-pr/auto-merge-update-has-one-owner
#[tokio::test]
async fn a_delivery_alondra_merges_by_itself_is_brought_up_to_date_by_the_merge_loop_alone() {
    let world = delivered("one-owner", true);
    command(&world.domain, Actor::System, "plan", Command::RecordBranchRefresh { pr_id: "pr".into(), from_head: HEAD.into(), to_head: PUSHED.into(), added: None });
    world.git.plans(builds_pushed());
    let pr = world.domain.state().unwrap().pull_requests[&PrId::from("pr")].clone();
    let status = alondra_engine_ports::github::PrMerger::status(&*world.github, &pr).await.unwrap();
    assert_eq!(status.head, HEAD, "GitHub does not report the pushed head yet");
    let port: &dyn alondra_engine_ports::branch_refresh::DeliveredUpdates = &crate::domain_merges::Updates;
    let outcome = port.bring_up_to_date(&*world.domain, &pr, &status).await.unwrap();
    assert_eq!(outcome, alondra_engine_ports::branch_refresh::Outcome::Pending);
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Planned));
    assert!(world.git.planned_requests().is_empty() && world.git.publications().is_empty());
}

// spec: branch-update.combined-read/unpushed-update-is-read-again
#[tokio::test]
async fn an_update_the_combined_read_planned_but_never_pushed_is_read_again_before_another_one() {
    let world = moved("unpushed");
    command(&world.domain, Actor::System, "plan", Command::RecordBranchRefresh {
        pr_id: "pr".into(), from_head: HEAD.into(), to_head: PUSHED.into(), added: Some("the suite billing/unit".into()) });
    world.git.combines(limited_tip_and_billing_added());
    world.git.plans(builds_pushed());
    world.git.expires(Ok(vec!["billing/unit".into(), "shipping/unit".into()]));
    let (remote, git) = (world.github.clone(), Arc::downgrade(&world.git));
    world.git.after_publishing(move |refresh| {
        report(&remote, &refresh.new_head, MergeState::Clean);
        if let Some(git) = git.upgrade() { git.head_holds(TIP) }
    });
    let mut merger = now();
    rounds(&world, &mut merger, 1).await;
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Dropped));
    assert!(world.git.planned_requests().is_empty(), "nothing is remade before the combination is read again");
    rounds(&world, &mut merger, 3).await;
    assert_eq!(world.git.combinations(), vec![(HEAD.to_owned(), TIP.to_owned())]);
    assert!(merged(&world).is_empty(), "{:?}", merged(&world));
    let handed_back = feedback(&world.domain);
    assert_eq!(handed_back.len(), 1, "{handed_back:?}");
    assert!(handed_back[0].contains("billing/unit") && !handed_back[0].contains("shipping/unit"), "{}", handed_back[0]);
}

// spec: branch-update.delivered-pr/pushed-head-github-does-not-show-yet
#[tokio::test]
async fn a_pushed_update_github_does_not_report_yet_is_waited_for_and_not_made_again() {
    let world = conflicting("github-lags");
    world.git.plans(builds_pushed());
    world.git.after_publishing(|_| {});
    let mut merger = now();
    rounds(&world, &mut merger, 1).await;
    assert_eq!(world.git.publications().len(), 1);
    rounds(&world, &mut merger, 2).await;
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Planned));
    assert_eq!((world.git.planned_requests().len(), world.git.publications().len()), (1, 1), "nothing is planned or pushed again");
    assert!(feedback(&world.domain).is_empty() && told(&world.domain).is_empty(), "{:?}", told(&world.domain));
    report(&world.github, PUSHED, MergeState::Clean);
    rounds(&world, &mut merger, 3).await;
    assert_eq!(merged(&world), vec![(7, PUSHED.to_owned(), MergeMethod::Squash)]);
    assert_eq!(world.git.publications().len(), 1);
}

// spec: branch-update.delivered-pr/pushed-head-github-does-not-show-yet
// spec: branch-update.combined-read/failing-update-counts-toward-the-card
#[tokio::test]
async fn a_remote_branch_that_keeps_failing_to_be_read_keeps_the_update_and_raises_the_same_card() {
    let world = conflicting("branch-unread");
    command(&world.domain, Actor::System, "plan", Command::RecordBranchRefresh { pr_id: "pr".into(), from_head: HEAD.into(), to_head: PUSHED.into(), added: None });
    let unreachable = "fatal: unable to access the remote";
    world.git.branch_at(Err(unreachable.into()));
    let mut merger = now();
    rounds(&world, &mut merger, 2).await;
    assert!(problems(&world.domain).is_empty(), "two failed looks raise nothing yet");
    rounds(&world, &mut merger, 1).await;
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Planned));
    assert!(world.git.planned_requests().is_empty() && feedback(&world.domain).is_empty() && merged(&world).is_empty());
    assert!(told(&world.domain).is_empty(), "{:?}", told(&world.domain));
    let raised = problems(&world.domain);
    assert_eq!(raised.len(), 1, "{raised:?}");
    assert_eq!(raised[0].card.effective_title(), "Alondra can't merge PR #7: it could not read it combined with main");
    assert!(format!("{:?}", raised[0].card).contains(unreachable));
    world.git.branch_at(Ok(Some(PUSHED.into())));
    rounds(&world, &mut merger, 1).await;
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Planned), "the push landed: the update waits for GitHub");
    report(&world.github, PUSHED, MergeState::Clean);
    rounds(&world, &mut merger, 3).await;
    assert_eq!(merged(&world), vec![(7, PUSHED.to_owned(), MergeMethod::Squash)]);
    assert!(problems(&world.domain).iter().all(|card| card.withdrawn), "the update that settles withdraws the card");
}

// spec: branch-update.delivered-pr/pushed-head-github-does-not-show-yet
#[tokio::test]
async fn a_failed_push_whose_remote_branch_cannot_be_read_keeps_the_update_until_it_can_be() {
    let world = conflicting("push-unread");
    world.git.plans(builds_pushed());
    world.git.publishes(Err("error: the remote end hung up unexpectedly".into()));
    world.git.branch_at(Err("fatal: unable to access the remote".into()));
    let mut merger = now();
    rounds(&world, &mut merger, 2).await;
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Planned), "the update is kept while the remote cannot be read");
    assert!(feedback(&world.domain).is_empty() && merged(&world).is_empty(), "{:?}", feedback(&world.domain));
    assert_eq!((world.git.planned_requests().len(), world.git.publications().len()), (1, 1));
    world.git.branch_at(Ok(Some(PUSHED.into())));
    report(&world.github, PUSHED, MergeState::Clean);
    rounds(&world, &mut merger, 3).await;
    assert_eq!(merged(&world), vec![(7, PUSHED.to_owned(), MergeMethod::Squash)]);
    assert!(accepted(&world.domain), "the acceptance moved with the delivery");
}

// spec: branch-update.delivered-pr/one-update-at-a-time
#[tokio::test]
async fn a_look_that_stopped_waiting_for_a_plan_keeps_the_pull_request_claimed_until_git_ends() {
    use alondra_engine_ports::github::PrMerger as _;
    let world = delivered("claimed-until-git-ends", false);
    world.git.plans(builds_pushed());
    let planning = world.git.hold_plans();
    let _release = Release(world.git.clone());
    let pr = world.domain.state().unwrap().pull_requests[&PrId::from("pr")].clone();
    let status = world.github.status(&pr).await.unwrap();
    let (domain, github) = (world.domain.clone(), world.github.clone());
    let first = tokio::spawn(async move { crate::branch_refresh_flow::bring_up_to_date(&*domain, &*github, &pr, &status).await.unwrap() });
    alondra_core::clock::spawn_blocking(move || planning.recv()).await.unwrap().unwrap();
    first.abort();
    let _ = first.await;
    accept(&world.domain);
    let mut merger = now();
    rounds(&world, &mut merger, 1).await;
    assert_eq!(world.git.planned_requests().len(), 1, "the abandoned plan still runs, so the look plans nothing");
    assert!(world.git.publications().is_empty() && merged(&world).is_empty());
}

// spec: branch-update.delivered-pr/pushed-head-github-does-not-show-yet
#[tokio::test]
async fn a_push_that_reports_a_failure_but_reached_the_remote_is_waited_for_and_not_made_again() {
    let world = conflicting("push-reached");
    world.git.plans(builds_pushed());
    world.git.publishes(Err("error: the remote end hung up unexpectedly".into()));
    world.git.branch_at(Ok(Some(PUSHED.into())));
    let mut merger = now();
    rounds(&world, &mut merger, 2).await;
    assert_eq!(refresh_state(&world), Some(BranchRefreshState::Planned));
    assert_eq!((world.git.planned_requests().len(), world.git.publications().len()), (1, 1), "nothing is planned or pushed again");
    assert!(feedback(&world.domain).is_empty() && told(&world.domain).is_empty(), "{:?}", feedback(&world.domain));
    report(&world.github, PUSHED, MergeState::Clean);
    rounds(&world, &mut merger, 3).await;
    assert_eq!(merged(&world), vec![(7, PUSHED.to_owned(), MergeMethod::Squash)]);
    assert!(accepted(&world.domain), "the acceptance moved with the delivery");
}

/// Lets the plan that waits go on when the test ends, also when an assertion fails before it does.
struct Release(Arc<ScriptedRefresher>);
impl Drop for Release {
    fn drop(&mut self) { self.0.release_plans() }
}

// spec: branch-update.delivered-pr/one-update-at-a-time
#[tokio::test]
async fn only_one_loop_brings_a_pull_request_up_to_date_at_a_time() {
    use alondra_engine_ports::github::PrMerger as _;
    let world = delivered("one-at-a-time", false);
    world.git.plans(builds_pushed());
    let planning = world.git.hold_plans();
    let _release = Release(world.git.clone());
    let pr = world.domain.state().unwrap().pull_requests[&PrId::from("pr")].clone();
    let status = world.github.status(&pr).await.unwrap();
    let (domain, github) = (world.domain.clone(), world.github.clone());
    let details = tokio::spawn(async move { crate::branch_refresh_flow::bring_up_to_date(&*domain, &*github, &pr, &status).await.unwrap() });
    alondra_core::clock::spawn_blocking(move || planning.recv()).await.unwrap().unwrap();
    accept(&world.domain);
    let mut merger = now();
    rounds(&world, &mut merger, 1).await;
    assert_eq!(world.git.planned_requests().len(), 1, "the look plans nothing while the other update is prepared");
    assert!(world.git.publications().is_empty() && merged(&world).is_empty());
    assert!(feedback(&world.domain).is_empty(), "{:?}", feedback(&world.domain));
    world.git.release_plans();
    details.await.unwrap();
    rounds(&world, &mut merger, 3).await;
    let pushed: Vec<String> = world.git.publications().into_iter().map(|(_, refresh)| refresh.new_head).collect();
    assert_eq!(pushed, vec![PUSHED.to_owned()], "the update being prepared is the only one pushed");
    assert_eq!(merged(&world), vec![(7, PUSHED.to_owned(), MergeMethod::Squash)]);
}

// spec: branch-update.delivered-pr/delivery-changed-while-prepared
#[tokio::test]
async fn an_update_whose_delivery_changed_while_it_was_prepared_is_not_pushed() {
    let world = conflicting("changed-while-prepared");
    world.git.plans(builds_pushed());
    let planning = world.git.hold_plans();
    let _release = Release(world.git.clone());
    let (domain, github) = (world.domain.clone(), world.github.clone());
    let look = tokio::spawn(async move { now().merge_due(&*domain, &*github).await.unwrap() });
    alondra_core::clock::spawn_blocking(move || planning.recv()).await.unwrap().unwrap();
    command(&world.domain, user(), "changes", Command::SubmitFeedback { merge_failure: None, attachments: vec![], presentation_id: "d".into(),
        targets: targets(), body: "Rename the refund field".into(), instruction: Instruction::Changes });
    world.git.release_plans();
    look.await.unwrap();
    assert!(world.git.publications().is_empty() && refresh_state(&world).is_none(), "nothing is recorded or pushed");
    assert!(merged(&world).is_empty());
    assert_eq!(feedback(&world.domain), vec!["Rename the refund field".to_owned()]);
    assert!(!told(&world.domain).iter().any(|message| message.contains("conflict")), "{:?}", told(&world.domain));
}
