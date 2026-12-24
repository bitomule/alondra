//! The leftovers suite of the component `task-close`: what a node leaves running when it presents
//! its final result or its session closes. Every command a test leaves running is a doubled
//! process of the hosts' own, and each test ends them (`BackgroundCommands`) on success and on
//! failure alike.
use super::*;
use crate::sdk_owner::step_fixtures::release::{close_resting_hosts, enable, look_after_the_wait, until_released};
use super::untaken::journal;

const BUILD: &str = "bazelisk test //crates/...";
const SLEEP: &str = "sleep 600";

/// Waits for what the test expects; a fact that never comes fails the test instead of holding it.
async fn within<T>(expected: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(std::time::Duration::from_secs(120), expected).await.expect("what the test expected never happened")
}

fn deliver(slice: &Slice, agent: &AgentId) {
    let targets = vec![DeliveryTarget::Text { text: "The notes".into() }];
    slice.run(&Actor::Agent { agent_id: agent.clone() }, "deliver-notes", Command::PresentResult {
        checklist: vec![], attachments: vec![], task_id: TASK.into(), interaction_id: "notes".into(), body: "The notes are written.".into(),
        targets: targets.clone(), is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the notes", &targets, true),
    });
}

fn stopped(slice: &Slice) -> Vec<(StoppedAtRecord, Vec<String>)> {
    journal(slice).into_iter().filter_map(|record| match record {
        LifecycleRecord::CommandsStopped { at, commands } => Some((at, commands)),
        _ => None,
    }).collect()
}

/// A node that ended its turn with `commands` running in the background, under an owner that runs
/// by itself as a daemon's do.
fn node_leaving(slice: &Slice, commands: &str) -> AgentId {
    enable(slice);
    let mut driver = slice.launch_with(&format!("leave:{commands}"));
    until_own_work(slice, &mut driver);
    let agent = driver.agent().clone();
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    agent
}

// spec: task-close/delivery-leftovers/stopped-at-final-delivery [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_final_result_stops_every_command_its_node_left_running() {
    let slice = Slice::new();
    let agent = node_leaving(&slice, &format!("{BUILD}|{SLEEP}"));
    let commands = BackgroundCommands::of(&slice);
    assert_eq!(commands.running().len(), 2, "both commands run in groups of their own");
    deliver(&slice, &agent);
    within(until_released(&slice.domain, &[TASK])).await;
    slice.domain.stop_sdk_owners();
    assert_eq!(commands.running(), Vec::<String>::new(), "every command ended");
    assert_eq!(stopped(&slice), vec![(StoppedAtRecord::FinalResult, vec![BUILD.to_owned(), SLEEP.to_owned()])]);
    let state = slice.domain.state().unwrap();
    assert!(!crate::admission::working_tasks(&*slice.domain, &state).contains(&TaskId::from(TASK)), "the node takes no slot");
}

// spec: task-close/delivery-leftovers/nothing-to-stop [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_final_result_with_nothing_running_records_nothing_stopped() {
    let slice = Slice::new();
    enable(&slice);
    let mut driver = slice.launch();
    slice.settle(&mut driver);
    let agent = driver.agent().clone();
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    deliver(&slice, &agent);
    close_resting_hosts(&slice.domain, &[TASK]).await;
    slice.domain.stop_sdk_owners();
    assert_eq!(stopped(&slice), vec![]);
    assert!(journal(&slice).iter().any(|record| matches!(record, LifecycleRecord::Presented { .. })), "the final result stands");
}

// spec: task-close/delivery-leftovers/no-turn-after-final-delivery [unit]
#[cfg(not(feature = "real-hosts"))]
#[test]
fn work_that_ends_after_the_final_result_wakes_no_node() {
    let slice = Slice::new();
    let mut driver = slice.launch_with("background-command");
    until_own_work(&slice, &mut driver);
    let commands = BackgroundCommands::of(&slice);
    deliver(&slice, driver.agent());
    slice.hosts.release_background_command();
    while lifecycle(&*slice.domain).activity() != ActivityView::Continuation {
        driver.observe_written().unwrap();
    }
    let lifecycle = lifecycle(&*slice.domain);
    let state = slice.domain.state().unwrap();
    assert_eq!(crate::sdk_owner::untaken::wake_command(&state, &TASK.into(), driver.agent()), None, "nothing tells the node its work ended");
    assert_eq!(lifecycle.obligation().map(|obligation| (obligation.party, obligation.owed)), Some((alondra_domain::Party::User, alondra_domain::Owed::User)), "the user owes the next step");
    assert!(!crate::admission::working_tasks(&*slice.domain, &state).contains(&TaskId::from(TASK)), "the node takes no slot");
    assert_eq!(journal(&slice).iter().filter(|record| matches!(record, LifecycleRecord::Presented { .. })).count(), 1, "one final result");
    drop(commands);
    driver.stop().unwrap();
}

// spec: task-close/delivery-leftovers/post-merge-work-keeps-running [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn work_declared_for_after_the_merge_keeps_running_at_the_final_result() {
    let slice = Slice::new();
    let agent = node_leaving(&slice, "./release.sh");
    let commands = BackgroundCommands::of(&slice);
    slice.run(&Actor::Agent { agent_id: agent.clone() }, "post-merge", Command::DeclarePostMergeWork { task_id: TASK.into(), reason: Some("Publish the release".into()), waits_for: vec![] });
    deliver(&slice, &agent);
    look_after_the_wait(&slice.domain);
    assert!(!lifecycle(&*slice.domain).leaves_work_running());
    assert!(!slice.domain.read().state().host_releasable(&TASK.into()));
    slice.domain.stop_sdk_owners();
    assert_eq!(commands.running().len(), 1, "./release.sh still runs");
    assert_eq!(stopped(&slice), vec![]);
}

// spec: task-close/delivery-leftovers/close-ends-every-process [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn closing_the_session_ends_every_process_under_its_host() {
    let slice = Slice::new();
    let agent = node_leaving(&slice, SLEEP);
    let commands = BackgroundCommands::of(&slice);
    assert_eq!(commands.running().len(), 1, "the command runs in a group of its own");
    slice.domain.close_sdk_host(&agent).unwrap();
    assert_eq!(commands.running(), Vec::<String>::new(), "nothing started under the host runs");
    assert_eq!(stopped(&slice), vec![(StoppedAtRecord::Close, vec![SLEEP.to_owned()])]);
}

// spec: task-close/delivery-leftovers/sent-back-after-stop [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_node_whose_commands_were_stopped_works_again_when_its_result_is_sent_back() {
    use crate::sdk_owner::step_fixtures::release::{gate_look, tell};
    let slice = Slice::new();
    let agent = node_leaving(&slice, SLEEP);
    let commands = BackgroundCommands::of(&slice);
    deliver(&slice, &agent);
    within(until_released(&slice.domain, &[TASK])).await;
    assert_eq!(commands.running(), Vec::<String>::new());
    let targets = vec![DeliveryTarget::Text { text: "The notes".into() }];
    slice.run(&Actor::User { user_id: "u".into() }, "send-back", Command::SubmitFeedback {
        merge_failure: None, attachments: vec![], presentation_id: "notes".into(), targets,
        body: "Mention the new settings too".into(), instruction: Instruction::Changes,
    });
    tell(&slice, TASK, "Mention the new settings too").await;
    gate_look(&slice).await;
    within(super::until_last_prompt_ends_with(&slice.domain, &slice.hosts, "Mention the new settings too")).await;
    slice.domain.stop_sdk_owners();
    assert!(!lifecycle(&*slice.domain).host_released(), "a new host took the request");
    assert_eq!(slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].state, TaskState::Running);
}
