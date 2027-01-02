//! A merge the user accepted that is taken away from them before it is made says why.
use super::*;
use crate::several_prs_tests::{FIRST_HEAD, PUBLIC, at_work, must, node, pr, register, result, user, user_writes};

pub(crate) const PUSHED: &str = "2222222222222222222222222222222222222222";

fn authorize(s: &mut DomainState, id: &str) {
    must(s, user(), Command::AuthorizeMerge {
        authorization_id: id.into(), presentation_id: "final".into(), pr_id: PUBLIC.into(), expected_head: FIRST_HEAD.into(),
        method: MergeMethod::Squash, despite_pending_message: false,
    });
}

pub(crate) fn accepted() -> DomainState {
    let mut s = at_work();
    register(&mut s, "bitomule/alondra", 17, FIRST_HEAD);
    must(&mut s, node(), result("final", vec![pr(PUBLIC, FIRST_HEAD)], true));
    must(&mut s, user(), Command::AcceptDelivery { presentation_id: "final".into(), targets: vec![pr(PUBLIC, FIRST_HEAD)] });
    s.merge_authorizations.clear();
    authorize(&mut s, "go");
    s
}

pub(crate) fn observed(head: &str, base: &str) -> Command {
    Command::ObservePrState { pr_id: PUBLIC.into(), head: head.into(), base: base.into(), state: PrState::Open, merged_head: None }
}

pub(crate) fn feedback(instruction: Instruction, merge_failure: Option<MergeFailure>) -> Command {
    Command::SubmitFeedback { attachments: vec![], presentation_id: "final".into(), targets: vec![pr(PUBLIC, FIRST_HEAD)],
        body: "Look again".into(), instruction, merge_failure }
}

fn blocking_question() -> Command {
    Command::AskQuestion { attachments: vec![], interaction_id: "q".into(), scope: Scope::Task { task_id: "t".into() }, recipient: Recipient::User,
        body: "Ship?".into(), blocking: true, options: vec![QuestionOption { id: "yes".into(), label: "Yes".into(), description: None }],
        card: CardSpec::derived(CardKind::Provide, "Answer the question") }
}

fn go_ahead(s: &DomainState) -> (bool, Option<MergeLapse>) {
    let authorization = &s.merge_authorizations[&"go".into()];
    (authorization.stands(), authorization.lapse().cloned())
}

// spec: merge-queue/lapsed-merge/a-go-ahead-that-is-taken-away-keeps-why
#[test]
fn a_go_ahead_something_else_takes_away_keeps_why() {
    let checks_failed = MergeFailure { number: 17, reason: "its checks failed".into() };
    for (actor, command, why) in [
        (Actor::System, feedback(Instruction::Conflicts, Some(checks_failed)), MergeLapse::HandedBack { reason: "its checks failed".into() }),
        (Actor::System, observed(PUSHED, "main"), MergeLapse::NewCommits),
    ] {
        let mut s = accepted();
        assert_eq!(go_ahead(&s), (true, None));
        must(&mut s, actor, command);
        assert_eq!(go_ahead(&s), (false, Some(why.clone())));
        assert_eq!(s.lapsed_merge(&PUBLIC.into()), Some(&why));
    }
    let mut answered = accepted();
    user_writes(&mut answered, "Also the title");
    must(&mut answered, node(), result("again", vec![pr(PUBLIC, FIRST_HEAD)], true));
    assert_eq!(go_ahead(&answered), (false, Some(MergeLapse::DeliveredAgain)));
    let mut shared = at_work();
    register(&mut shared, "bitomule/alondra", 17, FIRST_HEAD);
    register(&mut shared, "bitomule/alondra", 18, PUSHED);
    must(&mut shared, node(), result("final", vec![pr(PUBLIC, FIRST_HEAD), pr("github.com/bitomule/alondra#18", PUSHED)], true));
    authorize(&mut shared, "go");
    must(&mut shared, node(), blocking_question());
    assert_eq!(go_ahead(&shared), (false, Some(MergeLapse::BackToWork)), "the user had not decided the other pull request");

    let mut staged = accepted();
    staged.tasks.get_mut(&"t".into()).unwrap().stages.staged = true;
    must(&mut staged, Actor::System, observed(FIRST_HEAD, "release"));
    assert_eq!(go_ahead(&staged), (false, Some(MergeLapse::NewBase)));
}

// spec: merge-queue/lapsed-merge/a-go-ahead-that-is-taken-away-keeps-why
#[test]
fn a_go_ahead_the_user_gives_again_keeps_no_reason_for_the_first() {
    let mut again = accepted();
    authorize(&mut again, "go-again");
    assert_eq!(go_ahead(&again), (false, None));
    assert_eq!(again.lapsed_merge(&PUBLIC.into()), None);
}

// spec: merge-queue/lapsed-merge/a-go-ahead-the-user-takes-back-or-whose-pull-request-merged-keeps-no-reason
#[test]
fn a_go_ahead_the_user_takes_back_or_whose_pull_request_merged_keeps_no_reason() {
    let mut taken_back = accepted();
    must(&mut taken_back, user(), feedback(Instruction::Changes, None));
    assert_eq!(go_ahead(&taken_back), (false, None));
    assert_eq!(taken_back.lapsed_merge(&PUBLIC.into()), None);

    let mut merged = accepted();
    must(&mut merged, Actor::System, Command::ObservePrState { pr_id: PUBLIC.into(), head: FIRST_HEAD.into(), base: "main".into(), state: PrState::Merged, merged_head: Some(FIRST_HEAD.into()) });
    assert_eq!(go_ahead(&merged).1, None);
    assert_eq!(merged.lapsed_merge(&PUBLIC.into()), None);
}
