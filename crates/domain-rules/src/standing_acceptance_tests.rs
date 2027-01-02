//! An accepted merge waits while its pull request is with its node, stands again when nothing
//! changed, and otherwise ends.
use super::*;
use crate::merge_lapse_tests::{PUSHED, accepted, feedback, observed};
use crate::several_prs_tests::{FIRST_HEAD, PUBLIC, at_work, exec, must, node, pr, register, result, user, user_writes};

fn hand_back() -> Command {
    feedback(Instruction::Conflicts, Some(MergeFailure { number: 17, reason: "its checks failed".into() }))
}

fn deliver(s: &mut DomainState, id: &str, head: &str) {
    must(s, node(), result(id, vec![pr(PUBLIC, head)], true));
}

fn go(s: &DomainState) -> &MergeAuthorization {
    &s.merge_authorizations[&"go".into()]
}

fn handed_back() -> DomainState {
    let mut s = accepted();
    must(&mut s, Actor::System, hand_back());
    assert!(matches!(go(&s).state, AcceptanceState::Returned { .. }));
    s
}

fn card_says_what_changed(s: &DomainState, id: &str) -> bool {
    !s.interactions[&id.into()].card.since_accepted.is_empty()
}

// spec: merge-queue/Acceptance/hand-back
// spec: merge-queue/Acceptance/deliver-unchanged
// spec: merge-queue/standing-acceptance/the-reason-of-the-return-does-not-matter-when-nothing-changed
#[test]
fn a_pull_request_delivered_again_unchanged_after_a_hand_back_merges_without_a_card() {
    let mut s = handed_back();
    deliver(&mut s, "again", FIRST_HEAD);
    assert!(go(&s).stands());
    assert_eq!(go(&s).presentation_id, "again".into());
    assert!(ReadIndex::build(&s).cards().is_empty(), "no card waits for the user");
    assert!(!card_says_what_changed(&s, "again"));
}

// spec: merge-queue/standing-acceptance/delivering-again-while-the-merge-waits-its-turn-keeps-the-acceptance
#[test]
fn delivering_again_while_the_merge_waits_keeps_it() {
    let mut s = accepted();
    deliver(&mut s, "again", FIRST_HEAD);
    assert!(go(&s).stands());
    assert_eq!(go(&s).presentation_id, "again".into());
    assert!(ReadIndex::build(&s).cards().is_empty(), "no card waits for the user");
}

// spec: merge-queue/standing-acceptance/the-reason-of-the-return-does-not-matter-when-nothing-changed
#[test]
fn every_reason_of_a_return_leaves_the_acceptance_waiting() {
    for reason in ["a test failed after its branch was brought up to date", "its checks failed on GitHub",
        "it could not be brought up to date with \"main\" after 6 tries"] {
        let mut s = accepted();
        must(&mut s, Actor::System, feedback(Instruction::Conflicts, Some(MergeFailure { number: 17, reason: reason.into() })));
        assert!(matches!(go(&s).state, AcceptanceState::Returned { .. }), "{reason}");
        deliver(&mut s, "again", FIRST_HEAD);
        assert!(go(&s).stands(), "{reason}");
        assert!(ReadIndex::build(&s).cards().is_empty(), "{reason}: no card waits for the user");
    }
}

// spec: merge-queue/Acceptance/hand-back
// spec: merge-queue/Acceptance/deliver-unchanged
#[test]
fn a_dependency_added_to_an_accepted_delivery_leaves_the_acceptance_waiting() {
    let mut s = accepted();
    let task = go(&s).task_id.clone();
    must(&mut s, Actor::Orchestrator { generation: 0 }, Command::SetDependencies {
        task_id: task, dependencies: Default::default(), stack: None, reason: None,
    });
    assert_eq!(go(&s).state, AcceptanceState::Returned { lapse: MergeLapse::BackToWork });
    deliver(&mut s, "again", FIRST_HEAD);
    assert!(go(&s).stands());
    assert!(ReadIndex::build(&s).cards().is_empty(), "no card waits for the user");
}

/// The node delivers at `PUSHED` what git compared with the accepted head.
fn deliver_compared(s: &mut DomainState, compared: Compared) {
    let mut command = result("changed", vec![pr(PUBLIC, PUSHED)], true);
    if let Command::PresentResult { card, .. } = &mut command {
        card.since_accepted = vec![SinceAccepted { pr_id: PUBLIC.into(), accepted_head: FIRST_HEAD.into(), head: PUSHED.into(), compared, what: None }];
    }
    must(s, node(), command);
}

// spec: merge-queue/Acceptance/deliver-changed
#[test]
fn a_change_git_names_ends_the_acceptance_that_stands_or_waits() {
    let changed = Compared::Changed(Difference { files: vec!["src/refunds.rs".into()], specs: 0, conflicts: vec![] });
    for handed in [false, true] {
        let mut s = if handed { handed_back() } else { accepted() };
        if handed {
            must(&mut s, Actor::System, observed(PUSHED, "main"));
        } else {
            s.pull_requests.get_mut(&PUBLIC.into()).unwrap().head = PUSHED.into();
            assert!(go(&s).stands());
        }
        deliver_compared(&mut s, changed.clone());
        assert!(matches!(go(&s).state, AcceptanceState::Ended { changed: true, .. }), "handed back: {handed}");
        assert_eq!(s.interactions[&"changed".into()].card.since_accepted[0].compared, changed);
        assert!(!ReadIndex::build(&s).cards().is_empty(), "handed back: {handed}: a card waits");
    }
}

// spec: merge-queue/Acceptance/push
// spec: merge-queue/Acceptance/deliver-changed
// spec: merge-queue/standing-acceptance/a-comparison-that-cannot-be-read-shows-the-card
#[test]
fn a_head_that_cannot_be_compared_ends_the_acceptance_and_shows_a_card() {
    let mut s = accepted();
    must(&mut s, Actor::System, observed(PUSHED, "main"));
    assert_eq!(go(&s).state, AcceptanceState::Returned { lapse: MergeLapse::NewCommits });
    deliver(&mut s, "again", PUSHED);
    assert_eq!(go(&s).state, AcceptanceState::Ended { lapse: Some(MergeLapse::NewCommits), changed: true });
    assert!(card_says_what_changed(&s, "again"));
    assert!(!ReadIndex::build(&s).cards().is_empty());

    deliver(&mut s, "once-more", PUSHED);
    assert!(!go(&s).stands(), "what ended does not come back by itself");
    assert!(card_says_what_changed(&s, "once-more"), "the next card still says what changed");
}

// spec: merge-queue/Acceptance/take-back
// spec: merge-queue/standing-acceptance/what-the-user-or-its-base-changes-meanwhile-ends-the-acceptance
#[test]
fn what_the_user_or_the_base_changes_meanwhile_ends_the_acceptance() {
    let asks_for_changes = (user(), feedback(Instruction::Changes, None));
    let new_base = (Actor::System, observed(FIRST_HEAD, "release"));
    for (actor, command) in [asks_for_changes.clone(), new_base.clone()] {
        let mut s = accepted();
        must(&mut s, actor, command);
        assert!(matches!(go(&s).state, AcceptanceState::Ended { .. }), "{:?}", go(&s).state);
        deliver(&mut s, "again", FIRST_HEAD);
        assert!(!go(&s).stands());
        assert!(!ReadIndex::build(&s).cards().is_empty(), "a delivery card waits");
    }
    let mut waiting = accepted();
    must(&mut waiting, user(), Command::AuthorizeMerge {
        authorization_id: "go-again".into(), presentation_id: "final".into(), pr_id: PUBLIC.into(), expected_head: FIRST_HEAD.into(),
        method: MergeMethod::Squash, despite_pending_message: false,
    });
    let mut returned = handed_back();
    let card = delivered_by_alondra(&mut returned, FIRST_HEAD);
    must(&mut returned, user(), Command::AcceptDelivery { presentation_id: card, targets: vec![pr(PUBLIC, FIRST_HEAD)] });
    for s in [waiting, returned] {
        assert!(matches!(go(&s).state, AcceptanceState::Ended { changed: false, .. }), "{:?}", go(&s).state);
        assert!(s.accepted_merge(&PUBLIC.into()).is_some_and(|again| again.id != go(&s).id && again.stands()));
    }
    for meanwhile in [Some(asks_for_changes), Some(new_base), None] {
        let mut s = handed_back();
        let shown = format!("{meanwhile:?}");
        match meanwhile {
            Some((actor, command)) => must(&mut s, actor, command),
            None => user_writes(&mut s, "Also the title"),
        }
        assert!(matches!(go(&s).state, AcceptanceState::Ended { changed: false, .. }), "{shown}: {:?}", go(&s).state);
        deliver(&mut s, "again", FIRST_HEAD);
        assert!(!go(&s).stands(), "{shown}");
        assert!(!ReadIndex::build(&s).cards().is_empty(), "{shown}: a delivery card waits");
    }
}

// spec: merge-queue/Acceptance/merge
#[test]
fn a_merged_acceptance_is_final() {
    for mut s in [accepted(), handed_back()] {
        must(&mut s, Actor::System, Command::ObservePrState {
            pr_id: PUBLIC.into(), head: FIRST_HEAD.into(), base: "main".into(), state: PrState::Merged, merged_head: Some(FIRST_HEAD.into()),
        });
        assert_eq!(go(&s).state, AcceptanceState::Merged);
        let mut taken = go(&s).clone();
        taken.take_back(None);
        assert_eq!(taken.state, AcceptanceState::Merged);
    }
}

// spec: merge-queue/standing-acceptance/a-restart-while-the-pull-request-is-with-its-node-keeps-the-acceptance
#[test]
fn a_state_read_again_keeps_the_acceptance() {
    let s = handed_back();
    let mut read: DomainState = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    deliver(&mut read, "again", FIRST_HEAD);
    assert!(read.merge_authorizations[&"go".into()].stands());
}

/// Alondra delivers the open pull request of an agent that stopped, and its card.
fn delivered_by_alondra(s: &mut DomainState, head: &str) -> InteractionId {
    s.tasks.get_mut(&"t".into()).unwrap().open_pr = Some(OpenPrPending::Deliver { result: None, unvalidated: true });
    let status = OpenPrStatus { state: PrState::Open, head: head.into(), base: "main".into(), mergeable: PrMergeable::Computing, checks: PrChecks::None };
    must(s, Actor::System, Command::SettleOpenPr { task_id: "t".into(), status });
    s.interactions.keys().find(|id| id.0.starts_with("open-pr-")).expect("Alondra delivered it").clone()
}

// spec: delivery-card/changed-since-accepted/who-needs-no-words
#[test]
fn alondra_delivers_a_changed_pull_request_for_a_stopped_agent_without_words() {
    let mut s = handed_back();
    must(&mut s, Actor::System, observed(PUSHED, "main"));
    delivered_by_alondra(&mut s, PUSHED);
    assert!(!go(&s).stands());
}

// spec: delivery-card/changed-since-accepted/the-agent-s-words-keep-their-limits
#[test]
fn the_agents_words_keep_their_limits() {
    let note = |pull_request: &str, what: &str| ChangedNote { pull_request: pull_request.into(), what: what.into() };
    for (entry, field) in [
        (note("bitomule/alondra#17", " "), "changed_since_accepted[0].what"),
        (note("bitomule/alondra#17", &"a".repeat(CHANGED_NOTE_MAX + 1)), "changed_since_accepted[0].what"),
        (note("bitomule/alondra#17", "one\ntwo"), "changed_since_accepted[0].what"),
        (note("bitomule/alondra#99", "Fine"), "changed_since_accepted[0].pull_request"),
    ] {
        let mut s = handed_back();
        let mut command = result("again", vec![pr(PUBLIC, FIRST_HEAD)], true);
        if let Command::PresentResult { card, .. } = &mut command {
            card.changed_since_accepted = vec![entry];
        }
        let error = exec(&mut s, node(), command).unwrap_err();
        assert_eq!((error.code.as_str(), error.subject.as_deref()), ("changed_since_accepted_invalid", Some(field)));
        assert!(!s.interactions.contains_key(&"again".into()));
    }
}

const STOREFRONT: &str = "github.com/acme/storefront#6";
const STOREFRONT_HEAD: &str = "6666666666666666666666666666666666666666";

fn both() -> Vec<DeliveryTarget> {
    vec![pr(PUBLIC, FIRST_HEAD), pr(STOREFRONT, STOREFRONT_HEAD)]
}

/// Both pull requests delivered together, those in `accepted` accepted in that order, and the first handed back.
fn two_delivered(accepted: &[(&str, &str, &str)]) -> DomainState {
    let mut s = at_work();
    register(&mut s, "bitomule/alondra", 17, FIRST_HEAD);
    register(&mut s, "acme/storefront", 6, STOREFRONT_HEAD);
    must(&mut s, node(), result("final", both(), true));
    for (id, pr_id, head) in accepted {
        must(&mut s, user(), Command::AuthorizeMerge {
            authorization_id: (*id).into(), presentation_id: "final".into(), pr_id: (*pr_id).into(), expected_head: (*head).into(),
            method: MergeMethod::Squash, despite_pending_message: false,
        });
    }
    must(&mut s, Actor::System, Command::SubmitFeedback { attachments: vec![], presentation_id: "final".into(), targets: vec![pr(PUBLIC, FIRST_HEAD)],
        body: "Look again".into(), instruction: Instruction::Conflicts, merge_failure: Some(MergeFailure { number: 17, reason: "its checks failed".into() }) });
    must(&mut s, node(), result("again", both(), true));
    s
}

// spec: merge-queue/standing-acceptance/each-pull-request-of-a-delivery-keeps-its-own-acceptance
#[test]
fn each_pull_request_of_a_delivery_keeps_its_own_acceptance() {
    let s = two_delivered(&[("go", PUBLIC, FIRST_HEAD)]);
    assert!(go(&s).stands());
    assert!(!card_says_what_changed(&s, "again"));
    let waiting: Vec<_> = ReadIndex::build(&s).cards().into_iter().map(|item| {
        let InboxSubject::Interaction { pr_id, .. } = &item.subject;
        pr_id.clone()
    }).collect();
    assert_eq!(waiting, [Some(STOREFRONT.into())]);
}

// spec: merge-queue/standing-acceptance/an-acceptance-that-stands-again-keeps-its-place-in-the-queue
#[test]
fn an_acceptance_that_stands_again_keeps_its_place_in_the_queue() {
    let s = two_delivered(&[("go", PUBLIC, FIRST_HEAD), ("go-later", STOREFRONT, STOREFRONT_HEAD)]);
    let later = &s.merge_authorizations[&"go-later".into()];
    assert!(go(&s).stands() && later.stands());
    assert!(go(&s).at_revision < later.at_revision, "the queue merges in the order of the revision of each acceptance");
}
