//! A service restart is not the user's decision: the node it cut goes on in its session by itself.
use super::*;
use super::fixtures::*;

// spec: node-stall/no-carry-on-cards/service-restart-resumes [unit]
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

// spec: merged-delivery/merged-delivery/merged-delivery-has-a-way-out [unit]
#[cfg(not(feature = "real-hosts"))]
#[test]
fn a_node_cut_during_its_work_after_the_merge_is_retaken_when_the_orchestrator_settles_its_case() {
    let slice = Slice::new();
    let driver = slice.launch_working();
    let node = Actor::Agent { agent_id: driver.agent().clone() };
    slice.run(&node, "post-merge", Command::DeclarePostMergeWork { task_id: TASK.into(), reason: Some("Publish the release".into()), waits_for: vec![] });
    let targets = vec![DeliveryTarget::Text { text: "The notes".into() }];
    slice.run(&node, "deliver", Command::PresentResult {
        checklist: vec![], attachments: vec![], task_id: TASK.into(), interaction_id: "notes".into(), body: "Done".into(),
        targets: targets.clone(), is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the notes", &targets, true),
    });
    slice.run(&user(), "accept", Command::AcceptDelivery { presentation_id: "notes".into(), targets });
    drop(driver);
    let generation = lifecycle(&*slice.domain).generation();
    slice.run(&system(), "host-ended", Command::RecordHostEnded { task_id: TASK.into(), generation, resumes: false, ended_work: vec![], by_alondra: true, end: None });
    slice.domain.enable_sdk(slice.backend.clone());
    super::step_fixtures::instruct(&*slice.domain, "Go on with the release");
    assert!(slice.domain.sdk_owners().retakes.lock().unwrap().iter().any(|(task, _)| *task == TaskId::from(TASK)), "a host takes the session over");
    slice.domain.stop_sdk_owners();
}
