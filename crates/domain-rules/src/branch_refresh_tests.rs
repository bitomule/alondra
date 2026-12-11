//! The update of a pull request's branch Alondra makes itself: recorded before it is pushed, it
//! carries the delivery, the acceptance and the authorization to the pushed head.
use super::*;
use crate::several_prs_tests::{FIRST_HEAD, PUBLIC, at_work, exec, must, node, observe, pr, register, result, user};

const PUSHED: &str = "2222222222222222222222222222222222222222";
const OTHER: &str = "3333333333333333333333333333333333333333";
const UNRELATED: &str = "4444444444444444444444444444444444444444";

/// Pull request 17 delivered at `FIRST_HEAD`, accepted and authorized to merge at it.
fn accepted() -> DomainState {
    let mut s = at_work();
    register(&mut s, "bitomule/alondra", 17, FIRST_HEAD);
    must(&mut s, node(), result("final", vec![pr(PUBLIC, FIRST_HEAD)], true));
    must(&mut s, user(), Command::AcceptDelivery { presentation_id: "final".into(), targets: vec![pr(PUBLIC, FIRST_HEAD)] });
    must(&mut s, user(), Command::AuthorizeMerge {
        authorization_id: "go".into(), presentation_id: "final".into(), pr_id: PUBLIC.into(), expected_head: FIRST_HEAD.into(),
        method: MergeMethod::Squash, despite_pending_message: false,
    });
    s
}

fn plan(s: &mut DomainState, from: &str, to: &str) -> Result<CommandOutcome, DomainError> {
    exec(s, Actor::System, Command::RecordBranchRefresh { pr_id: PUBLIC.into(), from_head: from.into(), to_head: to.into(), added: None })
}

fn state_of(s: &DomainState) -> Option<BranchRefreshState> {
    s.branch_refreshes.get(&PrId::from(PUBLIC)).map(|refresh| refresh.state)
}

fn delivered_head(s: &DomainState) -> String {
    let InteractionPayload::Delivery { targets, .. } = &s.interactions[&"final".into()].payload else { panic!("a delivery") };
    let [DeliveryTarget::PullRequest { head, .. }] = targets.as_slice() else { panic!("one pull request") };
    head.clone()
}

fn accepted_and_authorized(s: &DomainState) -> (bool, bool) {
    let InteractionPayload::Delivery { acceptance, .. } = &s.interactions[&"final".into()].payload else { panic!("a delivery") };
    (acceptance.as_ref().is_some_and(|acceptance| acceptance.valid), s.merge_authorizations[&"go".into()].valid)
}

// spec: branch-update.refresh-record/recorded-before-the-push
#[test]
fn an_update_is_recorded_as_planned_one_at_a_time() {
    let mut s = accepted();
    must(&mut s, Actor::System, Command::RecordBranchRefresh { pr_id: PUBLIC.into(), from_head: FIRST_HEAD.into(), to_head: PUSHED.into(), added: None });
    assert_eq!(state_of(&s), Some(BranchRefreshState::Planned));
    assert_eq!(plan(&mut s, FIRST_HEAD, OTHER).unwrap_err().code, "branch_refresh_live");
    assert_eq!((delivered_head(&s), accepted_and_authorized(&s), s.merge_authorizations[&"go".into()].head.as_str()), (FIRST_HEAD.to_owned(), (true, true), FIRST_HEAD));
}

// spec: branch-update.refresh-record/from-the-head-it-holds
#[test]
fn an_update_that_does_not_start_at_the_head_held_is_refused() {
    let mut s = accepted();
    assert_eq!(plan(&mut s, OTHER, PUSHED).unwrap_err().code, "stale_head");
    assert_eq!(state_of(&s), None);
}

// spec: branch-update.refresh-record/observed-head-moves-the-delivery
#[test]
fn the_planned_head_moves_the_delivery_and_the_authorization_to_it() {
    let mut s = accepted();
    plan(&mut s, FIRST_HEAD, PUSHED).unwrap();
    observe(&mut s, PUBLIC, PUSHED, PrState::Open);
    assert_eq!(state_of(&s), Some(BranchRefreshState::Pushed));
    assert_eq!(delivered_head(&s), PUSHED);
    assert_eq!(accepted_and_authorized(&s), (true, true));
    let authorization = &s.merge_authorizations[&"go".into()];
    assert_eq!((authorization.head.as_str(), s.pull_requests[&PrId::from(PUBLIC)].head.as_str()), (PUSHED, PUSHED));
}

// spec: branch-update.refresh-record/another-head-takes-them-away
#[test]
fn a_head_nobody_announced_takes_them_away_and_drops_the_update() {
    let mut s = accepted();
    plan(&mut s, FIRST_HEAD, PUSHED).unwrap();
    observe(&mut s, PUBLIC, UNRELATED, PrState::Open);
    assert_eq!(state_of(&s), Some(BranchRefreshState::Dropped));
    assert_eq!(accepted_and_authorized(&s), (false, false));
}

// spec: branch-update.refresh-record/unannounced-head-takes-them-away
#[test]
fn without_an_update_a_new_head_takes_them_away_as_before() {
    let mut s = accepted();
    observe(&mut s, PUBLIC, PUSHED, PrState::Open);
    assert_eq!(accepted_and_authorized(&s), (false, false));
    assert_eq!(state_of(&s), None);
}

// spec: branch-update.refresh-record/settled-only-after-the-push
#[test]
fn an_update_settles_only_once_pushed_and_drops_only_while_planned() {
    let mut s = accepted();
    plan(&mut s, FIRST_HEAD, PUSHED).unwrap();
    assert_eq!(exec(&mut s, Actor::System, Command::SettleBranchRefresh { pr_id: PUBLIC.into(), hand_back: None }).unwrap_err().code, "branch_refresh_state");
    observe(&mut s, PUBLIC, PUSHED, PrState::Open);
    assert_eq!(exec(&mut s, Actor::System, Command::DropBranchRefresh { pr_id: PUBLIC.into() }).unwrap_err().code, "branch_refresh_state");
    must(&mut s, Actor::System, Command::SettleBranchRefresh { pr_id: PUBLIC.into(), hand_back: None });
    assert_eq!(state_of(&s), Some(BranchRefreshState::Settled));
    plan(&mut s, PUSHED, OTHER).unwrap();
    assert_eq!(state_of(&s), Some(BranchRefreshState::Planned));
}

fn settle_handing_back(s: &mut DomainState, body: &str) -> Result<CommandOutcome, DomainError> {
    exec(s, Actor::System, Command::SettleBranchRefresh { pr_id: PUBLIC.into(), hand_back: Some(RefreshHandBack {
        presentation_id: "final".into(), body: body.into(), reason: "it was brought up to date with main, and billing/unit no longer holds".into(),
    }) })
}

/// The delivery's merge is held back at `head`: what was handed back there keeps it from merging.
fn held_at(s: &DomainState, head: &str) -> bool {
    s.authorized_merge_held(&s.interactions[&"final".into()], "u", &FeedbackTarget::PullRequest { pr_id: PUBLIC.into(), head: head.into() })
}

// spec: branch-update.refresh-record/settled-with-its-hand-back
#[test]
fn an_update_owing_something_settles_in_the_same_step_that_hands_the_delivery_back() {
    let mut s = accepted();
    plan(&mut s, FIRST_HEAD, PUSHED).unwrap();
    observe(&mut s, PUBLIC, PUSHED, PrState::Open);
    let before = s.revision;
    settle_handing_back(&mut s, "Validate billing/unit again").unwrap();
    assert_eq!(s.revision, before + 1, "one recorded step");
    assert_eq!(state_of(&s), Some(BranchRefreshState::Settled));
    let InteractionPayload::Delivery { feedback, .. } = &s.interactions[&"final".into()].payload else { panic!("a delivery") };
    let [handed] = feedback.as_slice() else { panic!("one hand-back: {feedback:?}") };
    assert_eq!((handed.body.as_str(), handed.instruction), ("Validate billing/unit again", Instruction::Conflicts));
    assert_eq!(handed.target, FeedbackTarget::Delivery, "the delivery holds pull request 17 alone, at the pushed head");
    assert_eq!(delivered_head(&s), PUSHED);
    assert_eq!(handed.merge_failure.as_ref().map(|failure| failure.number), Some(17));
    assert!(held_at(&s, PUSHED), "pull request 17 is no longer due to merge");
}

// spec: branch-update.refresh-record/refused-hand-back-settles-nothing
#[test]
fn a_refused_hand_back_leaves_the_update_pushed_and_the_delivery_due() {
    let mut s = accepted();
    plan(&mut s, FIRST_HEAD, PUSHED).unwrap();
    observe(&mut s, PUBLIC, PUSHED, PrState::Open);
    assert!(settle_handing_back(&mut s, "").is_err());
    assert_eq!(state_of(&s), Some(BranchRefreshState::Pushed));
    let InteractionPayload::Delivery { feedback, .. } = &s.interactions[&"final".into()].payload else { panic!("a delivery") };
    assert!(feedback.is_empty(), "{feedback:?}");
    assert!(!held_at(&s, PUSHED), "pull request 17 is still due to merge at the pushed head");
    assert_eq!((s.merge_authorizations[&"go".into()].head.as_str(), s.merge_authorizations[&"go".into()].valid), (PUSHED, true));
}

// spec: branch-update.refresh-record/dropped-leaves-the-delivery
#[test]
fn dropping_a_planned_update_leaves_the_delivery_as_it_was() {
    let mut s = accepted();
    plan(&mut s, FIRST_HEAD, PUSHED).unwrap();
    must(&mut s, Actor::System, Command::DropBranchRefresh { pr_id: PUBLIC.into() });
    assert_eq!(state_of(&s), Some(BranchRefreshState::Dropped));
    assert_eq!((delivered_head(&s), accepted_and_authorized(&s)), (FIRST_HEAD.to_owned(), (true, true)));
    assert_eq!(s.merge_authorizations[&"go".into()].head, FIRST_HEAD);
}

// spec: branch-update.refresh-record/closed-pull-request-ends-it
#[test]
fn a_pull_request_that_merges_ends_the_update_waiting_on_it() {
    let mut s = accepted();
    plan(&mut s, FIRST_HEAD, PUSHED).unwrap();
    observe(&mut s, PUBLIC, FIRST_HEAD, PrState::Merged);
    assert_eq!(state_of(&s), Some(BranchRefreshState::Dropped));
}

// spec: branch-update.refresh-record/closed-pull-request-ends-it
#[test]
fn a_pull_request_that_closes_at_the_pushed_head_ends_the_update_already_pushed() {
    let mut s = accepted();
    plan(&mut s, FIRST_HEAD, PUSHED).unwrap();
    observe(&mut s, PUBLIC, PUSHED, PrState::Open);
    assert_eq!(state_of(&s), Some(BranchRefreshState::Pushed));
    observe(&mut s, PUBLIC, PUSHED, PrState::Closed);
    assert_eq!(state_of(&s), Some(BranchRefreshState::Dropped));
}
