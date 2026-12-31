//! An accepted merge waits while its pull request is with its node, stands again when nothing
//! changed, and otherwise ends.
use super::*;
use crate::merge_lapse_tests::{PUSHED, accepted, feedback, observed};
use crate::several_prs_tests::{FIRST_HEAD, PUBLIC, exec, must, node, pr, result, user, user_writes};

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
    for meanwhile in [Some(asks_for_changes), Some(new_base), None] {
        let mut s = handed_back();
        let shown = format!("{meanwhile:?}");
        match meanwhile {
            Some((actor, command)) => must(&mut s, actor, command),
            None => user_writes(&mut s, "Also the title"),
        }
        deliver(&mut s, "again", FIRST_HEAD);
        assert!(!go(&s).stands(), "{shown}");
        assert!(!ReadIndex::build(&s).cards().is_empty(), "{shown}: a delivery card waits");
    }
}

// spec: merge-queue/Acceptance/merge
#[test]
fn a_merged_acceptance_is_final() {
    let mut s = handed_back();
    must(&mut s, Actor::System, Command::ObservePrState {
        pr_id: PUBLIC.into(), head: FIRST_HEAD.into(), base: "main".into(), state: PrState::Merged, merged_head: Some(FIRST_HEAD.into()),
    });
    assert_eq!(go(&s).state, AcceptanceState::Merged);
    let mut taken = go(&s).clone();
    taken.take_back(None);
    assert_eq!(taken.state, AcceptanceState::Merged);
}

// spec: merge-queue/standing-acceptance/a-restart-while-the-pull-request-is-with-its-node-keeps-the-acceptance
#[test]
fn a_state_read_again_keeps_the_acceptance() {
    let s = handed_back();
    let mut read: DomainState = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    deliver(&mut read, "again", FIRST_HEAD);
    assert!(read.merge_authorizations[&"go".into()].stands());
}

// spec: delivery-card/changed-since-accepted/the-agents-words-keep-their-limits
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
