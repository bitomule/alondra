//! A service restart is not the user's decision: the node it cut goes on in its session by itself.
use super::*;
use super::fixtures::*;

// spec: task-flow/no-carry-on-cards/service-restart-resumes [unit]
// 2026-11-23, after `alondra update` to 0.3.68 restarted the service: a task whose node was
// working got «was interrupted when its session closed: tell it how to go on».
#[cfg(not(feature = "real-hosts"))]
#[test]
fn a_node_working_when_the_service_restarts_goes_on_in_its_session_without_a_card() {
    let slice = Slice::new();
    let mut driver = slice.launch_with("consume-and-hold");
    slice.until_working(&mut driver);
    let mut owner = Owner::spawn(driver);
    owner.stop().unwrap();
    let restarted = slice.restart();
    let mut next = slice.take_over(&restarted);
    for prefix in [SESSION_ENDED_PREFIX, HOST_LOST_PREFIX, STALLED_PREFIX] {
        assert!(open_card(&restarted, prefix).is_none(), "no card {prefix}: the task goes on by itself");
    }
    let read = restarted.read();
    let journal = &read.state().lifecycle_journal[&TaskId::from(TASK)];
    let resumed = journal.iter().rev().find_map(|record| match record {
        LifecycleRecord::HostEnded { resume: Some(_), text: Some(text), .. } => Some(text.clone()),
        _ => None,
    });
    assert!(resumed.as_deref().is_some_and(|text| text.starts_with("Your session was cut off when its host stopped, and Alondra resumed it.")), "{resumed:?}");
    drop(read);
    next.stop().unwrap();
}
