//! The Codex row of a host that ends without a cause while the conversation is there: Codex keeps
//! the thread's rollout, but the app-server that resumes it exits with the status 1 before the
//! thread opens, and the task goes on in a new thread from the same first input as a lost
//! conversation's.
use super::*;
use alondra_domain_model::{FreshSessionCause, StartupCause};
use crate::sdk_owner::step_fixtures::release::{enable, tell};

const FIRST_THREAD: &str = "00000000-0000-4000-8000-000000000001";
const NEW_THREAD: &str = "00000000-0000-4000-8000-000000000002";
const NEXT: &str = "Run the failing test again";

fn runtime(domain: &Arc<crate::domain_runtime::DomainRuntime>) -> Arc<dyn alondra_engine_ports::Runtime> {
    domain.clone()
}

/// Advances the task's change of session after every change of the domain, as the daemon's loop
/// does, until Codex started a turn with `text` and no change is left open.
async fn until_started(slice: &Slice, trace: &Path, text: &str) {
    let task = TaskId::from(TASK);
    let mut changed = slice.domain.subscribe();
    let failure = std::sync::Mutex::new(None);
    let reached = async {
        loop {
            let open = slice.domain.store.lock_or_exit("the domain store").provider_transition(&task).unwrap().is_some();
            let started = traced_turns(trace).iter().any(|turn| turn["params"]["input"].to_string().contains(text));
            if !open && started { break }
            if let Some(lost) = open_card(&slice.domain, alondra_domain_model::HOST_LOST_PREFIX) {
                panic!("{text:?} never reached Codex, its host was lost: {:?}", lost.body);
            }
            if open {
                match crate::provider_transition::advance(&runtime(&slice.domain), &task).await {
                    Ok(_) => {}
                    Err(error) if error.code == "selection_transition" => *failure.lock().unwrap() = Some(format!("{error:?}")),
                    Err(error) => panic!("advancing the change of session: {error:?}"),
                }
            }
            let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
        }
    };
    if tokio::time::timeout(std::time::Duration::from_secs(60), reached).await.is_err() {
        let lifecycle = Slice::lifecycle(&*slice.domain);
        panic!("{text:?} never reached Codex: last refusal {:?}, activity {:?}, pending {:?}, transcript {:?}", failure.lock().unwrap(), lifecycle.activity(), lifecycle.pending_inputs(), transcript(trace).iter().map(|message| message["method"].clone()).collect::<Vec<_>>());
    }
}

fn traced_turns(trace: &Path) -> Vec<serde_json::Value> {
    transcript(trace).into_iter().filter(|message| message["method"] == "turn/start").collect()
}

// spec: session-recovery.lost-conversation/present-conversation-retries-as-before
#[tokio::test(flavor = "multi_thread")]
async fn a_codex_host_that_ends_without_a_cause_while_the_thread_is_there_goes_on_in_a_new_thread() {
    let slice = Slice::new();
    let trace = configured(&slice, "complete");
    enable(&slice);
    let mut driver = launch(&slice);
    slice.settle(&mut driver);
    std::fs::write(slice._home.join("codex-native.account.json"), serde_json::to_vec(&serde_json::json!({"exitOnResume": 1, "freshThreadId": NEW_THREAD})).unwrap()).unwrap();
    slice.hosts.kill_native(&native_process(&mut driver));
    while driver.observe().is_ok() {}
    assert!(driver.host_to_replace(), "the owner saw its host close");
    let resumed = driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap();
    assert_eq!(resumed_threads(&trace).len(), 0, "the replacement resumes the thread only once it runs");
    slice.domain.add_sdk_owner(Owner::spawn(resumed));
    tell(&slice, TASK, NEXT).await;
    until_started(&slice, &trace, NEXT).await;
    let resumes = resumed_threads(&trace);
    assert_eq!(resumes.len(), 1, "Codex was asked once to resume the thread it keeps, and never again once its app-server exited: {resumes:?}");
    assert_eq!(resumes[0]["params"]["threadId"], FIRST_THREAD);
    let turns = traced_turns(&trace);
    let first = turns.iter().find(|turn| turn["params"]["threadId"] == NEW_THREAD).expect("a turn of a new thread");
    let records = slice._home.join("files/tasks").join(TASK).join("task-records.md");
    let input = first["params"]["input"].to_string();
    assert!(input.contains(records.to_str().unwrap()) && input.contains("`git status`"), "the same first input as a lost conversation's: {input}");
    assert_eq!(turns.iter().filter(|turn| turn["params"]["input"].to_string().contains(NEXT)).count(), 1, "{turns:?}");
    assert_eq!(slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].fresh_session, Some(FreshSessionCause::ResumedSessionEndedWithoutCause { cause: StartupCause::ExitStatus { code: 1 } }));
    assert!(open_card(&slice.domain, alondra_domain_model::HOST_LOST_PREFIX).is_none(), "no card");
    slice.domain.stop_sdk_owners();
}
