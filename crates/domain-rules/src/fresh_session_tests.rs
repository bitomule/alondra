//! A Claude session whose history is gone is replaced by a new one on the same account, and the
//! task keeps why.
use super::lifecycle_tests::{exec, must, task, user, world};
use super::*;
use alondra_core::claude_account::MissingHistory;

fn fresh(cause: MissingHistory) -> Command {
    Command::RecordFreshSession { task_id: "t".into(), cause: cause.into() }
}

#[test]
fn only_alondra_records_why_a_new_session_took_the_task_over() {
    let mut s = world();
    task(&mut s, "t", None);
    assert_eq!(exec(&mut s, user(), fresh(MissingHistory::TranscriptDeleted)).unwrap_err().code, "forbidden");
    assert_eq!(s.tasks[&TaskId::from("t")].fresh_session, None);
    must(&mut s, Actor::System, fresh(MissingHistory::ProfileNotShared));
    assert_eq!(s.tasks[&TaskId::from("t")].fresh_session, Some(MissingHistory::ProfileNotShared.into()), "the task says why its session was replaced");
    must(&mut s, Actor::System, fresh(MissingHistory::TranscriptDeleted));
    assert_eq!(s.tasks[&TaskId::from("t")].fresh_session, Some(MissingHistory::TranscriptDeleted.into()), "the last replacement says why");
}

#[test]
fn a_new_session_that_did_not_take_the_task_over_leaves_no_reason_behind() {
    let mut s = world();
    task(&mut s, "t", None);
    must(&mut s, Actor::System, fresh(MissingHistory::TranscriptDeleted));
    let selection = s.tasks[&TaskId::from("t")].selection.clone();
    must(&mut s, Actor::System, Command::AbortTaskSelection { task_id: "t".into(), selection, refused: None });
    assert_eq!(s.tasks[&TaskId::from("t")].fresh_session, None, "the task resumes its session, so it says no new one took over");
}

#[test]
fn a_cancelled_task_takes_no_new_session() {
    let mut s = world();
    task(&mut s, "t", None);
    must(&mut s, user(), Command::CancelTask { task_id: "t".into(), reason: None });
    assert!(exec(&mut s, Actor::System, fresh(MissingHistory::TranscriptDeleted)).is_err());
    assert_eq!(s.tasks[&TaskId::from("t")].fresh_session, None);
}

#[test]
fn a_task_stored_before_it_could_keep_why_still_loads() {
    let mut s = world();
    task(&mut s, "t", None);
    let mut stored = serde_json::to_value(&s.tasks[&TaskId::from("t")]).unwrap();
    assert!(stored.get("fresh_session").is_none(), "a task with no new session stores nothing of it");
    stored.as_object_mut().unwrap().remove("fresh_session");
    let loaded: Task = serde_json::from_value(stored).unwrap();
    assert_eq!(loaded.fresh_session, None);
    let reason = serde_json::to_value(MissingHistory::ProfileRecreated).unwrap();
    assert_eq!(reason, serde_json::json!("profile_recreated"));
}
