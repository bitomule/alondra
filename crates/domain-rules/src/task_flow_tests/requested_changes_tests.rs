use super::*;

// spec: requested-changes/changes-requested/leaves-review [unit]
#[test]
fn requesting_changes_takes_the_task_out_of_review() {
    let mut s = delivered_for_review();
    assert_eq!(overview(&s), (TaskState::ForYourReview, Some("waiting_user".into())));
    let input = changes_requested(&mut s);
    runtime(&mut s, vec![RuntimeObservation::TurnStarted { turn: "turn-2".into(), input }]);
    assert_eq!(overview(&s), (TaskState::Running, Some("working".into())));
    assert_eq!(s.live_state(&"t".into()), Some(alondra_domain::LiveState::Working(alondra_domain::Worker::Turn)));
    assert_ne!(s.obligation_of(&"t".into()).map(|obligation| obligation.owed), Some(alondra_domain::Owed::User), "the review waits for nobody");
    assert_aggregate_rules(&s);
}

// spec: requested-changes/changes-requested/works-behind-its-own-command [unit]
#[test]
fn a_command_the_node_left_running_for_the_changes_keeps_the_task_working() {
    let mut s = delivered_for_review();
    let input = changes_requested(&mut s);
    runtime(&mut s, vec![
        RuntimeObservation::TurnStarted { turn: "turn-2".into(), input },
        RuntimeObservation::WorkStarted { turn: "turn-2".into(), work: "claude-task:bazel-test".into() },
    ]);
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-2".into(), failure: None, failed: None });
    assert_eq!(overview(&s), (TaskState::Running, Some("own_work".into())), "its turn ended and its command goes on");
    assert_eq!(s.live_state(&"t".into()), Some(alondra_domain::LiveState::Working(alondra_domain::Worker::OwnWork)));
    let obligation = s.obligation_of(&"t".into()).expect("a live task owes its next step");
    assert_eq!((obligation.party, obligation.owed), (alondra_domain::Party::Provider, alondra_domain::Owed::OwnWork));
    let read = alondra_domain_model::ReadIndex::build(&s);
    assert_eq!(read.task(&"t".into()).expect("a reading").situation, alondra_domain_model::Situation::Working(alondra_domain_model::Doing::OwnWork));
    assert_aggregate_rules(&s);
}

// spec: requested-changes/changes-requested/presents-again-returns-to-review [unit]
#[test]
fn presenting_again_puts_the_task_back_in_review_with_the_new_delivery() {
    let mut s = delivered_for_review();
    let input = changes_requested(&mut s);
    runtime(&mut s, vec![RuntimeObservation::TurnStarted { turn: "turn-2".into(), input }]);
    deliver(&mut s, "t", "a", "d2");
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-2".into(), failure: None, failed: None });
    assert_eq!(overview(&s).0, TaskState::ForYourReview);
    assert_eq!(s.tasks[&TaskId::from("t")].final_presentation, Some("d2".into()));
    assert_eq!(overview(&s).1, Some("waiting_user".into()));
    assert_aggregate_rules(&s);
}
