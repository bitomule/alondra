// implements: task-flow
//! The pauses' tests (`engine-admission`'s `pauses`) that run nodes through the SDK.
use alondra_engine_kernel_api::sdk_backend::SdkOf as _;
use crate::domain_runtime::DomainRuntime;
use alondra_domain_model::{DomainState, TaskState};
use alondra_core::Millis;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use crate::sdk_owner::SdkOwners as _;
use crate::live::LiveOf as _;
use alondra_engine_admission::pauses::*;
use alondra_engine_admission::AdmissionOf as _;
use crate::admission::{Hold, Key, Limit, SPACING, Tuning, Waiting};
use crate::machine_state::NoRoom;
use crate::node_push::testing::Node;
use crate::node_reports::{Envelope, Report};
use alondra_core::{Machine, MemoryCompressor, MemoryPressure};
use alondra_domain_model::{API_RETRIES, Actor, AgentId, ApiRetry, Command, CommandEnvelope, NodePhase, OUTAGE_PROBE, PROTOCOL_VERSION, Pause, PauseReason, TaskId, TaskPriority};
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::sync::Arc;

use crate::engine_fixtures::sdk_node_fixture::*;
#[cfg(not(feature = "real-hosts"))]
const SAMPLE: Millis = 10_000;



#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_paused_sdk_node_receives_nothing_until_it_is_resumed_and_then_gets_the_resume_text_and_what_it_was_told() {
    super::wired();
    let mut node = SdkNode::working();
    node.pause();
    crate::domain_messages::tell_sdk_node(&*node.domain, &SDK_TASK.into(), crate::node_push::ALONDRA, "Use the short changelog format", "tell-while-paused", false).unwrap();
    node.step();
    assert_eq!(node.dispatched_inputs(), 0, "the owner hands nothing to the host while the node is paused");
    assert_eq!(node.pending_inputs(), 2, "the resume text and what it was told wait for the end of the pause");
    assert_eq!(node.prompts(), ["consume-and-hold"]);

    assert!(node.domain.admission().resume_now(&*node.domain, &node.agent(), alondra_core::now_millis()));
    node.gate_look().await;
    node.until_told("Use the short changelog format");
    let resumed = node.prompts().iter().filter(|prompt| prompt.contains("resumed you")).count();
    assert_eq!(resumed, 1, "{:?}", node.prompts());
    assert!(node.domain.admission().paused(&*node.domain, &node.agent()).is_none());
    assert_eq!(node.domain.state().unwrap().node_pause(&AgentId(node.agent())), None);
}

#[cfg(not(feature = "real-hosts"))]
/// The orchestrator's message to a node the user paused is kept for it, not refused: nothing about
/// it is for the user, and the node reads it once resumed.
#[tokio::test]
async fn the_orchestrators_message_to_a_paused_node_waits_for_its_resume_and_asks_the_user_nothing() {
    super::wired();
    let mut node = SdkNode::working();
    node.pause();
    let cards = node.domain.state().unwrap().interactions.len();
    let orchestrator = Actor::Orchestrator { generation: node.domain.state().unwrap().orchestrator_generation };
    let body: crate::domain_orchestrator_tools::SendBody = serde_json::from_value(serde_json::json!({
        "node": node.agent(), "text": "Say that a commit's author email is not private", "task": SDK_TASK,
    })).unwrap();
    let sent = crate::domain_orchestrator_tools::send(&*node.domain, &node.home, &orchestrator, body).await.unwrap();
    assert_eq!(sent["reaches"], "pause");
    node.step();
    assert_eq!(node.dispatched_inputs(), 0, "the message does not wake the paused node");
    assert_eq!(node.domain.state().unwrap().interactions.len(), cards, "no card asks the user about it");

    assert!(node.domain.admission().resume_now(&*node.domain, &node.agent(), alondra_core::now_millis()));
    node.gate_look().await;
    node.until_told("Say that a commit's author email is not private");
}



#[cfg(not(feature = "real-hosts"))]
/// The user paused the node and its host died with no owner left to replace it, as when a daemon's
/// start puts a host the pause's interrupt then closes. Resuming it launches a host that resumes the
/// same native session, and what the node goes on with reaches it.
#[tokio::test(flavor = "multi_thread")]
async fn resuming_a_paused_sdk_node_whose_host_died_resumes_its_session_in_a_new_host() {
    super::wired();
    let mut node = SdkNode::working();
    let session = node.starts()[0]["session"].as_str().unwrap().to_owned();
    node.pause();
    node.lose_host();

    let mut changed = node.domain.subscribe();
    assert!(node.domain.admission().resume_now(&*node.domain, &node.agent(), alondra_core::now_millis()));
    node.gate_look().await;
    node.domain.join_retakes();
    assert!(node.domain.owns_sdk_host(&AgentId(node.agent())), "a new host took the task over");
    let told = || node.prompts().iter().any(|prompt| prompt.contains("resumed you"));
    changed.wait_for(|_| told()).await.unwrap();
    node.domain.stop_sdk_owners();
    let starts = node.starts();
    assert_eq!(starts.last().unwrap()["resume"].as_str(), Some(session.as_str()), "the same session is resumed: {starts:?}");
    assert!(node.host_lost_card().is_none());
}

#[cfg(not(feature = "real-hosts"))]
/// While the node is paused, a host that could not be replaced puts no card the pause would refuse.
/// Its resume tries again; when no host can start, the task gets the card to try again or cancel.
#[tokio::test(flavor = "multi_thread")]
async fn resuming_a_paused_sdk_node_no_host_can_take_over_gives_its_task_a_card_to_try_again() {
    super::wired();
    let mut node = SdkNode::working();
    node.pause();
    node.lose_host();
    crate::sdk_owner::lost(&*node.domain, &SDK_TASK.into(), "its new host stopped before it could take the task's next message");
    assert!(node.host_lost_card().is_none(), "the pause holds the task: the card waits for its resume");

    use std::os::unix::fs::PermissionsExt;
    let state_root = node.domain.sdk().unwrap().0.state_root.clone();
    let refuse = |refused: bool| std::fs::set_permissions(&state_root, std::fs::Permissions::from_mode(if refused { 0o500 } else { 0o700 })).unwrap();
    refuse(true);
    assert!(node.domain.admission().resume_now(&*node.domain, &node.agent(), alondra_core::now_millis()));
    node.gate_look().await;
    node.domain.join_retakes();
    refuse(false);
    let card = node.host_lost_card().expect("the task has a card to try again");
    let alondra_domain_model::InteractionPayload::Question { options, .. } = &card.payload else { panic!("{card:?}") };
    assert!(options.iter().any(|option| option.id == alondra_domain_model::RETAKE), "{options:?}");
    assert_eq!(node.domain.state().unwrap().tasks[&TaskId::from(SDK_TASK)].state, alondra_domain_model::TaskState::NeedsYou);
}

#[cfg(not(feature = "real-hosts"))]
/// 4 Nov, t-oss-9-export: the disk fell under its floor while the node built, and the gate held its
/// next turn. The turn it ran ended with nothing told; once the disk had room the gate ended the
/// pause with nothing new, the lifecycle refused that every minute, and the node never came back.
/// Now its pause ends by telling it to carry on.
#[tokio::test]
async fn a_disk_hold_the_node_rested_through_ends_once_there_is_room_by_telling_it_to_carry_on() {
    super::wired();
    const GB: u64 = 1_000_000_000;
    let mut node = SdkNode::working();
    let domain = Arc::clone(&node.domain);
    domain.admission().tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(6)) });
    assert!(domain.admission().hold_back(&*domain, &node.agent(), Reason::Disk, alondra_core::now_millis()));
    interrupt_sdk_node(&*domain, &node.agent());
    node.step_until(SdkNode::turn_ended);
    assert_eq!(node.lifecycle().activity(), alondra_domain::ActivityView::Resting);
    assert_eq!(node.pending_inputs(), 0, "nothing waits for it");

    domain.machine_watch().measure_disk(alondra_engine_ports::disk::Space { free: 60 * GB, purgeable: 0, total: 500 * GB });
    node.gate_look().await;
    assert!(domain.admission().paused(&*domain, &node.agent()).is_none(), "the pause ended");
    assert_eq!(node.pending_inputs(), 1, "recovery queues the carry-on instruction before the owner runs");
    node.until_told("there is room again: run again what was cut");
    assert!(domain.read().index().waiting().is_empty(), "nobody is asked anything");
}

#[cfg(not(feature = "real-hosts"))]
/// 5 Nov, t-env-allowlist-nodes: the user sent its delivery back and the node worked on it when the
/// disk fell under its floor. Its host died, a new one took the same session, and once the disk had
/// room the gate ended the pause with nothing to go on with: the task read as running for 2 h 40 min
/// with no turn and no wait. The end of the pause now tells the session to go on.
#[tokio::test(flavor = "multi_thread")]
async fn a_host_that_dies_under_a_disk_hold_of_a_delivery_sent_back_goes_on_once_there_is_room() {
    super::wired();
    const GB: u64 = 1_000_000_000;
    let mut node = SdkNode::working();
    let session = node.starts()[0]["session"].as_str().unwrap().to_owned();
    let domain = Arc::clone(&node.domain);
    domain.admission().tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(6)) });
    node.deliver();
    node.get_it_back();
    assert!(domain.admission().hold_back(&*domain, &node.agent(), Reason::Disk, alondra_core::now_millis()));

    node.lose_host();
    crate::sdk_owner::retake(&*domain, SDK_TASK.into());
    domain.join_retakes();
    assert!(domain.owns_sdk_host(&AgentId(node.agent())), "a new host took the task over");
    assert_eq!(node.lifecycle().activity(), alondra_domain::ActivityView::Resting);
    assert_eq!(node.pending_inputs(), 0, "nothing waits for it while the disk has no room");

    domain.machine_watch().measure_disk(alondra_engine_ports::disk::Space { free: 60 * GB, purgeable: 0, total: 500 * GB });
    let mut changed = domain.subscribe();
    node.gate_look().await;
    assert!(domain.admission().paused(&*domain, &node.agent()).is_none(), "the pause ended");
    let told = || node.prompts().iter().any(|prompt| prompt.contains("there is room again: run again what was cut"));
    tokio::time::timeout(std::time::Duration::from_secs(60), changed.wait_for(|_| told())).await.expect("nothing told the session to go on").unwrap();
    domain.stop_sdk_owners();
    assert_eq!(node.starts().last().unwrap()["resume"].as_str(), Some(session.as_str()), "the same session goes on");
    assert!(domain.read().index().waiting().is_empty(), "nobody is asked anything: {:?}", domain.read().index().waiting());
}

#[cfg(not(feature = "real-hosts"))]
/// A host stopped on purpose right after its node's turn on what the user sent back leaves the
/// next start owed by Alondra at once: no clock decides it.
#[tokio::test(flavor = "multi_thread")]
async fn a_host_stopped_on_purpose_while_the_node_worked_on_a_delivery_sent_back_owes_its_start_at_once() {
    super::wired();
    let mut node = SdkNode::working();
    let domain = Arc::clone(&node.domain);
    domain.admission().tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(6)) });
    node.deliver();
    node.get_it_back();
    node.tell(SDK_TASK, "Pass the MCP variables too");
    node.step_until(SdkNode::turn_ended);
    assert!(node.domain.read().state().lifecycle_journal[&alondra_domain_model::TaskId::from(SDK_TASK)].iter()
        .any(|record| matches!(record, alondra_domain_model::LifecycleRecord::InputConsumed { .. })), "the node took what the user sent back");

    node.lose_host();
    let generation = node.lifecycle().execution().unwrap().generation();
    run(&domain, Actor::System, Command::RecordHostEnded { task_id: SDK_TASK.into(), generation, resumes: false, ended_work: vec![], by_alondra: true });
    assert_eq!(node.pending_inputs(), 1, "what the node goes on with waits for it");
    assert_eq!(node.lifecycle().obligation().map(|obligation| obligation.party), Some(alondra_domain::Party::Alondra), "Alondra owes the start");

    node.gate_look().await;
    domain.join_retakes();
    assert!(domain.owns_sdk_host(&AgentId(node.agent())), "a host took the task over");
    domain.stop_sdk_owners();
}

#[cfg(not(feature = "real-hosts"))]
/// An intentional interruption is never woken automatically by the gate, however long it waits.
#[tokio::test]
async fn an_interrupted_task_waits_for_instruction_instead_of_being_woken_by_the_gate() {
    super::wired();
    const LONG_WAIT: i64 = 5 * 60_000;
    let mut node = SdkNode::working();
    let domain = Arc::clone(&node.domain);
    domain.admission().tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(6)) });
    node.deliver();
    interrupt_sdk_node(&*domain, &node.agent());
    node.step_until(SdkNode::turn_ended);
    node.get_it_back();
    assert_eq!(node.lifecycle().awaits(), Some(&alondra_domain::Await::Instruction));

    let now = alondra_core::now_millis();
    let look = |at| crate::admission::pass_at(&*domain, &node.home, at);
    look(now).await.unwrap();
    look(now + LONG_WAIT - 1).await.unwrap();
    assert_eq!(node.pending_inputs(), 0, "not yet");

    domain.admission().tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(0)) });
    look(now + LONG_WAIT).await.unwrap();
    assert_eq!(node.pending_inputs(), 0, "the Mac has no slot");

    domain.admission().tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(6)) });
    look(now + LONG_WAIT + 1).await.unwrap();
    assert_eq!(node.pending_inputs(), 0, "capacity recovery does not undo an intentional interruption");
    run(&domain, Actor::System, Command::TellNode { task_id: SDK_TASK.into(), text: "Continue the release notes".into(), from_user: true, answers: None });
    assert_eq!(node.pending_inputs(), 1);
    node.until_told("Continue the release notes");
    assert!(domain.read().index().waiting().is_empty(), "nobody is asked anything: {:?}", domain.read().index().waiting());
}

#[cfg(not(feature = "real-hosts"))]
/// 5 November, 20:54: ten nodes the disk held, six of them still in the turn they ran, and 19 GB free
/// in the container. Those turns reserved 3 GB each, so nothing came back, not even before a new
/// High task. A held node reserves nothing: they come back one by one, first, while their builds fit.
#[tokio::test]
async fn ten_nodes_the_disk_held_come_back_one_by_one_on_19_gb_free_before_a_new_high_task() {
    super::wired();
    const GB: u64 = 1_000_000_000;
    let node = SdkNode::working();
    let domain = Arc::clone(&node.domain);
    let gate = &domain.admission();
    gate.tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(12)) });
    let watch = &domain.machine_watch();
    watch.seed_peaks("app", &[3 * GB; 3]);
    let tasks: Vec<String> = (2..=10).map(|index| format!("t-sdk-{index}")).collect();
    let mut drivers: Vec<(String, crate::sdk_owner::Driver)> = tasks.iter().map(|task| (task.clone(), node.beside(task))).collect();
    let sessions: Vec<String> = std::iter::once(node.agent()).chain(drivers.iter().map(|(_, driver)| driver.agent().0.clone())).collect();
    let now = alondra_core::now_millis();
    for session in &sessions {
        assert!(gate.hold_back(&*domain, session, Reason::Disk, now));
    }
    watch.measure_disk(alondra_engine_ports::disk::Space { free: 19 * GB, purgeable: 0, total: 500 * GB });
    node.gate_look().await;
    assert_eq!(crate::admission::working_tasks(&*domain, &domain.state().unwrap()).len(), 0, "their turns go on, but they take no slot while the disk holds them");

    let mut end_turn = |index: usize| {
        let (task, driver) = &mut drivers[index];
        interrupt_sdk_node(&*domain, &driver.agent().0);
        while node.activity(task) != alondra_domain::ActivityView::Resting {
            driver.step(&|| true).unwrap();
        }
    };
    (0..4).for_each(&mut end_turn);
    run(&domain, Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: "t-high".into(), request_id: "r".into(), title: "Task t-high".into(), agent_id: None, review_prs: false,
        dependencies: Default::default(), stack: None, launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")) });
    let high = Waiting { key: Key::Task("t-high".into()), priority: TaskPriority::High, resuming: false, since: now };
    run(&domain, user(), Command::SetPriority { task_id: "t-high".into(), priority: TaskPriority::High });
    assert!(gate.ask(&*domain, high, alondra_core::now_millis()).is_err(), "the nodes the disk held go first");

    let back = || sessions.iter().filter(|session| gate.paused(&*domain, session).is_none()).count();
    assert_eq!(back(), 0);
    for expected in 1..=4 {
        node.gate_look().await;
        assert_eq!(back(), expected, "one more each look: its 3 GB and the 5 GB line fit beside those already back");
    }
    end_turn(4);
    node.gate_look().await;
    assert_eq!(back(), 4, "the four back reserve 12 GB: one more needs 20 GB");
    let state = domain.state().unwrap();
    let at_work = crate::admission::working_tasks(&*domain, &state);
    assert_eq!(at_work.len(), 4, "the five turns still held take no slot: only the four back do");
    assert_eq!(watch.disk_reserved(&crate::admission::reserving_tasks(&state, at_work.iter())), 12 * GB, "only the four back reserve");
    assert!(domain.read().index().waiting().is_empty(), "nobody is asked anything");
    for (_, driver) in &mut drivers {
        let _ = driver.stop();
    }
}

#[cfg(not(feature = "real-hosts"))]
/// The 7 of 6 working of 11 November: a node of the Agent SDK whose turn the disk's floor held was
/// counted by the gate while its task read paused, so the gate and the header disagreed.
#[tokio::test]
async fn a_node_paused_for_disk_takes_no_slot_in_the_gate_or_the_header() {
    super::wired();
    let node = SdkNode::working();
    let domain = Arc::clone(&node.domain);
    assert_eq!(crate::admission::working_tasks(&*domain, &domain.state().unwrap()).len(), 1, "its turn works");
    assert!(domain.admission().hold_back(&*domain, &node.agent(), Reason::Disk, alondra_core::now_millis()));
    node.gate_look().await;
    let state = domain.state().unwrap();
    assert!(crate::admission::working_tasks(&*domain, &state).is_empty(), "the disk holds it: no slot");
    assert_eq!(domain.read().index().slots().len(), 0);
    assert_eq!(domain.read().index().activity().working, 0, "the header counts none either");
}

#[cfg(not(feature = "real-hosts"))]
/// The disk fell under its floor while two nodes built. The heavier one's turn goes on uncut and
/// takes no slot; once it ends, what the node is told waits, with no card, shown in the
/// queue for the disk; once the disk has room it gets it, and is never told it was held. The
/// lighter one goes on.
#[tokio::test]
async fn under_the_disks_floor_the_heavier_nodes_next_turn_waits_for_room_without_cutting_the_one_it_runs() {
    super::wired();
    const GB: u64 = 1_000_000_000;
    let mut node = SdkNode::working();
    let domain = Arc::clone(&node.domain);
    domain.admission().tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(6)) });
    run(&domain, Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: "t-light".into(), request_id: "r".into(), title: "Fix a typo".into(), agent_id: None, review_prs: false,
        dependencies: Default::default(), stack: None, launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")) });
    run(&domain, Actor::System, Command::RegisterAgent { agent_id: AgentId("agent-light".into()), name: "agent-light".into(), at: 0 });
    crate::domain_store::admit_through_sdk(&domain, &"t-light".into(), "agent-light");
    let input = domain.state().unwrap().lifecycle_of(&"t-light".into()).unwrap().pending_inputs()[0].as_str().to_owned();
    run(&domain, Actor::System, Command::RecordRuntimeFacts { task_id: "t-light".into(), generation: 1, facts: vec![
        alondra_domain_model::RuntimeObservation::ResourceAvailable,
        alondra_domain_model::RuntimeObservation::TurnStarted { turn: "turn-light".into(), input },
    ] });
    let now = alondra_core::now_millis();
    let working = crate::admission::working_projects(&*domain, &domain.state().unwrap());
    assert_eq!(working.keys().map(|task| task.0.as_str()).collect::<Vec<_>>(), ["t-light", SDK_TASK]);
    let watch = &domain.machine_watch();
    let heavy: std::collections::BTreeMap<TaskId, Option<String>> = [(TaskId::from(SDK_TASK), None)].into();
    watch.measure_peaks(14 * GB, &heavy, now);
    watch.measure_peaks(2 * GB, &heavy, now + SAMPLE);
    watch.measure_peaks(2 * GB, &working, now + 2 * SAMPLE);
    watch.measure_disk(alondra_engine_ports::disk::Space { free: 2 * GB, purgeable: 0, total: 500 * GB });
    assert!(watch.under_floor());

    crate::admission::hold_for_disk(&*domain, now + 2 * SAMPLE);
    let held = domain.admission().paused(&*domain, &node.agent()).expect("the heavier node is held");
    assert_eq!(held.reason, Reason::Disk);
    assert!(domain.admission().paused(&*domain, "agent-light").is_none(), "the lightest goes on");
    node.step();
    assert_eq!(node.lifecycle().activity(), alondra_domain::ActivityView::Working, "the turn it runs is not cut");
    assert_eq!(node.prompts(), ["consume-and-hold"]);
    assert!(!crate::admission::working_tasks(&*domain, &domain.state().unwrap()).contains(&TaskId::from(SDK_TASK)), "the disk holds it: its turn runs but it takes no slot");

    interrupt_sdk_node(&*domain, &node.agent());
    node.step_until(SdkNode::turn_ended);
    crate::domain_messages::tell_sdk_node(&*domain, &SDK_TASK.into(), crate::node_push::ALONDRA, "Use the short changelog format", "tell-while-held", false).unwrap();
    node.gate_look().await;
    node.step();
    assert!(!crate::admission::working_tasks(&*domain, &domain.state().unwrap()).contains(&TaskId::from(SDK_TASK)), "its turn ended: it holds no slot");
    assert!(domain.admission().paused(&*domain, &node.agent()).is_some(), "the disk has no room: it still waits");
    assert_eq!(node.dispatched_inputs(), 0, "what it is told waits for room");
    let pacing = domain.admission().live(&*domain, alondra_core::now_millis()).unwrap();
    assert!(matches!(pacing.queued.as_slice(), [queued] if queued.task_id == SDK_TASK && matches!(queued.hold, alondra_view_model::LiveHold::Disk { .. })),
        "it waits in the queue for the disk: {:?}", pacing.queued);
    assert!(domain.read().index().waiting().is_empty(), "nobody is asked anything: {:?}", domain.read().index().waiting());
    assert!(!domain.state().unwrap().interactions.keys().any(|id| id.0.starts_with(alondra_core::machine_incident::MACHINE_PREFIX)));

    watch.measure_disk(alondra_engine_ports::disk::Space { free: 60 * GB, purgeable: 0, total: 500 * GB });
    node.gate_look().await;
    node.until_told("Use the short changelog format");
    assert!(node.prompts().iter().all(|prompt| !prompt.contains("held your next turn")), "{:?}", node.prompts());
    assert!(domain.admission().paused(&*domain, &node.agent()).is_none());
}



#[cfg(not(feature = "real-hosts"))]
/// 6 Nov, t-account-identity-per-profile: the disk fell under its floor while the node's turn ran,
/// and 30 s later its host's connection broke and its owner stopped. Nothing took the task over
/// and nothing recorded that its host had ended: it read as running, with no node, for 44 minutes.
#[tokio::test(flavor = "multi_thread")]
async fn a_host_that_dies_under_a_disk_hold_while_its_turn_runs_never_leaves_its_task_running_without_a_node() {
    super::wired();
    const GB: u64 = 1_000_000_000;
    let mut node = SdkNode::working();
    let domain = Arc::clone(&node.domain);
    domain.admission().tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(6)) });
    domain.machine_watch().measure_disk(alondra_engine_ports::disk::Space { free: GB, purgeable: 0, total: 500 * GB });
    assert!(domain.admission().hold_back(&*domain, &node.agent(), Reason::Disk, alondra_core::now_millis()));
    node.lose_host();
    crate::sdk_owner::owner_ended(&*domain, &SDK_TASK.into(), alondra_domain_model::OwnerEndCause::Stopped);
    node.gate_look().await;
    domain.join_retakes();
    assert!(domain.admission().paused(&*domain, &node.agent()).is_some(), "the disk still has no room");
    let agent = AgentId(node.agent());
    assert!(domain.owns_sdk_host(&agent) || node.lifecycle().activity() != alondra_domain::ActivityView::Working,
        "the task reads as running with no node: {:?}", node.lifecycle().activity());
    domain.stop_sdk_owners();
}

#[cfg(not(feature = "real-hosts"))]
/// #726: the disk fell under its floor while the node's turn ran, and its host died in the middle
/// of that turn. No takeover could record the host's end, so the task still read as working, with
/// no host; the node was paused, so its owner put no card and waited for the pause to end. Once the
/// disk had room the gate still counted that dead turn as running and kept the pause: the task read
/// «Disk space · resumes by itself» for hours, through a restart too. A held turn no host runs now
/// comes back once the disk has room, and the takeover that follows puts the card to try again
/// when it fails.
#[tokio::test(flavor = "multi_thread")]
async fn a_disk_hold_whose_host_died_mid_turn_ends_once_there_is_room_and_a_failed_takeover_puts_its_card() {
    super::wired();
    const GB: u64 = 1_000_000_000;
    let mut node = SdkNode::working();
    let domain = Arc::clone(&node.domain);
    domain.admission().tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(6)) });
    domain.machine_watch().measure_disk(alondra_engine_ports::disk::Space { free: GB, purgeable: 0, total: 500 * GB });
    assert!(domain.admission().hold_back(&*domain, &node.agent(), Reason::Disk, alondra_core::now_millis()));
    node.lose_host();
    assert_eq!(node.lifecycle().activity(), alondra_domain::ActivityView::Working, "the dead turn still reads as running");

    domain.machine_watch().measure_disk(alondra_engine_ports::disk::Space { free: 60 * GB, purgeable: 0, total: 500 * GB });
    let queue: Vec<Key> = node.gate().queue.into_iter().map(|waiting| waiting.key).collect();
    assert!(queue.contains(&Key::Resume(node.agent())), "no host runs the held turn: its node comes back once the disk has room: {queue:?}");

    struct NoNewHost(PathBuf);
    impl NoNewHost {
        fn set(&self, refused: bool) {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(if refused { 0o500 } else { 0o700 })).unwrap();
        }
    }
    impl Drop for NoNewHost { fn drop(&mut self) { self.set(false); } }
    let no_new_host = NoNewHost(domain.sdk().unwrap().0.state_root.clone());
    no_new_host.set(true);
    node.gate_look().await;
    domain.join_retakes();
    assert!(domain.admission().paused(&*domain, &node.agent()).is_none(), "the pause ended once the disk had room");
    assert!(node.host_lost_card().is_some(), "the takeover that failed says so on a card: {:?}", node.lifecycle().activity());
    domain.stop_sdk_owners();
}

#[cfg(not(feature = "real-hosts"))]
/// Production, 2026-11-08 (t-agents-md-review-public-audit, t-security-audit-local-daemon and
/// t-usage-limit-no-cards): each read as working with no host, and every gate pass tried to take it
/// over and failed on the same observation of its ended host, for good. Here the host ends its turn
/// and dies before its owner reads that end, which its adapter then refuses: the observation is
/// discarded, the end of the owner takes the task over, and a second end has nothing to take.
#[tokio::test(flavor = "multi_thread")]
async fn a_working_task_whose_ended_host_left_an_observation_no_owner_can_settle_leaves_the_loop() {
    super::wired();
    let mut node = SdkNode::working();
    let domain = Arc::clone(&node.domain);
    run(&domain, Actor::System, Command::TellNode { task_id: SDK_TASK.into(), text: "Carry on".into(), from_user: false, answers: None });
    node.driver.step(&|| false).unwrap();
    node.hosts.model().until_journaled(&node.backend.state_root.join(node.agent()), |journal| journal.contains("\"type\":\"result\""));
    node.lose_host();
    crate::domain_store::refuse_next(crate::domain_store::Refuse::Observation);
    crate::sdk_owner::owner_ended(&*domain, &SDK_TASK.into(), alondra_domain_model::OwnerEndCause::Stopped);
    domain.join_retakes();
    let agent = AgentId(node.agent());
    assert!(domain.owns_sdk_host(&agent), "the end of the owner takes the task over");
    crate::sdk_owner::owner_ended(&*domain, &SDK_TASK.into(), alondra_domain_model::OwnerEndCause::Stopped);
    domain.join_retakes();
    assert!(domain.owns_sdk_host(&agent), "and the task stays owned");
    domain.stop_sdk_owners();
}

#[cfg(not(feature = "real-hosts"))]
/// 2026-11-10: tasks read «Esperando a que Claude empiece» for hours, holding slots of the gate,
/// with no host to start anything. An execution that waits for a turn to start, or for a
/// notification to open one, is taken over when its owner ends, as one at work is.
#[tokio::test(flavor = "multi_thread")]
async fn a_task_waiting_for_its_turn_to_start_with_no_host_of_its_own_is_taken_over() {
    super::wired();
    let mut node = SdkNode::resting();
    let domain = Arc::clone(&node.domain);
    node.tell(SDK_TASK, "Carry on");
    assert_eq!(node.lifecycle().activity(), alondra_domain::ActivityView::Starting);
    node.lose_host();
    crate::sdk_owner::owner_ended(&*domain, &SDK_TASK.into(), alondra_domain_model::OwnerEndCause::Stopped);
    domain.join_retakes();
    assert!(domain.owns_sdk_host(&AgentId(node.agent())), "a host takes the waiting turn: {:?}", node.lifecycle().activity());
    domain.stop_sdk_owners();
}

#[cfg(feature = "real-hosts")]
/// 0.3.31, a task «delivering» with no host of its own: Alondra took it over every minute for
/// hours, and nothing about the task changed. Here every new host ends before it takes the input
/// it is handed. The end of its owner takes the task over; its hosts end until the task waits on
/// the user's card that says so, and no later end of an owner takes it over again.
#[tokio::test(flavor = "multi_thread")]
async fn a_delivering_task_whose_hosts_end_before_taking_its_input_is_never_taken_over_again_unchanged() {
    super::wired();
    let mut node = SdkNode::resting();
    let domain = Arc::clone(&node.domain);
    node.tell(SDK_TASK, "Carry on");
    assert_eq!(node.lifecycle().activity(), alondra_domain::ActivityView::Starting);
    node.lose_host();
    std::fs::write(&node.backend.native, ENDS_ON_ITS_FIRST_PROMPT).unwrap();
    let agent = AgentId(node.agent());
    let journal = || domain.read().state().lifecycle_journal[&TaskId::from(SDK_TASK)].iter().cloned().collect::<Vec<_>>();
    let mut looks = vec![];
    for _ in 0..4 {
        let before = journal().len();
        crate::sdk_owner::owner_ended(&*domain, &SDK_TASK.into(), alondra_domain_model::OwnerEndCause::Stopped);
        domain.join_retakes();
        while domain.owns_sdk_host(&agent) || domain.sdk_owners().in_hand.lock().unwrap().contains_key(&TaskId::from(SDK_TASK)) {
            std::thread::yield_now();
        }
        looks.push(journal()[before..].to_vec());
    }
    assert_eq!(looks[0].iter().filter(|record| matches!(record, alondra_domain_model::LifecycleRecord::TakenOver)).count(), 1, "the first end takes the task over once: {looks:#?}");
    assert!(looks[1..].iter().all(Vec::is_empty), "no later end takes over a task that waits on its user: {looks:#?}");
    assert!(node.host_lost_card().is_some(), "the user is told its hosts end before they take anything: {looks:#?}");
    domain.stop_sdk_owners();
}

#[cfg(not(feature = "real-hosts"))]
/// A retake that records the takeover and then cannot start a host leaves the task on a card: a
/// later end of an owner takes it over no more.
#[tokio::test(flavor = "multi_thread")]
async fn a_takeover_that_fails_after_recording_is_not_repeated_by_its_own_revision() {
    super::wired();
    let mut node = SdkNode::resting();
    let domain = Arc::clone(&node.domain);
    node.tell(SDK_TASK, "Carry on");
    node.lose_host();
    std::fs::remove_file(&node.backend.native).unwrap();
    let takeovers = || domain.read().state().lifecycle_journal[&TaskId::from(SDK_TASK)].iter()
        .filter(|record| matches!(record, alondra_domain_model::LifecycleRecord::TakenOver)).count();
    for _ in 0..4 {
        crate::sdk_owner::owner_ended(&*domain, &SDK_TASK.into(), alondra_domain_model::OwnerEndCause::Stopped);
        domain.join_retakes();
    }
    assert_eq!(takeovers(), 1, "every end after the first took the task over again");
    domain.stop_sdk_owners();
}

#[cfg(feature = "real-hosts")]
/// A native Claude that ends as soon as it is handed a prompt, before it starts a turn.
const ENDS_ON_ITS_FIRST_PROMPT: &str = r#"#!/usr/bin/python3
import json, sys
for raw in sys.stdin:
    if json.loads(raw).get('type') == 'user':
        sys.exit(0)
"#;

#[cfg(not(feature = "real-hosts"))]
/// 6 Nov: «Resume» on the card of a node the gate held for the disk or the machine answered «no
/// longer available» while the node was still paused. Every pause card's Resume is taken while
/// the card is open.
#[tokio::test(flavor = "multi_thread")]
async fn resume_on_the_card_of_a_paused_sdk_node_is_taken_while_the_card_is_open() {
    super::wired();
    const GB: u64 = 1_000_000_000;
    for reason in [Reason::Disk, Reason::Declared { reason: "The build queue is full".into() }, Reason::ByUser] {
        let mut node = SdkNode::working();
        let domain = Arc::clone(&node.domain);
        domain.admission().tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(0)) });
        domain.machine_watch().measure_disk(alondra_engine_ports::disk::Space { free: GB, purgeable: 0, total: 500 * GB });
        if reason == Reason::ByUser {
            node.pause();
        } else {
            assert!(domain.admission().hold_back(&*domain, &node.agent(), reason.clone(), alondra_core::now_millis()));
            interrupt_sdk_node(&*domain, &node.agent());
            node.step_until(SdkNode::turn_ended);
        }
        let card = node_pause_card(&domain).unwrap_or_else(|| panic!("{reason:?}: the pause has its card"));
        assert_eq!(answer_resume(&domain, &card), Ok(()), "{reason:?}: the card's Resume is refused while the node is paused");
        assert!(domain.admission().pauses(&*domain).resumed.contains_key(&node.agent()), "{reason:?}: the user's resume waits for a slot");
    }
}

#[cfg(not(feature = "real-hosts"))]
/// A turn at work always has an owner of this daemon.
fn owned_while_working(node: &SdkNode, case: &str) {
    let activity = node.lifecycle().activity();
    assert!(node.domain.owns_sdk_host(&AgentId(node.agent())) || activity != alondra_domain::ActivityView::Working,
        "{case}: the task reads as running with no node");
}

#[cfg(not(feature = "real-hosts"))]
/// The running and paused states of a node of the Agent SDK, for each pause, with its host lost
/// during the pause or not: a turn at work always has an owner; while the pause's card is open the
/// gate holds the pause and the card's Resume is taken; once the pause ends the card goes.
#[tokio::test(flavor = "multi_thread")]
async fn every_pause_with_its_host_lost_or_not_keeps_a_working_task_owned_and_its_card_resumable() {
    super::wired();
    const GB: u64 = 1_000_000_000;
    for reason in [Reason::ByUser, Reason::Disk, Reason::Declared { reason: "The build queue is full".into() }] {
        for host_lost in [false, true] {
            let case = format!("{reason:?}, host lost: {host_lost}");
            let mut node = SdkNode::working();
            let domain = Arc::clone(&node.domain);
            domain.admission().tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(6)) });
            domain.machine_watch().measure_disk(alondra_engine_ports::disk::Space { free: GB, purgeable: 0, total: 500 * GB });
            match &reason {
                Reason::ByUser => node.pause(),
                Reason::Disk => {
                    assert!(domain.admission().hold_back(&*domain, &node.agent(), Reason::Disk, alondra_core::now_millis()));
                    if !host_lost {
                        interrupt_sdk_node(&*domain, &node.agent());
                        node.step_until(SdkNode::turn_ended);
                    }
                }
                declared => {
                    assert!(domain.admission().hold_back(&*domain, &node.agent(), declared.clone(), alondra_core::now_millis()));
                    interrupt_sdk_node(&*domain, &node.agent());
                    node.step_until(SdkNode::turn_ended);
                }
            }
            owned_while_working(&node, &case);
            if host_lost {
                node.lose_host();
                crate::sdk_owner::owner_ended(&*domain, &SDK_TASK.into(), alondra_domain_model::OwnerEndCause::Stopped);
            }
            node.gate_look().await;
            domain.join_retakes();
            owned_while_working(&node, &case);
            let card = node_pause_card(&domain).unwrap_or_else(|| panic!("{case}: the pause has its card"));
            assert!(domain.admission().paused(&*domain, &node.agent()).is_some(), "{case}: an open pause card is a pause the gate holds");
            assert_eq!(answer_resume(&domain, &card), Ok(()), "{case}: the card's Resume is taken while it is open");

            domain.machine_watch().measure_disk(alondra_engine_ports::disk::Space { free: 60 * GB, purgeable: 0, total: 500 * GB });
            node.gate_look().await;
            domain.join_retakes();
            assert!(domain.admission().paused(&*domain, &node.agent()).is_none(), "{case}: the pause ended");
            assert!(node_pause_card(&domain).is_none(), "{case}: the card of an ended pause is retired");
            owned_while_working(&node, &case);
            domain.stop_sdk_owners();
        }
    }
}


#[cfg(not(feature = "real-hosts"))]
/// 7 November: with 8 as the limit, 39 nodes worked, because only starts passed the gate. Ten nodes
/// told at once with two slots: two go on, eight wait with no card, and they enter as slots free.
#[tokio::test(flavor = "multi_thread")]
async fn ten_nodes_told_at_once_with_two_slots_never_work_more_than_two_and_the_rest_enter_as_slots_free() {
    super::wired();
    let node = SdkNode::resting();
    let mut drivers: Vec<(String, crate::sdk_owner::Driver)> = (0..10).map(|index| {
        let task = format!("t-turn-{index}");
        let driver = node.beside_resting(&task);
        (task, driver)
    }).collect();
    let cards = node.cards();
    let resting: Vec<&str> = drivers.iter().map(|(task, _)| task.as_str()).chain([SDK_TASK]).collect();
    node.give_slots_back(&resting);
    node.set_limit(2);
    for (task, _) in &drivers {
        run(&node.domain, Actor::System, Command::TellNode { task_id: task.as_str().into(), text: "consume-and-hold".into(), from_user: false, answers: None });
    }
    let now = alondra_core::now_millis();
    std::thread::scope(|scope| {
        for (task, _) in &drivers {
            let (domain, task) = (&node.domain, TaskId::from(task.as_str()));
            scope.spawn(move || domain.admission().may_take_turn(&**domain, &task, now));
        }
    });
    let gate = node.gate();
    assert_eq!((gate.working, node.waiting_turns().len()), (2, 8), "two have a slot and eight wait, however the asks interleaved");

    let held = |node: &SdkNode| node.prompts().iter().filter(|prompt| prompt.contains("consume-and-hold")).count();
    let mut rounds = 0;
    while held(&node) < 2 || rounds < 3 {
        for (_, driver) in &mut drivers {
            driver.step(&|| true).unwrap();
        }
        node.gate_look().await;
        assert!(node.gate().working <= 2, "{:?}", node.gate().working_tasks);
        rounds += 1;
    }
    assert_eq!((held(&node), node.waiting_turns().len()), (2, 8), "the two turns run and hold their slots; the rest wait");
    assert_eq!(node.cards().iter().filter(|card| !cards.contains(card)).count(), 0, "waiting for a slot asks the user nothing");

    node.set_limit(10);
    node.gate_look().await;
    while held(&node) < 10 {
        for (_, driver) in &mut drivers {
            driver.step(&|| true).unwrap();
        }
        node.gate_look().await;
    }
    assert!(node.waiting_turns().is_empty());
    for (_, driver) in &mut drivers {
        driver.stop().unwrap();
    }
}

#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_slot_that_frees_goes_to_the_waiting_turn_of_highest_priority_then_to_the_oldest() {
    super::wired();
    let node = SdkNode::resting();
    let mut drivers: Vec<crate::sdk_owner::Driver> = ["t-low", "t-old", "t-new", "t-high"].map(|task| node.beside_resting(task)).into_iter().collect();
    run(&node.domain, user(), Command::SetPriority { task_id: "t-low".into(), priority: TaskPriority::Low });
    run(&node.domain, user(), Command::SetPriority { task_id: "t-high".into(), priority: TaskPriority::High });
    node.set_limit(0);
    let now = alondra_core::now_millis();
    for (age, task) in ["t-low", "t-old", "t-new", "t-high"].into_iter().enumerate() {
        node.tell(task, "Go on");
        assert!(!node.domain.admission().may_take_turn(&*node.domain, &task.into(), now + age as Millis));
    }
    assert_eq!(node.waiting_turns(), ["t-high", "t-old", "t-new", "t-low"]);
    node.set_limit(1);
    node.gate_look().await;
    assert_eq!(node.waiting_turns(), ["t-old", "t-new", "t-low"]);
    assert!(node.domain.admission().may_take_turn(&*node.domain, &"t-high".into(), now + 10));
    assert!(!node.domain.admission().may_take_turn(&*node.domain, &"t-old".into(), now + 10));
    for driver in &mut drivers {
        driver.stop().unwrap();
    }
}


#[cfg(not(feature = "real-hosts"))]
/// A message to a resting node waits for a slot, and reaches Claude once one frees.
#[tokio::test]
async fn a_message_to_a_resting_node_waits_for_a_slot() {
    super::wired();
    let mut node = SdkNode::resting();
    node.set_limit(0);
    let delivered = node.dispatched_inputs();

    node.tell(SDK_TASK, "A message for the node");
    node.step();
    assert_eq!((node.dispatched_inputs(), node.waiting_turns().len()), (delivered, 1), "a message waits");
    node.set_limit(1);
    node.gate_look().await;
    node.until_told("A message for the node");
}

#[cfg(not(feature = "real-hosts"))]
/// A resume the gate let through reserved a slot, and the turn it starts takes that slot: it never
/// waits behind its own reservation.
#[tokio::test]
async fn a_node_back_from_a_pause_starts_its_turn_on_the_slot_of_its_resume() {
    super::wired();
    let mut node = SdkNode::working();
    node.pause();
    node.set_limit(1);
    assert!(node.domain.admission().resume_now(&*node.domain, &node.agent(), alondra_core::now_millis()));
    node.gate_look().await;
    for _ in 0..40 {
        node.step();
        if node.prompts().iter().any(|prompt| prompt.contains("resumed you")) {
            break;
        }
    }
    assert!(node.prompts().iter().any(|prompt| prompt.contains("resumed you")), "{:?}", node.waiting_turns());
    assert!(node.gate().working <= 1);
}



#[cfg(not(feature = "real-hosts"))]
/// 17 November, 15:15: the user's answer to a task of high priority waited for a slot while the
/// gate's log named a normal task coming back from a pause as the next. The high task's turn is the
/// head of the queue, the log names it, and the first slot that frees is its.
#[tokio::test(flavor = "multi_thread")]
async fn a_high_tasks_input_goes_before_a_normal_node_coming_back_and_the_log_names_it_next() {
    super::wired();
    let mut node = SdkNode::working();
    node.pause();
    let mut high = node.beside_resting("t-high");
    run(&node.domain, user(), Command::SetPriority { task_id: "t-high".into(), priority: TaskPriority::High });
    node.give_slots_back(&[SDK_TASK, "t-high"]);
    node.set_limit(0);
    let now = alondra_core::now_millis();
    assert!(node.domain.admission().resume_now(&*node.domain, &node.agent(), now));
    node.tell("t-high", "The user's answer");
    assert!(!node.domain.admission().may_take_turn(&*node.domain, &"t-high".into(), now));
    node.gate_look().await;

    let gate = node.gate();
    let keys: Vec<Key> = gate.queue.iter().map(|waiting| waiting.key.clone()).collect();
    assert_eq!(keys, [Key::Turn("t-high".into()), Key::Resume(node.agent())], "priority goes before coming back");
    let (head, hold) = gate.next_held().expect("the queue waits");
    assert_eq!((&head.key, head.priority, hold), (&Key::Turn("t-high".into()), TaskPriority::High, Hold::Slots { working: 0, limit: 0 }),
        "the log names the high task's turn as the next, not the node coming back");

    node.set_limit(1);
    node.gate_look().await;
    assert!(node.domain.admission().may_take_turn(&*node.domain, &"t-high".into(), alondra_core::now_millis()), "the slot is the high task's");
    assert!(node.gate().queue.iter().any(|waiting| waiting.key == Key::Resume(node.agent())), "the normal node still waits");
    high.stop().unwrap();
}


#[cfg(not(feature = "real-hosts"))]
/// 17 November, 22:48: a Resume of the user that waited for a slot all day brought a node back at the
/// moment the user paused it again. A pause of Alondra's own the user's Resume waits behind must not
/// outlive the user's new pause: it leaves the queue, and no free slot brings the node back.
#[tokio::test]
async fn a_users_pause_on_a_node_whose_resume_waits_behind_a_pause_of_alondras_takes_it_out_of_the_queue() {
    super::wired();
    let mut node = SdkNode::working();
    let agent = node.agent();
    node.set_limit(0);
    assert!(node.domain.admission().hold_back(&*node.domain, &agent, Reason::Declared { reason: "The build queue is full".into() }, alondra_core::now_millis()));
    interrupt_sdk_node(&*node.domain, &agent);
    node.step_until(SdkNode::turn_ended);
    node.give_slots_back(&[SDK_TASK]);
    assert!(node.domain.admission().resume_now(&*node.domain, &agent, alondra_core::now_millis()));
    node.gate_look().await;
    assert!(node.gate().queue.iter().any(|waiting| waiting.key == Key::Resume(agent.clone())), "the user's Resume waits for a slot");

    node.domain.admission().pause_by_user(&*node.domain, &agent, alondra_core::now_millis()).unwrap();
    node.gate_look().await;
    assert!(!node.gate().queue.iter().any(|waiting| waiting.key == Key::Resume(agent.clone())), "the user's pause took it out of the queue");
    let state = node.domain.state().unwrap();
    assert!(matches!(state.node_pause(&AgentId(agent.clone())), Some(Pause { reason: PauseReason::ByUser, .. })), "the node machine holds the user's pause");
    node.set_limit(6);
    node.gate_look().await;
    node.gate_look().await;
    assert_eq!(node.domain.admission().paused(&*node.domain, &agent).map(|paused| paused.reason), Some(Reason::ByUser), "a free slot does not bring it back");
}


#[cfg(not(feature = "real-hosts"))]
/// The gate still owed a node it let back the word to carry on, and the daemon restarted while the
/// node's host was closed. Its first look tells it while it holds the gate, and what the node is told
/// asks for a host that takes it over: that host waits for a slot of the same gate. The look ends
/// and a host takes the node over instead of the gate waiting for itself.
#[tokio::test(flavor = "multi_thread")]
async fn an_owed_resume_told_after_a_restart_to_a_node_whose_host_closed_does_not_wait_for_the_gate_its_look_holds() {
    super::wired();
    let mut node = SdkNode::resting();
    let agent = node.agent();
    node.driver.release_host().unwrap();
    node.domain.sdk_owners().driven_by_hand.lock().unwrap().remove(node.driver.agent());
    node.driver.let_go();
    assert!(node.lifecycle().host_released(), "the session waits with no host");
    assert_eq!(node.pending_inputs(), 0, "nothing waits for the node before it is told to carry on");
    let saved = serde_json::json!({"last_admission": 0, "pauses": {"paused": {}, "owed": {agent.clone(): "Carry on with your task"}, "held": {}, "resumed": {}}});
    std::fs::write(node.home.join(crate::admission::FILE), serde_json::to_vec(&saved).unwrap()).unwrap();

    let restarted = Arc::new(crate::engine_fixtures::open(&node.home).unwrap());
    crate::sdk_owner::fixtures::Hosts::serve(&node.hosts, &restarted);
    restarted.enable_sdk(node.backend.clone());
    restarted.admission().ignore_mac();
    restarted.machine_watch().measure_disk(alondra_engine_ports::disk::Space { total: 500_000_000_000, free: 100_000_000_000, purgeable: 0 });
    assert!(!restarted.owns_sdk_host(&AgentId(agent.clone())));

    let (done, looked) = std::sync::mpsc::channel();
    let looking = Arc::clone(&restarted);
    let home = node.home.to_path_buf();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let look = runtime.block_on(alondra_engine_admission::admission::pass_at(&*looking, &home, alondra_core::now_millis()));
        let _ = done.send(look.map_err(|error| format!("{error:#}")));
    });
    let look = looked.recv_timeout(std::time::Duration::from_secs(60));
    assert!(matches!(look, Ok(Ok(()))), "the gate's look ended: {look:?}");
    assert!(restarted.admission().pauses(&*restarted).owed.is_empty(), "the node was told to carry on");
    let pending = |domain: &DomainRuntime| domain.state().unwrap().lifecycle_of(&SDK_TASK.into()).unwrap().pending_inputs().len();
    assert_eq!(pending(&restarted), 1, "what it was told waits for a slot of the gate");

    alondra_engine_admission::admission::pass_at(&*restarted, &node.home, alondra_core::now_millis()).await.unwrap();
    restarted.join_retakes();
    assert!(restarted.owns_sdk_host(&AgentId(agent.clone())), "the slot the gate gave took the node over");
    let mut changed = restarted.subscribe();
    let told = || node.prompts().iter().any(|prompt| prompt.contains("Carry on with your task"));
    changed.wait_for(|_| told()).await.unwrap();
    restarted.stop_sdk_owners();
}
