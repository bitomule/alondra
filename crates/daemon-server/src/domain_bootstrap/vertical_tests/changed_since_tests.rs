use super::*;
use crate::domain_api::changed_note_refusal;
use alondra_domain_model::{CardSpec, ChangedNote, Compared, Difference, SinceAccepted};

// spec: delivery-card/changed-since-accepted/a-changed-delivery-without-the-agent-s-words-is-refused
// spec: delivery-card/changed-since-accepted/who-needs-no-words
#[tokio::test]
async fn only_a_change_git_can_name_asks_for_the_agents_words() {
    let mut fixture = Fixture::start().await;
    fixture.registered_pr().await;
    let state = fixture.domain.state().unwrap();
    let pr = state.pull_requests.values().next().expect("the pull request just registered");
    let name = format!("{}#{}", pr.repository, pr.number);
    let card = |compared: Compared, notes: Vec<ChangedNote>| {
        let mut card = CardSpec::delivery("Review the result", &[], true);
        card.since_accepted = vec![SinceAccepted { pr_id: pr.id.clone(), accepted_head: "A".into(), head: "B".into(), compared, what: None }];
        card.changed_since_accepted = notes;
        card
    };
    let changed = Compared::Changed(Difference { files: vec!["src/refunds.rs".into()], specs: 0, conflicts: vec![] });

    let refusal = changed_note_refusal(&state, &card(changed.clone(), vec![])).unwrap();
    assert_eq!((refusal.code.as_str(), refusal.subject.as_deref()), ("changed_since_accepted_required", Some("changed_since_accepted")));
    for named in [name.as_str(), "at A", "src/refunds.rs"] {
        assert!(refusal.message.contains(named), "{named}: {}", refusal.message);
    }

    let said = vec![ChangedNote { pull_request: name.clone(), what: "Rounds down".into() }];
    assert!(changed_note_refusal(&state, &card(changed, said)).is_none());
    assert!(changed_note_refusal(&state, &card(Compared::Unreadable, vec![])).is_none());
    assert!(changed_note_refusal(&state, &card(Compared::Unchanged, vec![])).is_none());
    assert!(changed_note_refusal(&state, &CardSpec::delivery("Review the result", &[], true)).is_none());
    fixture.finish().await;
}
