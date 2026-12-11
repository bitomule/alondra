//! The owner's tests with Codex nodes, on the Codex host model or, with the feature real-hosts, the
//! real Codex host and a fake native Codex.
use alondra_engine_live::node_reports::ReportsOf as _;
use crate::domain_runtime::DomainRuntime;
#[cfg(not(feature = "real-hosts"))]
use crate::live::LiveOf as _;
#[cfg(not(feature = "real-hosts"))]
use crate::provider_transition::TransitionsOf as _;
#[cfg(not(feature = "real-hosts"))]
use alondra_store_sqlite::AsSqlite as _;
use crate::sdk_owner::SdkOwners as _;
use super::*;
#[cfg(not(feature = "real-hosts"))]
use alondra_engine_admission::AdmissionOf as _;
use alondra_core::accounts::Provider;
#[cfg(not(feature = "real-hosts"))]
use alondra_core::accounts::AccountId;
#[cfg(feature = "real-hosts")]
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
#[cfg(feature = "real-hosts")]
use crate::host_fixtures::runfile;
use super::fixtures::*;
#[cfg(not(feature = "real-hosts"))]
use super::step_fixtures::{instruct, tell};
#[cfg(feature = "real-hosts")]
use super::step_fixtures::{archived_receipt_after_an_empty_successor, host_announcement, survivors, test_process_holding};
use crate::sdk_owner::fixtures::codex::*;
use crate::sdk_owner::fixtures::codex::launch;

#[cfg(not(feature = "real-hosts"))]
#[path = "codex_release_tests.rs"]
mod release;

#[test]
fn a_transcript_line_still_being_written_is_read_once_its_newline_lands() {
    let slice = Slice::new();
    let trace = slice._home.join("codex-transcript");
    std::fs::write(&trace, "{\"method\":\"thread/start\"}\n{\"method\":\"thread/resume\",\"params\":{\"threadId\":\"thr").unwrap();
    assert_eq!(transcript(&trace), [serde_json::json!({"method": "thread/start"})]);
    std::io::Write::write_all(&mut std::fs::OpenOptions::new().append(true).open(&trace).unwrap(), b"ead-1\"}}\n").unwrap();
    assert_eq!(resumed_threads(&trace).len(), 1);
}

#[cfg(not(feature = "real-hosts"))]
#[test]
fn reopening_codex_with_a_retained_mapping_but_a_missing_rollout_starts_a_clean_thread() {
    let slice = Slice::new();
    let trace = configured(&slice, "complete");
    let mut original = launch(&slice);
    slice.settle(&mut original);
    let old_node = original.agent().clone();
    let native = slice.domain.state().unwrap().lifecycle_journal[&TaskId::from(TASK)].iter().rev().find_map(|record| match record {
        LifecycleRecord::Admitted { execution: Some(execution), .. } => Some(execution.clone()), _ => None,
    }).unwrap();
    slice.run(&user(), "cancel-codex-rollout", Command::CancelTask { task_id: TASK.into(), reason: None });
    original.stop().unwrap();
    drop(original);
    slice.run(&system(), "close-codex-rollout", Command::RecordNodeEnd {
        task_id: TASK.into(), end: NodeEnd::Closed, agent_id: Some(old_node.clone()),
    });
    slice.run(&user(), "reopen-codex-rollout", Command::ReopenTask { task_id: TASK.into() });
    let input = slice.domain.state().unwrap().pending_reopening(&TASK.into()).unwrap().to_owned();
    let positive = prepare_reopening(&*slice.domain, &slice.backend, &TASK.into(), Provider::Codex,
        &AccountId::default_account(), &slice.worktree, input.clone(), true).unwrap();
    assert!(positive.recovery.is_some(), "the managed identity, mapping, directory and native rollout originally prove recovery");
    let metadata = slice._home.join(".codex/sessions/fake-thread-00000000-0000-4000-8000-000000000001.json");
    let retained: serde_json::Value = serde_json::from_slice(&std::fs::read(metadata).unwrap()).unwrap();
    std::fs::remove_file(retained["path"].as_str().unwrap()).unwrap();
    alondra_engine_doubles::accounts::of(slice.domain.ports()).lose_codex_threads();
    std::fs::write(slice._home.join("codex-native.account.json"), serde_json::to_vec(&serde_json::json!({
        "missingRollout": true, "freshThreadId": "00000000-0000-4000-8000-000000000002",
    })).unwrap()).unwrap();
    let reopening = prepare_reopening(&*slice.domain, &slice.backend, &TASK.into(), Provider::Codex,
        &AccountId::default_account(), &slice.worktree, input, true).unwrap();
    assert!(reopening.recovery.is_none(), "a mapping alone cannot prove the missing native thread");
    let mission = "Publish the release notes with the original mission after the native rollout disappeared.";
    let options = LaunchOptions { provider: Provider::Codex, model: Some("fixture-model".into()), effort: Some("high".into()), selection: Some(selection()), ..LaunchOptions::default() };
    let mut replacement = start_bound(slice.domain.clone(), &slice.backend, Launch {
        task: TASK.into(), name: "Reopened Codex release notes".into(), directory: slice.worktree.display().to_string(),
        prompt: mission.into(), plugin: slice.plugin.clone(), options, model: None, account: AccountId::default_account(),
    }, alondra_provider_codex::capabilities(), None, Some(reopening)).unwrap();
    slice.settle(&mut replacement);
    let state = slice.domain.state().unwrap();
    assert_ne!(replacement.agent(), &old_node);
    assert_ne!(state.lifecycle_of(&TASK.into()).unwrap().execution().unwrap().conversation().as_str(), native.conversation);
    assert_eq!(state.lifecycle_of(&TASK.into()).unwrap().execution().unwrap().generation(), 2);
    let requests = transcript(&trace);
    assert_eq!(requests.iter().filter(|request| request["method"] == "thread/start").count(), 2, "the original thread and exactly one clean replacement");
    assert!(!requests.iter().any(|request| request["method"] == "thread/resume"), "the missing rollout is never offered to a failing resume");
    assert_eq!(requests.iter().filter(|request| request["method"] == "turn/start" && request["params"]["input"][0]["text"] == mission).count(), 1);
    assert!(requests.iter().any(|request| request["method"] == "turn/start"
        && request["params"]["threadId"] == "00000000-0000-4000-8000-000000000002"), "the replacement starts a different native thread");
    assert!(slice.domain.store.lock().unwrap().start_retries().unwrap().is_empty());
    replacement.stop().unwrap();
}


#[cfg(not(feature = "real-hosts"))]
#[test]
fn a_codex_node_uses_the_real_owner_store_and_commits_final_public_context_before_ack() {
    let slice = Slice::new();
    let trace = configured(&slice, "complete");
    let acknowledgements = watch_acknowledgements(&slice);
    let mut driver = launch(&slice);
    slice.settle(&mut driver);
    let state = slice.domain.state().unwrap();
    let task = &state.tasks[&TaskId::from(TASK)];
    assert_eq!(task.provider, Provider::Codex);
    assert_eq!(task.selection.as_ref(), Some(&selection()), "the model/account intent commits with its execution admission");
    assert!(!task.over(), "native turn completion cannot complete an Alondra task");
    assert!(!acknowledgements.lock().unwrap().is_empty());
    let native = transcript(&trace);
    let turns: Vec<_> = native.iter().filter(|message| message["method"] == "turn/start").collect();
    assert_eq!(turns.len(), 1 + usize::from(alondra_domain::EMPTY_TURN_WAKES), "the task's original input and each of its wakes run once");
    assert_eq!(turns[0]["params"]["input"][0]["text"], "Write the release notes through Codex");
    assert_ne!(turns[0]["params"]["clientUserMessageId"], turns[1]["params"]["clientUserMessageId"]);
    let observer = slice.observer();
    let registered: Vec<(String, serde_json::Value)> = observer.prepare("SELECT input_id,metadata FROM provider_input_metadata WHERE task_id=?1 ORDER BY rowid").unwrap()
        .query_map([TASK], |row| { let bytes: Vec<u8> = row.get(1)?; Ok((row.get(0)?, serde_json::from_slice(&bytes).unwrap())) }).unwrap().map(Result::unwrap).collect();
    assert_eq!(registered.len(), 1 + usize::from(alondra_domain::EMPTY_TURN_WAKES));
    let journal = &state.lifecycle_journal[&TaskId::from(TASK)];
    let wake = journal.iter().find_map(|record| match record { alondra_domain_model::LifecycleRecord::TurnEnded { wake: Some(wake), text, .. } => Some((wake, text)), _ => None }).unwrap();
    assert_eq!(&registered[1].0, wake.0, "the second input is the domain's durable wake");
    assert_eq!(turns[1]["params"]["input"][0]["text"].as_str(), wake.1.as_deref());
    for (index, (input, metadata)) in registered.iter().enumerate() {
        assert_eq!(turns[index]["params"]["clientUserMessageId"], metadata["message_id"]);
        assert_eq!(journal.iter().filter(|record| matches!(record, alondra_domain_model::LifecycleRecord::TurnStarted { input: seen, .. } if seen == input)).count(), 1);
    }
    assert!(Slice::lifecycle(&*slice.domain).pending_inputs().is_empty(), "the native turn acceptance consumed both registered inputs");
    let public: Vec<(String, String)> = observer.prepare("SELECT native_id,content FROM task_context_items WHERE task_id=?1 AND source='assistant'").unwrap()
        .query_map([TASK], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().map(Result::unwrap).collect();
    assert_eq!(public.len(), turns.len());
    assert_ne!(public[0].0, public[1].0, "each native turn contributes its own final item exactly once");
    assert!(public.iter().all(|(_, text)| text == "Codex fixture final answer"), "authoritative final items replace draft deltas");
    assert_eq!(driver.worker.binding().driver(), "codex-app-server");
    driver.stop().unwrap();
}

#[cfg(feature = "real-hosts")]
#[test]
fn a_codex_app_server_survives_owner_and_log_reader_loss_and_adopts_without_reoffering() {
    let slice = Slice::new();
    let trace = configured(&slice, "hold");
    let mut driver = launch(&slice);
    while Slice::lifecycle(&*slice.domain).activity() != ActivityView::Working { driver.observe_written().unwrap(); }
    let group = driver.worker.host_group().unwrap();
    let processes = alondra_process_group::members(group).unwrap();
    assert!(processes.len() >= 2, "the real persistent host and fake native app-server must both be running");
    drop(driver);
    assert!(processes.iter().all(|process| alondra_process_group::alive(process).unwrap()), "losing the owner and its stdout/stderr reader must not terminate native work");
    let restarted = slice.restart();
    let mut adopted = adopt(restarted.clone(), &slice.backend, TASK.into(), Some(&slice.plugin)).unwrap();
    assert_eq!(adopted.worker.stopper().and_then(|stopper| stopper.process_group()), Some(group));
    assert_eq!(owner_generation(&slice.database), 2);
    assert!(processes.iter().all(|process| alondra_process_group::alive(process).unwrap()));
    assert_eq!(transcript(&trace).iter().filter(|message| message["method"] == "initialize").count(), 1, "live adoption cannot create a second native app-server");
    assert_eq!(transcript(&trace).iter().filter(|message| message["method"] == "turn/start").count(), 1, "a handed input is never sent again during adoption");
    adopted.stop().unwrap();
    assert!(processes.iter().all(|process| !alondra_process_group::alive(process).unwrap()));
}

#[cfg(feature = "real-hosts")]
#[test]
#[ignore = "opt-in: explicit pinned Codex CLI, isolated HOME and loopback model double"]
fn an_actual_codex_cli_runs_through_the_real_owner_store_without_real_credentials_or_external_inference() {
    let slice=Slice::new();configured(&slice,"complete");
    let (_model,model_trace,code_home,selected)=native_model_fixture(&slice,None,alondra_engine_doubles::accounts::codex_fixture());
    let acknowledgements = watch_acknowledgements(&slice);
    let mut driver = launch_selected(&slice, selected.clone());
    slice.settle(&mut driver);
    let state = slice.domain.state().unwrap();
    assert_eq!(state.tasks[&TaskId::from(TASK)].provider, Provider::Codex);
    assert!(!state.tasks[&TaskId::from(TASK)].over());
    assert_eq!(state.tasks[&TaskId::from(TASK)].selection.as_ref(), Some(&selected));
    assert!(Slice::lifecycle(&*slice.domain).pending_inputs().is_empty());
    let public: Vec<String> = slice.observer().prepare("SELECT content FROM task_context_items WHERE task_id=?1 AND source='assistant' ORDER BY id").unwrap()
        .query_map([TASK], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(public, ["Native Codex owner/store proof completed.", "Native Codex owner/store proof completed."]);
    let requests = transcript(&model_trace);
    assert_eq!(requests.len(), 2, "one native model request for the task and one for its canonical wake");
    assert!(requests.iter().all(|request| request["model"].as_str() == selected.effective.as_ref().map(|effective| effective.model.model.as_str())));
    assert!(!acknowledgements.lock().unwrap().is_empty());
    assert_synthetic_native_auth(&code_home);
    driver.stop().unwrap();
}

#[cfg(not(feature = "real-hosts"))]
#[test]
fn an_accepted_native_request_stays_pending_until_its_exact_native_user_item_is_observed() {
    let slice = Slice::new();
    let trace = configured(&slice, "accepted_without_consumption");
    let mut driver = launch(&slice);
    while slice.observations_with("alondra/inputAccepted") == 0 { driver.observe_written().unwrap(); }
    let state = slice.domain.state().unwrap();
    assert_eq!(Slice::lifecycle(&*slice.domain).pending_inputs().len(), 1);
    assert!(!state.lifecycle_journal[&TaskId::from(TASK)].iter().any(|record| matches!(record, alondra_domain_model::LifecycleRecord::TurnStarted { .. } | alondra_domain_model::LifecycleRecord::InputConsumed { .. })));
    assert_eq!(transcript(&trace).iter().filter(|message| message["method"] == "turn/start").count(), 1);
    slice.run(&system(), "release-native-user-item", Command::ReadMcpStatus { task_id: TASK.into() });
    driver.step(&|| false).unwrap();
    slice.settle(&mut driver);
    assert!(Slice::lifecycle(&*slice.domain).pending_inputs().is_empty());
    assert_eq!(transcript(&trace).iter().filter(|message| message["method"] == "turn/start").count(), 1 + usize::from(alondra_domain::EMPTY_TURN_WAKES), "the delayed consumption did not reoffer the original; only its canonical wakes follow");
    driver.stop().unwrap();
}

#[cfg(feature = "real-hosts")]
#[test]
fn an_archived_codex_receipt_reconciles_after_a_successor_that_only_attached() {
    let slice = Slice::new();
    let trace = configured(&slice, "complete");
    let mut resumed = archived_receipt_after_an_empty_successor(&slice, launch(&slice));
    slice.settle(&mut resumed);
    let native = transcript(&trace);
    for text in ["Keep the archived receipt", "Continue after the archived receipt"] {
        assert_eq!(native.iter().filter(|message| message["method"] == "turn/start"
            && message["params"]["input"][0]["text"].as_str().is_some_and(|prompt| prompt.ends_with(text))).count(), 1, "{native:?}");
    }
    resumed.stop().unwrap();
}

#[cfg(not(feature = "real-hosts"))]
fn transition_target(slice:&Slice,model:&str,effort:&str)->(alondra_core::model_selection::TaskSelection,alondra_core::model_selection::ModelSelection,String){
    let state=slice.domain.state().unwrap();
    let mut catalog=state.model_catalogs.iter().find(|catalog|catalog.account.provider==Provider::Codex).unwrap().clone();
    let mut changed=false;
    if !catalog.models[0].reasoning_efforts.iter().any(|effort|effort=="low"){catalog.models[0].reasoning_efforts.push("low".into());changed=true;}
    if !catalog.models.iter().any(|model|model.model=="fixture-second"){let mut second=catalog.models[0].clone();second.model="fixture-second".into();second.is_default=false;catalog.models.push(second);changed=true;}
    if changed{slice.run(&system(),"transition-catalog",Command::RecordModelCatalog{catalog});}
    let state=slice.domain.state().unwrap();let task:TaskId=TASK.into();
    let mut intent=state.tasks[&task].selection.clone().unwrap();
    intent.request_model(Some(alondra_core::model_selection::ModelKey{provider:Provider::Codex,model:model.into()}));
    let target=alondra_core::model_selection::ModelSelection{model:intent.requested.clone().unwrap(),reasoning_effort:Some(effort.into()),catalog_revision:"fixture-catalog".into()};
    (intent,target,state.task_selection_stamp(&task).unwrap())
}
#[cfg(not(feature = "real-hosts"))]
fn native_transition_request(slice:&Slice,intent:alondra_core::model_selection::TaskSelection,target:alondra_core::model_selection::ModelSelection,stamp:&str)->serde_json::Value{
    crate::provider_transition::request(&*slice.domain,&user(),&TASK.into(),AccountKey::new(Provider::Codex,AccountId::default_account()),target,intent,"User selected this native model",stamp,||Ok(())).unwrap()
}
#[cfg(not(feature = "real-hosts"))]
#[test]
fn codex_transition_rechecks_authority_and_stale_selection_without_persisting_a_partial_intent(){
    let slice=Slice::new();configured(&slice,"complete");slice.domain.enable_sdk(slice.backend.clone());
    let mut driver=launch(&slice);slice.settle(&mut driver);
    let(intent,target,stamp)=transition_target(&slice,"fixture-second","high");
    let before=slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].selection.clone();
    let error=crate::provider_transition::request(&*slice.domain,&user(),&TASK.into(),AccountKey::new(Provider::Codex,AccountId::default_account()),target.clone(),intent.clone(),"User selected native model",&stamp,||Err(DomainError::new("forbidden","Device authorization was revoked"))).unwrap_err();assert_eq!(error.code,"forbidden");
    let error=crate::provider_transition::request(&*slice.domain,&user(),&TASK.into(),AccountKey::new(Provider::Codex,AccountId::default_account()),target,intent,"User selected native model","stale",||Ok(())).unwrap_err();assert_eq!(error.code,"stale_selection");
    let state=slice.domain.state().unwrap();assert_eq!(state.tasks[&TaskId::from(TASK)].selection,before);assert!(state.tasks[&TaskId::from(TASK)].pending_selection.is_none());
    assert_eq!(slice.observer().query_row("SELECT count(*) FROM provider_transition_steps",[],|row|row.get::<_,i64>(0)).unwrap(),0);
    driver.stop().unwrap();
}
#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_positive_native_model_control_rejection_is_aborted_and_can_be_retried_without_a_new_session() {
    use crate::domain_store::provider_transition::Phase;
    let slice=Slice::new();let trace=configured(&slice,"complete");
    let backend_path=slice._home.join("codex-backend.json");let mut backend:SdkBackend=serde_json::from_slice(&std::fs::read(&backend_path).unwrap()).unwrap();
    backend.native_environment.insert("ALONDRA_FAKE_MODELS".into(),"fixture-model,fixture-second".into());
    let fixture=slice._home.join("model-control-fixture.json");std::fs::write(&fixture,b"{}").unwrap();backend.native_environment.insert("ALONDRA_FAKE_ACCOUNT_FILE".into(),fixture.display().to_string());
    std::fs::write(backend_path,serde_json::to_vec(&backend).unwrap()).unwrap();slice.domain.enable_sdk(slice.backend.clone());
    let mut driver=launch(&slice);slice.settle(&mut driver);let instance=driver.agent.clone();
    let(intent,target,stamp)=transition_target(&slice,"fixture-second","high");native_transition_request(&slice,intent,target.clone(),&stamp);
    std::fs::write(&fixture,br#"{"models":{"data":[{"id":"fixture-model","model":"fixture-model","displayName":"Fixture","isDefault":true,"hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"high","description":"High"}],"defaultReasoningEffort":"high","inputModalities":["text"]}],"nextCursor":null}}"#).unwrap();
    let(pulse,mut changed)=tokio::sync::watch::channel(0_u64);slice.domain.before_owner_publish(move||pulse.send_modify(|count|*count+=1));slice.domain.add_sdk_owner(Owner::spawn(driver));
    assert_eq!(crate::provider_transition::advance(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>),&TASK.into()).await.unwrap(),Phase::Draining);
    while !slice.control_rows().iter().any(|(kind,_,status)|kind=="set_model" && status=="rejected"){changed.changed().await.unwrap();}
    assert_eq!(crate::provider_transition::advance(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>),&TASK.into()).await.unwrap(),Phase::Aborted);
    let state=slice.domain.state().unwrap();let task=&state.tasks[&TaskId::from(TASK)];assert_eq!(task.selection.as_ref().unwrap().requested,Some(target.model.clone()));assert_eq!(task.selection.as_ref().unwrap().effective,selection().effective);assert!(task.pending_selection.is_none());assert_eq!(task.account_key(),AccountKey::native(Provider::Codex));
    assert!(state.interactions.values().any(|notice|notice.body=="native_model_control_rejected" && !notice.blocking));assert!(!crate::provider_transition::holds_execution(&*slice.domain,&TASK.into()));
    std::fs::write(&fixture,b"{}").unwrap();let(intent,target,stamp)=transition_target(&slice,"fixture-second","high");native_transition_request(&slice,intent,target.clone(),&stamp);
    assert_eq!(crate::provider_transition::advance(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>),&TASK.into()).await.unwrap(),Phase::Draining);
    while !slice.control_rows().iter().any(|(kind,_,status)|kind=="set_model" && status=="handed"){changed.changed().await.unwrap();}
    assert_eq!(crate::provider_transition::advance(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>),&TASK.into()).await.unwrap(),Phase::Done);
    let task=slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].clone();assert_eq!(task.agent_id,Some(instance));assert_eq!(task.selection.as_ref().unwrap().effective,Some(target));assert!(task.pending_selection.is_none());
    assert_eq!(transcript(&trace).iter().filter(|message|message["method"]=="initialize").count(),1);slice.domain.stop_sdk_owners();
}

#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn codex_transition_model_is_pending_until_the_exact_native_configuration_receipt(){
    let slice=Slice::new();let trace=configured(&slice,"complete");
    let backend_path=slice._home.join("codex-backend.json");let mut backend:SdkBackend=serde_json::from_slice(&std::fs::read(&backend_path).unwrap()).unwrap();backend.native_environment.insert("ALONDRA_FAKE_MODELS".into(),"fixture-model,fixture-second".into());std::fs::write(backend_path,serde_json::to_vec(&backend).unwrap()).unwrap();
    slice.domain.enable_sdk(slice.backend.clone());let mut driver=launch(&slice);slice.settle(&mut driver);let instance=driver.agent.clone();
    let(intent,target,stamp)=transition_target(&slice,"fixture-second","high");native_transition_request(&slice,intent,target.clone(),&stamp);
    slice.run(&system(),"queued-during-model-change",Command::TellNode{task_id:TASK.into(),text:"Use the configured model for this next input".into(), from_user: false, answers: None});let queued=Slice::lifecycle(&*slice.domain).pending_inputs()[0].as_str().to_owned();
    let (published,mut after_feed)=tokio::sync::watch::channel(false);let weak=Arc::downgrade(&slice.domain);let expected_input=queued.clone();
    slice.on_acknowledge(move||{if let Some(domain)=weak.upgrade() && !Slice::lifecycle(&*domain).is_pending(&alondra_foundation::InputId::new(&expected_input).unwrap()){published.send_replace(true);}});
    let(pulse,mut changed)=tokio::sync::watch::channel(0_u64);slice.domain.before_owner_publish(move||pulse.send_modify(|value|*value+=1));slice.domain.add_sdk_owner(Owner::spawn(driver));
    assert_eq!(crate::provider_transition::advance(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>),&TASK.into()).await.unwrap(),crate::domain_store::provider_transition::Phase::Draining);
    assert_eq!(slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].selection.as_ref().unwrap().effective,selection().effective);
    while !slice.control_rows().iter().any(|(kind,_,status)|kind=="set_model" && status=="handed"){changed.changed().await.unwrap();}
    assert!(Slice::lifecycle(&*slice.domain).is_pending(&alondra_foundation::InputId::new(&queued).unwrap()));
    assert_eq!(crate::provider_transition::advance(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>),&TASK.into()).await.unwrap(),crate::domain_store::provider_transition::Phase::Done);
    while Slice::lifecycle(&*slice.domain).is_pending(&alondra_foundation::InputId::new(&queued).unwrap()){changed.changed().await.unwrap();}
    while !*after_feed.borrow(){after_feed.changed().await.unwrap();}
    assert_eq!(slice.domain.reports().session(&instance.0).unwrap().model.as_deref(),Some("fixture-second"),"the owner feed publishes the native accepted model before acknowledging its consumed input");
    let task=slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].clone();assert_eq!(task.agent_id,Some(instance.clone()));assert!(task.pending_selection.is_none());assert_eq!(task.selection.as_ref().unwrap().effective,Some(target.clone()));
    assert_eq!(LaunchOptions::load(&slice.backend.state_root.join(&instance.0)).unwrap().selection.as_ref().unwrap().effective,Some(target));
    let native=transcript(&trace);assert_eq!(native.iter().filter(|message|message["method"]=="initialize").count(),1);let next=native.iter().find(|message|message["method"]=="turn/start" && message["params"]["input"][0]["text"]=="Use the configured model for this next input").unwrap();assert_eq!(next["params"]["model"],"fixture-second");assert!(native.iter().filter(|message|message["method"]=="turn/start").all(|message|message["params"]["threadId"]==next["params"]["threadId"]));slice.domain.stop_sdk_owners();
}

#[cfg(not(feature = "real-hosts"))]
#[test]
fn codex_active_account_provider_and_unverified_effort_changes_have_no_native_or_durable_effects(){
    let slice=Slice::new();let trace=configured(&slice,"complete");slice.domain.enable_sdk(slice.backend.clone());let mut driver=launch(&slice);slice.settle(&mut driver);
    let before=slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].selection.clone();
    let(intent,target,stamp)=transition_target(&slice,"fixture-model","low");
    let error=crate::provider_transition::request(&*slice.domain,&user(),&TASK.into(),AccountKey::new(Provider::Codex,AccountId::default_account()),target,intent,"Change effort",&stamp,||Ok(())).unwrap_err();assert_eq!(error.code,"unsupported_live_effort");
    let(intent,target,stamp)=transition_target(&slice,"fixture-second","high");
    for account in [AccountKey::new(Provider::Codex,AccountId::parse("other").unwrap()),AccountKey::new(Provider::Claude,AccountId::default_account())]{
        let error=crate::provider_transition::request(&*slice.domain,&user(),&TASK.into(),account,target.clone(),intent.clone(),"Change account",&stamp,||Ok(())).unwrap_err();assert_eq!(error.code,"immutable_account");
    }
    let state=slice.domain.state().unwrap();assert_eq!(state.tasks[&TaskId::from(TASK)].selection,before);assert!(state.tasks[&TaskId::from(TASK)].pending_selection.is_none());
    assert_eq!(slice.observer().query_row("SELECT count(*) FROM provider_transition_steps",[],|row|row.get::<_,i64>(0)).unwrap(),0);assert_eq!(transcript(&trace).iter().filter(|message|message["method"]=="initialize").count(),1);driver.stop().unwrap();
}


#[cfg(not(feature = "real-hosts"))]
#[test]
fn codex_native_token_samples_reach_usage_only_through_the_owner_transaction(){
    let slice=Slice::new();configured(&slice,"complete");
    let path=slice._home.join("codex-backend.json");let mut backend:SdkBackend=serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();backend.native_environment.insert("ALONDRA_FAKE_TOKEN_USAGE".into(),"1".into());std::fs::write(path,serde_json::to_vec(&backend).unwrap()).unwrap();
    let mut driver=launch(&slice);slice.settle(&mut driver);
    let rows:Vec<(String,i64,i64,i64,i64,Option<i64>,bool)>=slice.observer().prepare("SELECT model,input,output,cache_read,cache_write,cost_micros,complete FROM usage_sessions WHERE task_id=?1 AND provider='codex'").unwrap().query_map([TASK],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?,row.get(5)?,row.get(6)?))).unwrap().map(Result::unwrap).collect();
    let wakes=i64::from(alondra_domain::EMPTY_TURN_WAKES);assert_eq!(rows,vec![("codex/fixture-model".into(),20*wakes,10*wakes,0,0,None,false)],"the first unknown baseline is skipped and only the deltas measured after it, one per wake, are attributed, with no invented price");driver.stop().unwrap();
}

#[cfg(not(feature = "real-hosts"))]
#[test]
fn codex_admission_rechecks_billing_and_credential_generation_after_selection(){
    use std::io::Write as _;
    let slice=Slice::new();let trace=configured(&slice,"complete");let selected=selection();
    let skill=slice.plugin.join("skills/alondra/SKILL.md");let mission=std::fs::read(&skill).unwrap();std::fs::remove_file(&skill).unwrap();
    let fifo=std::ffi::CString::new(skill.to_str().unwrap()).unwrap();assert_eq!(unsafe{libc::mkfifo(fifo.as_ptr(),0o600)},0);
    std::thread::scope(|scope|{
        let runner=scope.spawn(||{
            let effective=selected.effective.clone().unwrap();
            start(slice.domain.clone(),&slice.backend,Launch{task:TASK.into(),name:"Billing race".into(),directory:slice.worktree.display().to_string(),prompt:"This task must not start against an unauthorized paid account".into(),plugin:slice.plugin.clone(),options:LaunchOptions{provider:Provider::Codex,model:Some(effective.model.model),effort:effective.reasoning_effort,selection:Some(selected),disallowed_tools:vec![]},model:None,account:AccountId::default_account()})
        });
        let mut writer=std::fs::OpenOptions::new().write(true).open(&skill).unwrap();
        let state=slice.domain.state().unwrap();let mut accounts=state.accounts.clone();let account=accounts.iter_mut().find(|account|account.provider==Provider::Codex && account.id.is_default()).unwrap();account.billing=alondra_core::accounts::AccountBilling::PayPerUse;account.sign_ins+=1;
        slice.run(&system(),"billing-changed-during-configuration",Command::RecordAccounts{accounts,reserve:state.account_reserve});
        writer.write_all(&mission).unwrap();drop(writer);
        match runner.join().unwrap(){Err(error)=>assert!(error.to_string().contains("paid per use") || error.to_string().contains("credentials changed"),"{error}"),Ok(mut driver)=>{driver.stop().unwrap();panic!("a stale subscription decision started against a changed paid account")}}
    });
    assert!(!trace.exists(),"no native process or inference was admitted");assert!(Slice::lifecycle(&*slice.domain).execution().is_none());
}

#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn codex_transition_cancellation_before_source_drain_aborts_without_a_new_native_host(){
    use crate::domain_store::provider_transition::Phase;
    let slice=Slice::new();let trace=configured(&slice,"complete");slice.domain.enable_sdk(slice.backend.clone());
    let mut driver=launch(&slice);slice.settle(&mut driver);
    let(intent,target,stamp)=transition_target(&slice,"fixture-second","high");native_transition_request(&slice,intent,target,&stamp);
    slice.run(&user(),"cancel-during-selection",Command::CancelTask{task_id:TASK.into(), reason: None});
    assert_eq!(crate::provider_transition::advance(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>),&TASK.into()).await.unwrap(),Phase::Aborted);
    assert_eq!(transcript(&trace).iter().filter(|message|message["method"]=="initialize").count(),1);
    assert!(slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].pending_selection.is_none());driver.stop().unwrap();
}


#[cfg(not(feature = "real-hosts"))]
#[test]
fn replacing_a_pending_native_plan_keeps_the_owner_and_its_approved_decision_across_adoption() {
    let slice = Slice::new();
    let trace = configured(&slice, "replace_plan");
    let mut driver = launch(&slice);
    slice.until(&mut driver, |slice| slice.observations_with("turn/completed") == 1);
    let first = Slice::open_decision_cards(&slice.domain).remove(0);
    let execution = Slice::lifecycle(&*slice.domain).execution().cloned().unwrap();
    tell(&slice, &driver, "Revise the plan before I approve it");
    slice.until(&mut driver, |slice| slice.observations_with("turn/completed") == 2);
    let open = Slice::open_decision_cards(&slice.domain);
    assert_eq!(open.len(), 1, "only the revised plan waits for approval");
    let revised = &open[0];
    assert_ne!(revised, &first);
    let state = slice.domain.state().unwrap();
    assert!(state.interactions[&InteractionId::from(first.as_str())].withdrawn);
    assert_eq!(Slice::lifecycle(&*slice.domain).execution(), Some(&execution));
    assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_none());
    slice.answer(revised, Hold::APPROVE, None).unwrap();
    drop(driver);
    let restarted = slice.restart();
    let mut adopted = adopt(restarted.clone(), &slice.backend, TASK.into(), Some(&slice.plugin)).unwrap();
    slice.rest(&mut adopted);
    let state = restarted.state().unwrap();
    let lifecycle = Slice::lifecycle(&*restarted);
    assert_eq!(lifecycle.execution(), Some(&execution));
    assert!(Slice::open_decision_cards(&restarted).is_empty());
    assert!(matches!(state.interactions[&InteractionId::from(revised.as_str())].payload, InteractionPayload::Question { answer: Some(_), .. }));
    assert_eq!(Slice::decision_cards(&restarted).len(), 2, "adoption never presents another plan");
    assert!(open_card(&restarted, HOST_LOST_PREFIX).is_none());
    assert_eq!(transcript(&trace).iter().filter(|message| message["method"] == "initialize").count(), 1, "the native process stayed alive");
    let turns: Vec<_> = transcript(&trace).into_iter().filter(|message| message["method"] == "turn/start").collect();
    assert_eq!(turns.len(), 3 + usize::from(alondra_domain::EMPTY_TURN_WAKES), "two plans, one implementation and the canonical empty-turn wakes");
    assert!(turns.iter().all(|message| !message["params"]["input"][0]["text"].as_str().is_some_and(|text| text.starts_with("Revise the plan using this user feedback:"))), "supersession starts no revision turn");
    let wake = state.lifecycle_journal[&TaskId::from(TASK)].iter().find_map(|record| match record {
        LifecycleRecord::TurnEnded { wake: Some(wake), text, .. } => Some((wake, text)), _ => None,
    }).unwrap();
    assert_eq!(turns[3]["params"]["input"][0]["text"].as_str(), wake.1.as_deref());
    assert!(state.lifecycle_journal[&TaskId::from(TASK)].iter().any(|record| matches!(record,
        LifecycleRecord::TurnStarted { input, .. } if input == wake.0)));
    assert_eq!(transcript(&trace).iter().filter(|message| message["method"] == "turn/start" && message["params"]["input"][0]["text"].as_str().is_some_and(|text| text.starts_with("Implement the plan the user just approved."))).count(), 1);
    adopted.stop().unwrap();
}


#[cfg(feature = "real-hosts")]
#[test]
fn a_legacy_codex_host_finishes_native_work_and_an_approved_plan_before_renewing() {
    let slice = Slice::new();
    let trace = configured(&slice, "replace_plan_with_work");
    let backend_path = slice._home.join("codex-backend.json");
    let current: SdkBackend = serde_json::from_slice(&std::fs::read(&backend_path).unwrap()).unwrap();
    let mut legacy = current.clone();
    legacy.host = runfile("FIXTURE_CODEX_PLAN_LEGACY_HOST");
    legacy.node = legacy.host.clone();
    legacy.host_sha256 = backend::digest(&legacy.host).unwrap();
    legacy.node_sha256 = legacy.host_sha256.clone();
    std::fs::write(&backend_path, serde_json::to_vec(&legacy).unwrap()).unwrap();
    let command_release = slice._home.join("legacy-work-release");
    let implementation_release = slice._home.join("legacy-implementation-release");
    for path in [&command_release, &implementation_release] {
        let path = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    }
    let pid_file = slice._home.join("legacy-work-pid");
    let sidecar = slice._home.join("codex-native.account.json");
    let fixture = serde_json::json!({
        "ownedCommand": {"release": command_release, "pidFile": pid_file},
        "planImplementationRelease": implementation_release,
    });
    std::fs::write(&sidecar, serde_json::to_vec(&fixture).unwrap()).unwrap();
    let mut original = launch(&slice);
    slice.until(&mut original, |slice| slice.observations_with("turn/completed") == 1);
    let group = original.worker.host_group().unwrap();
    let pid: serde_json::Value = serde_json::from_slice(&std::fs::read(&pid_file).unwrap()).unwrap();
    let child = alondra_process_group::members(group).unwrap().into_iter()
        .find(|member| member.pid == pid["pid"].as_i64().unwrap() as i32).unwrap();
    assert!(alondra_process_group::alive(&child).unwrap());
    assert!(!original.worker.supports_plan_supersession());
    drop(original);
    // The manifest release string is unchanged: support comes from hello, not a version guess.
    std::fs::write(&backend_path, serde_json::to_vec(&current).unwrap()).unwrap();
    let restarted = slice.restart();
    restarted.enable_sdk(slice.backend.clone());
    let mut adopted = slice.take_over(&restarted);
    let revise: crate::domain_messages::MessageBody = serde_json::from_value(serde_json::json!({"text": "Revise the plan before I approve it"})).unwrap();
    tokio::runtime::Runtime::new().unwrap()
        .block_on(crate::domain_messages::deliver(&*restarted, &slice._home, &user(), "Alice", adopted.agent(), revise, true))
        .unwrap();
    while slice.observations_with("turn/completed") < 2 {
        adopted.step(&|| false).unwrap();
    }
    let cards = Slice::open_decision_cards(&restarted);
    assert_eq!(cards.len(), 1);
    let newest = InteractionId::from(cards[0].as_str());
    let status_reads = || slice.control_rows().iter().filter(|(kind, _, status)| kind == "mcp_status" && status == "handed").count();
    let before_reads = status_reads();
    let state = restarted.state().unwrap();
    restarted.execute_as_system(envelope(&state, "legacy-status-behind-supersession", Command::ReadMcpStatus { task_id: TASK.into() })).unwrap();
    while status_reads() == before_reads { adopted.step(&|| false).unwrap(); }
    assert!(!adopted.moves_to_this_release);
    assert!(alondra_process_group::alive(&child).unwrap(), "the command survives adoption and the deferred response");
    assert!(transcript(&trace).iter().filter(|message| message["method"] == "turn/start").all(|message|
        !message["params"]["input"][0]["text"].as_str().unwrap().starts_with("Revise the plan using this user feedback:")));
    // Let the command finish naturally. Its owned continuation still prevents a host move.
    std::fs::write(&command_release, b"done\n").unwrap();
    while slice.observations_with("Work completed naturally") == 0 { adopted.step(&|| false).unwrap(); }
    let before_reads = status_reads();
    let state = restarted.state().unwrap();
    restarted.execute_as_system(envelope(&state, "legacy-status-while-plan-pending", Command::ReadMcpStatus { task_id: TASK.into() })).unwrap();
    while status_reads() == before_reads { adopted.step(&|| false).unwrap(); }
    assert!(!adopted.moves_to_this_release, "the current unanswered plan prevents a move even after native work ends");
    assert!(!alondra_process_group::alive(&child).unwrap());
    let state = restarted.state().unwrap();
    assert!(!state.interactions[&newest].withdrawn);
    assert!(matches!(state.interactions[&newest].payload, InteractionPayload::Question { answer: None, .. }));
    answer(&restarted, &newest, Hold::APPROVE);
    while slice.observations_with("alondra/planContinuationAccepted") == 0 { adopted.step(&|| false).unwrap(); }
    while Slice::lifecycle(&*restarted).activity() != ActivityView::Working { adopted.step(&|| false).unwrap(); }
    let before_reads = status_reads();
    let state = restarted.state().unwrap();
    restarted.execute_as_system(envelope(&state, "legacy-status-during-implementation", Command::ReadMcpStatus { task_id: TASK.into() })).unwrap();
    while status_reads() == before_reads { adopted.step(&|| false).unwrap(); }
    assert!(!adopted.moves_to_this_release, "the implementation root turn still runs on the legacy host");
    let approved = restarted.state().unwrap();
    // Cold inference after the move produces no new plan; this test judges retained approvals.
    let mut completed = fixture;
    completed["turnMode"] = serde_json::json!("complete");
    std::fs::write(&sidecar, serde_json::to_vec(&completed).unwrap()).unwrap();
    std::fs::write(&implementation_release, b"done\n").unwrap();
    while !adopted.moves_to_this_release { adopted.step(&|| false).unwrap(); }
    assert!(Slice::lifecycle(&*restarted).turn().is_none());
    assert!(open_card(&restarted, HOST_LOST_PREFIX).is_none());
    let controls = std::mem::take(&mut adopted.controls);
    let mut renewed = adopted.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap();
    assert!(alondra_process_group::members(group).unwrap().iter().all(|member| member.zombie), "the legacy host and its app-server ended before a host of this release took the same thread");
    renewed.controls.extend(controls);
    slice.rest(&mut renewed);
    let state = restarted.state().unwrap();
    assert_eq!(state.interactions[&newest], approved.interactions[&newest]);
    assert_eq!(state.checklists, approved.checklists);
    assert_eq!(Slice::decision_cards(&restarted).len(), 2, "the answered plan is never presented again");
    assert!(open_card(&restarted, HOST_LOST_PREFIX).is_none());
    let next: crate::domain_messages::MessageBody = serde_json::from_value(serde_json::json!({"text": "Report what the implementation changed"})).unwrap();
    tokio::runtime::Runtime::new().unwrap()
        .block_on(crate::domain_messages::deliver(&*restarted, &slice._home, &user(), "Alice", renewed.agent(), next, true))
        .unwrap();
    slice.rest(&mut renewed);
    assert_eq!(Slice::decision_cards(&restarted).len(), 2, "the renewed host presents no plan again");
    assert_eq!(transcript(&trace).iter().filter(|message| message["method"] == "initialize").count(), 2);
    let resumes: Vec<_> = transcript(&trace).into_iter().filter(|message| message["method"] == "thread/resume").collect();
    assert_eq!(resumes.len(), 1);
    assert_eq!(resumes[0]["params"]["threadId"], "00000000-0000-4000-8000-000000000001");
    assert!(transcript(&trace).iter().filter(|message| message["method"] == "turn/start").all(|message|
        !message["params"]["input"][0]["text"].as_str().unwrap().starts_with("Revise the plan using this user feedback:")));
    renewed.stop().unwrap();
}

#[cfg(not(feature = "real-hosts"))]
#[test]
fn a_codex_plan_approved_after_its_turn_ended_commits_the_new_turn_under_the_same_owner() {
    let slice = Slice::new();
    let trace = configured(&slice, "plan");
    let mut driver = launch(&slice);
    slice.until(&mut driver, |slice| slice.observations_with("turn/completed") == 1);
    let cards = Slice::open_decision_cards(&slice.domain);
    assert_eq!(cards.len(), 1);
    let card = &cards[0];
    let state = slice.domain.state().unwrap();
    let epoch = state.lifecycle_journal[&TaskId::from(TASK)].iter().find_map(|record| match record {
        LifecycleRecord::DecisionAsked { epoch, .. } => Some(*epoch), _ => None,
    }).unwrap();
    assert!(state.interactions[&InteractionId::from(card.as_str())].card.content.as_ref().is_some_and(|content| serde_json::to_value(&content.kind).unwrap() == serde_json::json!("plan")));
    let owner = driver.agent().clone();
    let original_execution = Slice::lifecycle(&*slice.domain).execution().cloned().unwrap();
    let before = transcript(&trace);
    let first_turns: Vec<_> = before.iter().filter(|message| message["method"] == "turn/start").collect();
    assert_eq!(first_turns.len(), 1, "the original plan cannot start its implementation before approval");
    let original_thread = first_turns[0]["params"]["threadId"].clone();
    slice.answer(card, Hold::APPROVE, None).unwrap();
    while driver.pending_controls() > 0 || driver.pending_permits() > 0 || driver.waits_for_host() {
        driver.step(&|| false).unwrap();
    }
    let state = slice.domain.state().unwrap();
    let journal = &state.lifecycle_journal[&TaskId::from(TASK)];
    assert_eq!(journal.iter().filter(|record| matches!(record, LifecycleRecord::DecisionSettled { epoch: found } if *found == epoch)).count(), 1);
    assert_eq!(journal.iter().filter(|record| matches!(record, LifecycleRecord::TurnUnprompted { .. })).count(), 1);
    assert_eq!(slice.observations_with("alondra/planContinuationAccepted"), 1);
    assert_eq!(journal.iter().filter(|record| matches!(record, LifecycleRecord::DecisionContinued { epoch: found } if *found == epoch)).count(), 1,
        "Core canonically continues this exact approved epoch once");
    let original_turn = journal.iter().find_map(|record| match record { LifecycleRecord::TurnEnded { turn, .. } => Some(turn.as_str()), _ => None }).unwrap();
    let approved_turn = journal.iter().find_map(|record| match record { LifecycleRecord::TurnUnprompted { turn } => Some(turn.as_str()), _ => None }).unwrap();
    let observer = slice.observer();
    let mut records = observer.prepare("SELECT event FROM lifecycle_events WHERE task_id=?1 AND json_extract(event,'$.kind')='runtime' ORDER BY revision").unwrap();
    let events: Vec<serde_json::Value> = records.query_map([TASK], |row| row.get::<_, String>(0)).unwrap()
        .map(|row| serde_json::from_str(&row.unwrap()).unwrap()).collect();
    let cursor_of = |kind: &str, field: &str, identity: &str| {
        let matching: Vec<_> = events.iter().filter(|event| event["data"]["fact"]["kind"] == kind && event["data"]["fact"]["data"][field].as_str() == Some(identity)).collect();
        assert_eq!(matching.len(), 1, "exactly one committed {kind} for this native plan identity");
        matching[0]["data"]["cursor"].as_u64().unwrap()
    };
    let callback = alondra_domain::decision_callback(original_execution.generation(), epoch);
    let continuation = alondra_domain::decision_continuation(original_execution.generation(), epoch);
    let ended = cursor_of("turn_ended", "turn", original_turn);
    let started = cursor_of("turn_started", "turn", approved_turn);
    let settled = cursor_of("callback_settled", "callback", callback.as_str());
    let continued = cursor_of("continuation_consumed", "continuation", continuation.as_str());
    assert_eq!((started, settled, continued), (ended + 1, ended + 2, ended + 3),
        "immutable committed boundaries prove exactly three native moves: new turn, canonical settlement, canonical continuation");
    let lifecycle = Slice::lifecycle(&*slice.domain);
    assert_eq!(lifecycle.activity(), ActivityView::Resting, "no decision continuation may keep the owner waiting after the implementation turn ended");
    assert_eq!(lifecycle.execution(), Some(&original_execution));
    let native = transcript(&trace);
    assert_eq!(native.iter().filter(|message| message["method"] == "initialize").count(), 1);
    let turns: Vec<_> = native.iter().filter(|message| message["method"] == "turn/start").collect();
    assert!(turns.iter().all(|message| message["params"]["threadId"] == original_thread));
    assert_eq!(turns.iter().filter(|message| message["params"]["input"][0]["text"].as_str().is_some_and(|text| text.starts_with("Implement the plan the user just approved."))).count(), 1);
    assert_eq!(driver.agent(), &owner);
    assert!(Slice::lifecycle(&*slice.domain).pending_inputs().is_empty());
    assert!(!state.tasks[&TaskId::from(TASK)].over());
    driver.stop().unwrap();
}

#[cfg(not(feature = "real-hosts"))]
#[test]
fn requesting_plan_mode_keeps_one_durable_next_turn_input_across_native_replays() {
    let slice=Slice::new();configured(&slice,"complete");slice.domain.enable_sdk(slice.backend.clone());
    let mut driver=launch(&slice);slice.settle(&mut driver);
    let capability=slice.domain.bind_agent(&driver.agent.0).unwrap();
    let bearer=capability.expose_for_child_environment();
    assert!(Slice::lifecycle(&*slice.domain).pending_inputs().is_empty());
    let first_result=slice.domain.request_plan_mode(bearer,&TASK.into(),"ab12").unwrap();
    let first:Vec<_>=Slice::lifecycle(&*slice.domain).pending_inputs().iter().map(|input|input.as_str().to_owned()).collect();assert_eq!(first.len(),1);
    assert_eq!(slice.domain.request_plan_mode(bearer,&TASK.into(),"ab12").unwrap(),first_result,"a replay keeps its exact committed result");
    slice.domain.request_plan_mode(bearer,&TASK.into(),"ab13").unwrap();
    let again:Vec<_>=Slice::lifecycle(&*slice.domain).pending_inputs().iter().map(|input|input.as_str().to_owned()).collect();assert_eq!(again,first,"retry and already-active plan mode do not duplicate its continuation");
    let body:String=slice.observer().query_row("SELECT body FROM lifecycle_inputs WHERE task_id=?1 AND input_id=?2",rusqlite::params![TASK,first[0]],|row|row.get(0)).unwrap();assert!(body.contains("Alondra has enabled plan mode"));
    assert!(slice.domain.request_plan_mode(bearer,&"another-task".into(),"ab14").is_err());driver.stop().unwrap();
}

#[cfg(not(feature = "real-hosts"))]
#[test]
fn codex_managed_child_keeps_work_after_parent_turn_and_queues_one_durable_continuation(){
    let slice=Slice::new();let trace=configured(&slice,"child");let mut driver=launch(&slice);
    while Slice::lifecycle(&*slice.domain).turn().is_some() || Slice::lifecycle(&*slice.domain).activity()!=alondra_domain::ActivityView::OwnWork{advance(&mut driver)}
    assert!(Slice::lifecycle(&*slice.domain).pending_inputs().is_empty());assert!(Slice::lifecycle(&*slice.domain).cards().is_empty(),"a child plan cannot open the task's global plan approval");assert_eq!(transcript(&trace).iter().filter(|message|message["method"]=="turn/start").count(),1);
    slice.run(&system(),"complete-managed-child",Command::ReadMcpStatus{task_id:TASK.into()});
    while driver.pending_controls()>0 || driver.pending_permits()>0 || driver.waits_for_host(){driver.step(&||false).unwrap();}
    let state=slice.domain.state().unwrap();let journal=&state.lifecycle_journal[&TaskId::from(TASK)];
    let wakes:Vec<_>=journal.iter().filter_map(|record|match record{LifecycleRecord::Told{input,text:Some(text),..} if text.starts_with("Managed native work finished.")=>Some(input),_=>None}).collect();assert_eq!(wakes.len(),1);
    assert_eq!(journal.iter().filter(|record|matches!(record,LifecycleRecord::TurnStarted{input,..} if input==wakes[0])).count(),1);
    assert!(journal.iter().any(|record|matches!(record,LifecycleRecord::WorkStarted{work,..} if work.contains("spawn-child"))));assert!(journal.iter().any(|record|matches!(record,LifecycleRecord::WorkContinued{..})));
    assert_ne!(Slice::lifecycle(&*slice.domain).activity(),alondra_domain::ActivityView::OwnWork);driver.stop().unwrap();
}

// Codex ends a turn with a Code Mode script still waiting on a tool and advances the script only in
// a later turn: the node rests instead of owning that tool for good.
#[cfg(not(feature = "real-hosts"))]
#[test]
fn a_turn_that_ends_while_its_script_waits_on_a_tool_leaves_the_node_resting(){
    let slice=Slice::new();configured(&slice,"paused_cell");let mut driver=launch(&slice);
    let ended=|slice:&Slice|slice.domain.state().unwrap().lifecycle_journal[&TaskId::from(TASK)].iter().any(|record|matches!(record,LifecycleRecord::TurnEnded{..}));
    while !ended(&slice) || driver.pending_permits()>0 {advance(&mut driver)}
    let state=slice.domain.state().unwrap();let journal=&state.lifecycle_journal[&TaskId::from(TASK)];
    let paused=journal.iter().find_map(|record|match record{LifecycleRecord::WorkStarted{work,..} if work.contains("exec-paused")=>Some(work.clone()),_=>None}).expect("the script's tool started as work");
    assert!(journal.iter().any(|record|matches!(record,LifecycleRecord::WorkEnded{work,..} if *work==paused)),"the tool still open at the end of its turn ended with it");
    assert_ne!(Slice::lifecycle(&*slice.domain).activity(),alondra_domain::ActivityView::OwnWork);
    driver.stop().unwrap();
}

#[cfg(not(feature = "real-hosts"))]
#[test]
fn repeated_same_email_reauthentication_keeps_the_same_native_session_but_identity_replacement_refuses_new_input(){
    use alondra_core::accounts::AccountState;
    let slice=Slice::new();let trace=configured(&slice,"complete");
    let publish=|email:&str,signed_in:bool,id:&str|{
        let state=slice.domain.state().unwrap();let mut accounts=state.accounts.clone();let account=accounts.iter_mut().find(|account|account.provider==Provider::Codex && account.id.is_default()).unwrap();
        account.email=Some(email.into());account.state=if signed_in{AccountState::SignedIn}else{AccountState::SignedOut};
        slice.run(&system(),id,Command::RecordAccounts{accounts,reserve:state.account_reserve});
    };
    publish("first@example.test",true,"native-first-identity");
    // Catalog belongs to this native account, independently of its authentication counter.
    let state=slice.domain.state().unwrap();let catalog=state.model_catalogs.iter().find(|catalog|catalog.account.provider==Provider::Codex).unwrap().clone();
    slice.run(&system(),"native-first-catalog",Command::RecordModelCatalog{catalog});
    let mut driver=launch(&slice);slice.settle(&mut driver);let original=driver.worker.host_group();let original_execution=Slice::lifecycle(&*slice.domain).execution().unwrap().clone();
    for round in [1,2]{
        publish("first@example.test",false,&format!("native-logout-{round}"));publish("FIRST@example.test",true,&format!("native-reauth-{round}"));
        instruct(&*slice.domain,&format!("Continue the same cached session after reauthentication {round}"));slice.settle(&mut driver);
        assert_eq!(driver.worker.host_group(),original);assert_eq!(Slice::lifecycle(&*slice.domain).execution(),Some(&original_execution));
    }
    let before=transcript(&trace).iter().filter(|request|request["method"]=="turn/start").count();
    publish("replacement@example.test",true,"native-replaced-identity");instruct(&*slice.domain,"This input must remain queued for explicit user recovery");
    let error=driver.step_once(&||false,tokio::time::Instant::now()).unwrap_err();assert!(error.to_string().contains("different known identity"),"{error}");
    assert_eq!(transcript(&trace).iter().filter(|request|request["method"]=="turn/start").count(),before);
    assert!(!Slice::lifecycle(&*slice.domain).pending_inputs().is_empty());assert_eq!(driver.worker.host_group(),original);
    driver.stop().unwrap();
}


#[cfg(not(feature = "real-hosts"))]
fn disabled_codex_waiting_for_native_capacity() -> (Slice, Driver, PathBuf, alondra_foundation::ExecutionStamp, InteractionId) {
    use alondra_core::accounts::{AccountState, ProviderAccount};
    let slice = Slice::new();
    configured(&slice, "quota");
    slice.domain.enable_sdk(slice.backend.clone());
    let mut config = alondra_core::accounts::AccountsConfig::fresh(); config.connect(Provider::Codex);
    config.codex = vec![ProviderAccount::implicit_default(), ProviderAccount { id: AccountId::parse("spare").unwrap(), name: "Spare".into(), enabled: true, billing: Default::default() }];
    std::fs::write(alondra_core::options::path_in(&slice._home), config.to_toml()).unwrap();
    let state = slice.domain.state().unwrap(); let mut accounts = state.accounts.clone();
    let account = accounts.iter_mut().find(|account| account.provider == Provider::Codex && account.id.is_default()).unwrap();
    account.email = Some("first@example.test".into()); account.native_identity = Some("fixture-workspace".into());
    accounts.push(alondra_core::accounts::AccountStatus { antigravity: None, provider: Provider::Codex, id: AccountId::parse("spare").unwrap(), name: "Spare".into(), state: AccountState::SignedOut,
        native_identity: None, email: None, plan: None, billing: Default::default(), sign_ins: 0, profile: None });
    slice.run(&system(), "current-codex-known-identity", Command::RecordAccounts { accounts, reserve: state.account_reserve });
    slice.run(&system(), "current-codex-configuration", Command::RecordAccountConfiguration {
        order: config.ordered_accounts().into_iter().map(|(key, _)| key).collect(), version: alondra_core::accounts::config_version(&config) });
    let mut driver = launch(&slice); slice.settle(&mut driver);
    let state = slice.domain.state().unwrap(); let task = TaskId::from(TASK);
    let held = state.claude_held().into_iter().find(|held| held.task == task && held.provider == Provider::Codex && held.hold == alondra_domain_model::ProviderHold::Usage).expect("the actual native quota result held the existing node");
    let execution = state.lifecycle_of(&task).unwrap().execution().unwrap().clone();
    crate::accounts::change_for_provider(&*slice.domain, &slice._home, &user(), Provider::Codex,
        &alondra_core::accounts::AccountChange::Disable { account: AccountId::default_account() }).unwrap();
    slice.run(&system(), "current-codex-past-native-limit", Command::RecordAccountUsage {
        provider: Provider::Codex, account: AccountId::default_account(), at: 1, day: "2026-10-26".into(),
        reading: alondra_core::usage::UsageReading { plan: None, complete: false, windows: vec![alondra_core::usage::WindowReading {
            kind: alondra_core::usage::WindowKind::Other("codex:account:limit".into()), used: alondra_core::usage::Share::NONE, exhausted: true, resets_at: None }] } });
    let sidecar = slice._home.join("codex-native.account.json");
    std::fs::write(&sidecar, serde_json::to_vec(&serde_json::json!({"trace":true})).unwrap()).unwrap();
    (slice, driver, sidecar, execution, held.card)
}

#[cfg(not(feature = "real-hosts"))]
fn assert_no_native_inference_from_account_probe(slice: &Slice, sidecar: &Path) {
    assert!(!alondra_engine_doubles::accounts::of(slice.domain.ports()).codex_probes().is_empty(), "the account was probed");
    let calls = transcript(&PathBuf::from(format!("{}.calls", sidecar.display())));
    assert!(calls.iter().all(|request| !matches!(request["method"].as_str(), Some("turn/start" | "thread/start" | "thread/resume"))), "a recovery probe is native metadata, never an inference or session transfer");
}

#[cfg(not(feature = "real-hosts"))]
#[test]
fn a_disabled_existing_codex_node_recovers_from_real_native_capacity_without_becoming_new_work_eligible() {
    use alondra_core::accounts::AccountState;
    let (slice, mut driver, sidecar, execution, card) = disabled_codex_waiting_for_native_capacity();
    assert!(crate::accounts::probe_current_codex(&*slice.domain, &TASK.into(), Some(alondra_domain_model::ProviderHold::Usage)).unwrap());
    let state = slice.domain.state().unwrap(); let key = AccountKey::native(Provider::Codex);
    let account = state.accounts.iter().find(|account| account.provider == key.provider && account.id == key.account).unwrap();
    assert_eq!(account.state, AccountState::Disabled);
    assert!(!alondra_core::usage::eligible_account_keys(&state.account_order, &state.accounts, &state.account_usage, alondra_core::now_millis()).contains(&key));
    assert!(state.interactions[&card].withdrawn);
    assert!(state.claude_held().iter().all(|held| held.task != TaskId::from(TASK)));
    assert_eq!(state.lifecycle_of(&TASK.into()).unwrap().execution(), Some(&execution));
    assert_eq!(state.tasks[&TaskId::from(TASK)].account_key(), key);
    assert_no_native_inference_from_account_probe(&slice, &sidecar);
    let host = driver.worker.host_group();
    std::fs::write(&sidecar, serde_json::to_vec(&serde_json::json!({"trace":true,"turnMode":"complete"})).unwrap()).unwrap();
    slice.settle(&mut driver);
    assert_eq!(driver.worker.host_group(), host, "recovery continues in the original host");
    assert_eq!(Slice::lifecycle(&*slice.domain).execution(), Some(&execution));
    let calls = transcript(&PathBuf::from(format!("{}.calls", sidecar.display())));
    assert!(calls.iter().any(|request| request["method"] == "turn/start"), "the real owner delivered the existing task's continuation");
    assert!(calls.iter().all(|request| !matches!(request["method"].as_str(), Some("thread/start" | "thread/resume"))), "an existing disabled node never creates or transfers its native conversation");
    driver.stop().unwrap();
}

#[cfg(not(feature = "real-hosts"))]
#[test]
fn an_existing_codex_probe_records_a_real_workspace_replacement_without_publishing_quota_models_or_resuming() {
    use alondra_core::accounts::AccountState;
    let (slice, mut driver, sidecar, execution, card) = disabled_codex_waiting_for_native_capacity();
    let generation = crate::accounts::generation_provider(&slice.domain.state().unwrap(), &AccountKey::native(Provider::Codex));
    let mut replaced = alondra_engine_doubles::accounts::codex_fixture();
    replaced.workspace_id = Some("replacement-workspace".into());
    replaced.rate_limits = Some(serde_json::json!({"accountId":"replacement-workspace","ordinaryUsageAllowed":true,"rateLimits":null}));
    alondra_engine_doubles::accounts::of(slice.domain.ports()).answer_every_codex(Ok(replaced));
    assert!(crate::accounts::probe_current_codex(&*slice.domain, &TASK.into(), Some(alondra_domain_model::ProviderHold::Usage)).unwrap_err().contains("original managed account and workspace"));
    let state = slice.domain.state().unwrap(); let key = AccountKey::native(Provider::Codex);
    let account = state.accounts.iter().find(|account| account.provider == key.provider && account.id == key.account).unwrap();
    assert_eq!(account.state, AccountState::Disabled); assert_eq!(account.native_identity.as_deref(), Some("replacement-workspace"));
    assert_eq!(crate::accounts::generation_provider(&state, &key), generation + 1);
    assert!(state.model_catalogs.iter().all(|catalog| catalog.account != key));
    assert!(state.account_usage.iter().all(|usage| usage.provider != key.provider || usage.account != key.account));
    assert!(!state.interactions[&card].withdrawn); assert!(state.interactions[&card].card.cause.is_some());
    assert_eq!(state.lifecycle_of(&TASK.into()).unwrap().execution(), Some(&execution));
    assert_no_native_inference_from_account_probe(&slice, &sidecar);
    driver.stop().unwrap();
}

#[cfg(not(feature = "real-hosts"))]
#[test]
fn an_existing_codex_probe_never_turns_new_api_key_billing_into_paid_authorization() {
    use alondra_core::accounts::{AccountBilling, AccountState};
    let (slice, mut driver, sidecar, execution, card) = disabled_codex_waiting_for_native_capacity();
    let before = slice.domain.state().unwrap();
    let mut api_key = alondra_engine_doubles::accounts::codex_fixture();
    (api_key.account_type, api_key.pay_per_use, api_key.workspace_id, api_key.email, api_key.plan) = (Some("apiKey".into()), true, None, None, None);
    alondra_engine_doubles::accounts::of(slice.domain.ports()).answer_every_codex(Ok(api_key));
    assert!(crate::accounts::probe_current_codex(&*slice.domain, &TASK.into(), Some(alondra_domain_model::ProviderHold::Usage)).is_err());
    let state = slice.domain.state().unwrap(); let key = AccountKey::native(Provider::Codex);
    let account = state.accounts.iter().find(|account| account.provider == key.provider && account.id == key.account).unwrap();
    assert_eq!(account.state, AccountState::Disabled); assert_eq!(account.billing, AccountBilling::PayPerUse);
    assert_eq!(state.account_usage, before.account_usage, "a billing-mode change does not prove quota capacity or a new known identity");
    assert!(state.model_catalogs.iter().all(|catalog| catalog.account != key));
    assert!(!state.interactions[&card].withdrawn);
    assert_eq!(state.tasks[&TaskId::from(TASK)].selection.as_ref().unwrap().paid_account_grant, None);
    assert_eq!(state.lifecycle_of(&TASK.into()).unwrap().execution(), Some(&execution));
    assert_no_native_inference_from_account_probe(&slice, &sidecar);
    driver.stop().unwrap();
}

// A Codex turn that ends well proves the provider takes work again: the limit marker it left
// earlier, without a reset, no longer holds the account.
#[cfg(not(feature = "real-hosts"))]
#[test]
fn a_codex_turn_that_ends_well_clears_an_earlier_limit_marker(){
    let slice=Slice::new();configured(&slice,"complete");let mut driver=launch(&slice);slice.settle(&mut driver);
    slice.run(&system(),"earlier-native-limit",Command::RecordAccountUsage{provider:Provider::Codex,account:AccountId::default_account(),at:1,day:"2026-11-02".into(),
        reading:alondra_core::usage::UsageReading{plan:None,complete:false,windows:vec![alondra_core::usage::WindowReading{
            kind:alondra_core::usage::WindowKind::Other("codex:account:limit".into()),used:alondra_core::usage::Share::NONE,exhausted:true,resets_at:None}]}});
    let limited=|slice:&Slice|slice.domain.state().unwrap().account_usage.iter().any(|usage|usage.provider==Provider::Codex&&usage.account.is_default()
        &&usage.windows.iter().any(|window|window.reading.kind.is_native_limit_marker()&&window.reading.exhausted));
    assert!(limited(&slice));
    instruct(&*slice.domain,"Go on");slice.settle(&mut driver);
    assert!(!limited(&slice),"{:?}",slice.domain.state().unwrap().account_usage);
    driver.stop().unwrap();
}

#[cfg(not(feature = "real-hosts"))]
#[test]
fn same_cached_managed_session_still_reports_quota_and_authentication_after_same_identity_reauthentication(){
    use alondra_core::accounts::AccountState;
    for outcome in ["quota","auth"]{
        let slice=Slice::new();let trace=configured(&slice,"complete");let mut driver=launch(&slice);slice.settle(&mut driver);
        let original=driver.worker.host_group();let execution=Slice::lifecycle(&*slice.domain).execution().unwrap().clone();let generation=driver.worker.binding().credential_generation();
        for (signed_in,id) in [(false,"managed-logout"),(true,"managed-reauth")]{
            let state=slice.domain.state().unwrap();let mut accounts=state.accounts.clone();let account=accounts.iter_mut().find(|account|account.provider==Provider::Codex && account.id.is_default()).unwrap();account.state=if signed_in{AccountState::SignedIn}else{AccountState::SignedOut};
            slice.run(&system(),id,Command::RecordAccounts{accounts,reserve:state.account_reserve});
        }
        assert!(crate::accounts::generation_provider(&slice.domain.state().unwrap(),&AccountKey::new(Provider::Codex,AccountId::default_account()))>generation);
        std::fs::write(slice._home.join("codex-native.account.json"),serde_json::to_vec(&serde_json::json!({"turnMode":outcome})).unwrap()).unwrap();
        instruct(&*slice.domain,"Continue through the same native session after same-account reauthentication");slice.settle(&mut driver);
        let state=slice.domain.state().unwrap();let account=state.accounts.iter().find(|account|account.provider==Provider::Codex && account.id.is_default()).unwrap();
        if outcome=="auth"{assert_eq!(account.state,AccountState::SignedOut,"a proven same-identity host can report a new native authentication failure");}
        else{assert!(state.account_usage.iter().any(|usage|usage.provider==Provider::Codex && usage.account.is_default() && usage.windows.iter().any(|window|window.reading.kind.is_native_limit_marker() && window.reading.exhausted)),"same-identity login-counter changes do not discard confirmed native quota");}
        assert_eq!(driver.worker.host_group(),original);assert_eq!(Slice::lifecycle(&*slice.domain).execution(),Some(&execution));assert_eq!(transcript(&trace).iter().filter(|request|request["method"]=="initialize").count(),1);assert_eq!(transcript(&trace).iter().filter(|request|request["method"]=="thread/start").count(),1);driver.stop().unwrap();
    }
}

#[cfg(not(feature = "real-hosts"))]
#[test]
fn initial_native_policy_rejection_keeps_original_mission_for_explicit_same_account_retry(){
    let slice=Slice::new();let trace=configured(&slice,"complete");let account=slice._home.join("codex-native.account.json");
    std::fs::write(&account,serde_json::to_vec(&serde_json::json!({"accountRead":{"account":{"type":"apiKey"},"requiresOpenaiAuth":true},"authStatus":{"authMethod":"apikey","authToken":null,"requiresOpenaiAuth":true}})).unwrap()).unwrap();
    let mut driver=launch(&slice);let original=Slice::lifecycle(&*slice.domain).pending_inputs()[0].as_str().to_owned();let execution=Slice::lifecycle(&*slice.domain).execution().unwrap().clone();
    let failure=driver.observe().unwrap_err();assert!(failure.to_string().contains("original paid authorization"),"{failure}");
    assert_eq!(Slice::lifecycle(&*slice.domain).resource(),Some(alondra_domain::ResourceEvidence::Reserved));assert_eq!(Slice::lifecycle(&*slice.domain).pending_inputs()[0].as_str(),original);assert!(Slice::lifecycle(&*slice.domain).turn().is_none());
    let db=slice.observer();let status:String=db.query_row("SELECT status FROM lifecycle_dispatches WHERE task_id=?1 AND input_id=?2 ORDER BY id DESC LIMIT 1",rusqlite::params![TASK,original],|row|row.get(0)).unwrap();assert_eq!(status,"rejected","the positive rejected-before-offer receipt prevents a doubtful handoff");
    let checkpoint:Vec<u8>=db.query_row("SELECT bytes FROM provider_normalization_checkpoints WHERE task_id=?1",[TASK],|row|row.get(0)).unwrap();assert!(alondra_provider_codex::blocked_policy(&checkpoint).is_some());drop(db);driver.stop().unwrap();drop(driver);
    let automatic=adopt(slice.domain.clone(),&slice.backend,TASK.into(),Some(&slice.plugin)).err().expect("automatic restart cannot bypass persisted native policy");assert!(automatic.to_string().contains("original paid authorization"));assert_eq!(transcript(&trace).iter().filter(|request|request["method"]=="initialize").count(),1);assert!(!transcript(&trace).iter().any(|request|request["method"]=="turn/start"));
    std::fs::write(&account,b"{}").unwrap();
    let mut resumed=take_host(slice.domain.clone(),&slice.backend,TASK.into(),Some(&slice.plugin),true,true,true).unwrap().unwrap();
    let retry_input=Slice::lifecycle(&*slice.domain).pending_inputs()[0].as_str().to_owned();
    assert!(slice.domain.state().unwrap().lifecycle_journal[&TaskId::from(TASK)].iter().any(|record|matches!(record,LifecycleRecord::HandoffResent{input,resent,..} if input==&original && resent==&retry_input)),"only positive rejected-before-offer evidence authorizes the original mission's successor");
    assert!(resumed.pending_permits()>0,"the authorized retry has a prepared permit before any native ready event");
    slice.settle(&mut resumed);
    let calls=transcript(&trace);let offered:Vec<_>=calls.iter().filter(|request|request["method"]=="turn/start").collect();assert!(!offered.is_empty());assert!(offered[0]["params"]["input"][0]["text"].as_str().unwrap().contains("Write the release notes through Codex"),"the first real native input remains the original mission");
    assert_eq!(offered.iter().filter(|request|request["params"]["input"][0]["text"].as_str().unwrap().contains("Write the release notes through Codex")).count(),1);assert_eq!(calls.iter().filter(|request|request["method"]=="initialize").count(),2);assert_eq!(calls.iter().filter(|request|request["method"]=="thread/start").count(),1);assert_eq!(Slice::lifecycle(&*slice.domain).execution(),Some(&execution));assert!(Slice::lifecycle(&*slice.domain).pending_inputs().is_empty());
    let db=slice.observer();let checkpoint:Vec<u8>=db.query_row("SELECT bytes FROM provider_normalization_checkpoints WHERE task_id=?1",[TASK],|row|row.get(0)).unwrap();assert!(alondra_provider_codex::blocked_policy(&checkpoint).is_none());drop(db);resumed.stop().unwrap();
}

pub fn turns_started(domain: &DomainRuntime) -> usize {
    domain.read().state().lifecycle_journal[&TaskId::from(TASK)].iter().filter(|record| matches!(record, alondra_domain_model::LifecycleRecord::TurnStarted { .. })).count()
}

/// A Codex node is mid-turn when the Mac goes down, host and daemon with it. `meanwhile` changes
/// what the daemon that comes back finds; that daemon takes the node over and its owner runs on its
/// own, as in production, until the cut turn goes on in a second one or the task gets a card.
#[cfg(not(feature = "real-hosts"))]
async fn codex_node_after_a_restart(meanwhile: impl FnOnce(&Slice)) -> (Slice, Arc<DomainRuntime>, Owner, PathBuf) {
    let slice = Slice::new();
    let trace = configured(&slice, "hold");
    let mut driver = launch(&slice);
    while Slice::lifecycle(&*slice.domain).activity() != ActivityView::Working { driver.observe_written().unwrap(); }
    slice.kill_host_and_daemon(driver);
    meanwhile(&slice);
    let restarted = slice.restart();
    restarted.enable_sdk(slice.backend.clone());
    let mut changed = restarted.subscribe();
    let owner = Owner::spawn(slice.take_over(&restarted));
    let reader = Arc::clone(&restarted);
    changed.wait_for(|_| turns_started(&reader) == 2 || open_card(&reader, HOST_LOST_PREFIX).is_some()).await.unwrap();
    (slice, restarted, owner, trace)
}

pub fn resumed_threads(trace: &Path) -> Vec<serde_json::Value> {
    transcript(trace).into_iter().filter(|message| message["method"] == "thread/resume").collect()
}

/// How many times the fake app-servers received `method`, counted on complete lines of their trace.
#[cfg(not(feature = "real-hosts"))]
fn traced(trace: &Path, method: &str) -> usize {
    std::fs::read_to_string(trace).unwrap_or_default().lines()
        .filter(|line| serde_json::from_str::<serde_json::Value>(line).is_ok_and(|message| message["method"] == method)).count()
}

#[cfg(not(feature = "real-hosts"))]
fn until_traced(trace: &Path, method: &str, times: usize) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while traced(trace, method) < times {
        assert!(std::time::Instant::now() < deadline, "the app-servers never received {method} {times} times");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

pub fn native_process(driver: &mut Driver) -> alondra_process_group::Member {
    match driver.worker.native_liveness().unwrap() {
        Some(alondra_engine_ports::agent_workers::NativeLiveness::Alive(native)) => native,
        other => panic!("the fixture must have a live app-server: {other:?}"),
    }
}

#[cfg(not(feature = "real-hosts"))]
#[test]
fn an_unopened_codex_replacement_remains_unopened_after_reconciling_a_control() {
    let slice = Slice::new();
    configured(&slice, "hold");
    let mut driver = launch(&slice);
    while Slice::lifecycle(&*slice.domain).activity() != ActivityView::Working { driver.observe_written().unwrap(); }
    slice.kill_host_and_daemon(driver);
    let mut replacement = adopt(slice.domain.clone(), &slice.backend, TASK.into(), Some(&slice.plugin)).unwrap();
    assert_eq!(replacement.worker.native_liveness().unwrap(), Some(alondra_engine_ports::agent_workers::NativeLiveness::NotStarted));
    slice.run(&system(), "cold-mcp-status", Command::ReadMcpStatus { task_id: TASK.into() });
    assert!(replacement.claim_and_record_control_without_sending());
    drop(replacement);
    let mut adopted = adopt(slice.domain.clone(), &slice.backend, TASK.into(), Some(&slice.plugin)).unwrap();
    assert_eq!(slice.control_rows()[0].2, "rejected", "the unopened host explicitly refused a control needing a session");
    assert_eq!(adopted.worker.native_liveness().unwrap(), Some(alondra_engine_ports::agent_workers::NativeLiveness::NotStarted), "a reconciled control cannot prove native startup");
    adopted.stop().unwrap();
}

#[cfg(not(feature = "real-hosts"))]
#[test]
fn adopting_a_legacy_codex_host_with_a_dead_native_replaces_it_before_reconciling_a_control() {
    let slice = Slice::new();
    let trace = configured(&slice, "hold");
    let path = slice._home.join("codex-backend.json");
    let mut backend: SdkBackend = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let host = slice.hosts.codex_legacy_host(&slice._home);
    backend.node = host.clone(); backend.node_sha256 = backend::digest(&host).unwrap();
    backend.host = host; backend.host_sha256 = backend.node_sha256.clone();
    std::fs::write(&path, serde_json::to_vec(&backend).unwrap()).unwrap();
    let mut driver = launch(&slice);
    while Slice::lifecycle(&*slice.domain).activity() != ActivityView::Working { driver.observe_written().unwrap(); }
    slice.run(&system(), "legacy-mcp-status", Command::ReadMcpStatus { task_id: TASK.into() });
    assert!(driver.claim_and_record_control_without_sending());
    let old_host = driver.worker.stopper().unwrap();
    slice.hosts.kill_native(&native_process(&mut driver));
    assert!(old_host.process().unwrap().is_some(), "the legacy host stays alive after native exit");
    drop(driver);
    let mut adopted = adopt(slice.domain.clone(), &slice.backend, TASK.into(), Some(&slice.plugin)).unwrap();
    while turns_started(&slice.domain) < 2 { adopted.step(&|| true).unwrap(); }
    assert!(old_host.process().unwrap().is_none(), "the old host ended before the replacement served");
    assert_eq!(resumed_threads(&trace).len(), 1);
    assert_eq!(slice.control_rows()[0].2, "rejected", "the unsubmitted old control is reconciled from its ended journal");
    adopted.stop().unwrap();
}

// 2026-10-27, 0.3.9, t-corrupt-journal-detail-codex: the app-server of a working Codex node went
// away and its host said so with alondra/transportFailed. The adapter normalizes that notice to a
// lost transport, which the domain does not record, and the owner stopped on «provider observation
// refused: RequiresDomainCommand». The owner takes the notice as the end of the Codex before it
// commits anything, and a host that resumes the same thread takes its place.
#[cfg(not(feature = "real-hosts"))]
#[test]
fn a_codex_transport_failure_ends_the_host_and_the_same_thread_goes_on_in_a_new_one() {
    let slice = Slice::new();
    let trace = configured(&slice, "hold");
    let mut driver = launch(&slice);
    while Slice::lifecycle(&*slice.domain).activity() != ActivityView::Working { driver.observe_written().unwrap(); }
    slice.hosts.kill_native(&native_process(&mut driver));
    let error = loop {
        if let Err(error) = driver.observe() { break error; }
    };
    assert!(driver.host_closed, "the transport failure ends the host instead of stopping its owner: {error}");
    assert!(driver.host_to_replace());
    let mut resumed = driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap();
    while turns_started(&slice.domain) < 2 { resumed.step(&|| true).unwrap(); }
    assert_eq!(resumed_threads(&trace).len(), 1, "the same thread goes on");
    resumed.stop().unwrap();
}

#[cfg(not(feature = "real-hosts"))]
#[test]
fn an_admitted_codex_replacement_without_a_committed_observation_is_not_mistaken_for_an_unopened_host() {
    let slice = Slice::new();
    let trace = configured(&slice, "hold");
    let path = slice._home.join("codex-backend.json");
    let mut backend: SdkBackend = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let host = slice.hosts.codex_legacy_host(&slice._home);
    backend.node = host.clone(); backend.node_sha256 = backend::digest(&host).unwrap();
    backend.host = host; backend.host_sha256 = backend.node_sha256.clone();
    std::fs::write(&path, serde_json::to_vec(&backend).unwrap()).unwrap();
    let mut driver = launch(&slice);
    while Slice::lifecycle(&*slice.domain).activity() != ActivityView::Working { driver.observe_written().unwrap(); }
    slice.kill_host_and_daemon(driver);
    let mut replacement = adopt(slice.domain.clone(), &slice.backend, TASK.into(), Some(&slice.plugin)).unwrap();
    let bootstrap: serde_json::Value = serde_json::from_slice(&std::fs::read(replacement.worker.state_directory().join("host.lock")).unwrap()).unwrap();
    let base = bootstrap["journal_base"].as_u64().unwrap();
    let observer = slice.observer();
    let checkpoint = || u64::try_from(observer.query_row("SELECT cursor FROM provider_normalization_checkpoints WHERE task_id=?1", [TASK], |row| row.get::<_, i64>(0)).unwrap()).unwrap();
    assert_eq!(checkpoint(), base);
    let turns = traced(&trace, "turn/start");
    replacement.step(&|| true).unwrap();
    assert!(!replacement.replacement, "the continuation was offered to the new native session");
    assert_eq!(checkpoint(), base, "no observation of this host has committed");
    assert_eq!(Slice::lifecycle(&*slice.domain).resource(), Some(alondra_domain::ResourceEvidence::Available));
    slice.run(&system(), "unobserved-legacy-mcp-status", Command::ReadMcpStatus { task_id: TASK.into() });
    assert!(replacement.claim_and_record_control_without_sending());
    let old_host = replacement.worker.stopper().unwrap();
    // The native dies once it verified its account and started the turn: a death during the check
    // reads as a refused account.
    until_traced(&trace, "turn/start", turns + 1);
    slice.hosts.kill_native(&native_process(&mut replacement));
    assert!(old_host.process().unwrap().is_some(), "the legacy host stays available for attachment");
    drop(replacement);
    let mut adopted = adopt(slice.domain.clone(), &slice.backend, TASK.into(), Some(&slice.plugin)).unwrap();
    assert!(old_host.process().unwrap().is_none(), "native admission is detected before reconciling the dead control");
    assert_eq!(slice.control_rows()[0].2, "rejected", "the control never reached the old native process");
    assert_eq!(resumed_threads(&trace).len(), 1, "the replacement used the original native thread; the next host remains lazy");
    assert_eq!(adopted.worker.native_liveness().unwrap(), Some(alondra_engine_ports::agent_workers::NativeLiveness::NotStarted));
    adopted.stop().unwrap();
}

#[cfg(feature = "real-hosts")]
fn assert_codex_resumed_once(trace: &Path, original_input: &str) {
    let resumed = resumed_threads(trace);
    assert_eq!(resumed.len(), 1, "exactly one replacement app-server: {resumed:?}");
    assert_eq!(resumed[0]["params"]["threadId"], "00000000-0000-4000-8000-000000000001");
    let submitted = transcript(trace).into_iter().filter(|request| request["method"] == "turn/start" && request["params"]["clientUserMessageId"] == original_input).count();
    assert_eq!(submitted, 1, "the input the old app-server consumed is not submitted again");
}

#[cfg(feature = "real-hosts")]
#[tokio::test(flavor = "multi_thread")]
async fn a_codex_app_server_killed_mid_turn_resumes_the_same_thread_without_a_second_writer() {
    let slice = Slice::new();
    let trace = configured(&slice, "hold");
    let mut driver = launch(&slice);
    while Slice::lifecycle(&*slice.domain).activity() != ActivityView::Working { driver.observe_written().unwrap(); }
    let original = transcript(&trace).into_iter().find(|request| request["method"] == "turn/start").unwrap()["params"]["clientUserMessageId"].as_str().unwrap().to_owned();
    let group = driver.worker.host_group().unwrap();
    let old_host = driver.worker.stopper().unwrap();
    stop_codex_host(group);
    slice.hosts.kill_native(&native_process(&mut driver));
    let detected = driver.step(&|| false);
    if detected.is_ok() { old_host.kill().unwrap(); }
    assert!(detected.is_err(), "native loss is detected mid-turn even if the host cannot report its child's exit");
    slice.domain.enable_sdk(slice.backend.clone());
    let mut changed = slice.domain.subscribe();
    let mut owner = Owner::spawn(driver);
    changed.wait_for(|_| turns_started(&slice.domain) == 2 || owner.ended()).await.unwrap();
    assert_eq!(turns_started(&slice.domain), 2, "the cut turn continued automatically");
    assert_codex_resumed_once(&trace, &original);
    assert!(alondra_process_group::members(group).unwrap().iter().all(|member| member.zombie), "the old writer and its group ended before the new turn");
    owner.stop().unwrap();
}

// Stop the host before killing its app-server: it cannot process the exit or close its socket.
// This reproduces a legacy host left alive without its native process, including after adoption.
#[cfg(not(feature = "real-hosts"))]
async fn idle_codex_without_app_server_receives_its_later_message(adopted: bool) {
    let slice = Slice::new();
    let trace = configured(&slice, "complete");
    let mut driver = launch(&slice);
    slice.settle(&mut driver);
    if adopted {
        drop(driver);
        driver = adopt(slice.domain.clone(), &slice.backend, TASK.into(), Some(&slice.plugin)).unwrap();
    }
    let native = native_process(&mut driver);
    let old_host = driver.worker.stopper().unwrap();
    let group = old_host.process_group().unwrap();
    slice.hosts.freeze(group);
    let stopped = slice.hosts.watch(group);
    slice.hosts.kill_native(&native);
    slice.run(&system(), "message-after-native-loss", Command::TellNode { task_id: TASK.into(), text: "Deliver this after replacing the dead app-server".into(), from_user: true, answers: None });
    let result = driver.step(&|| false);
    if result.is_ok() { old_host.kill().unwrap(); }
    assert!(result.is_err(), "a live host with a dead app-server must be lost before attempting delivery");
    assert!(driver.host_closed);
    slice.domain.enable_sdk(slice.backend.clone());
    let mut changed = slice.domain.subscribe();
    let mut owner = Owner::spawn(driver);
    changed.wait_for(|_| turns_started(&slice.domain) >= 3 || owner.ended()).await.unwrap();
    // The resumed input's acceptance commits after the native transcript is written.
    changed.wait_for(|_| Slice::lifecycle(&*slice.domain).pending_inputs().is_empty() || owner.ended()).await.unwrap();
    assert!(!owner.ended());
    let messages: Vec<_> = transcript(&trace).into_iter().filter(|request| request["method"] == "turn/start" && request["params"]["input"][0]["text"].as_str().is_some_and(|text| text.contains("Deliver this after replacing"))).collect();
    assert_eq!(messages.len(), 1, "the later message is delivered exactly once");
    assert!(!stopped.runs(), "the stopped old host cannot still serve");
    owner.stop().unwrap();
}

#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_live_codex_host_without_an_app_server_is_replaced_before_delivering_a_later_message() {
    idle_codex_without_app_server_receives_its_later_message(false).await;
}

#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn an_adopted_codex_host_without_an_app_server_is_replaced_before_delivering_a_later_message() {
    idle_codex_without_app_server_receives_its_later_message(true).await;
}

#[cfg(feature = "real-hosts")]
struct HostReaped {
    queue: std::os::fd::OwnedFd,
    pid: libc::pid_t,
}
#[cfg(feature = "real-hosts")]
impl HostReaped {
    fn watch(pid: libc::pid_t) -> Self {
        use std::os::fd::{AsRawFd, FromRawFd};
        // kqueue returns a fresh descriptor owned by this fixture until its child was reaped.
        let descriptor = unsafe { libc::kqueue() };
        assert!(descriptor >= 0);
        let queue = unsafe { std::os::fd::OwnedFd::from_raw_fd(descriptor) };
        let mut change: libc::kevent = unsafe { std::mem::zeroed() };
        change.ident = pid.try_into().unwrap();
        change.filter = libc::EVFILT_PROC;
        change.flags = libc::EV_ADD | libc::EV_ONESHOT;
        change.fflags = libc::NOTE_REAP;
        // Subscription precedes the signal while the fixture still owns the live child.
        assert_eq!(unsafe { libc::kevent(queue.as_raw_fd(), &change, 1, std::ptr::null_mut(), 0, std::ptr::null()) }, 0);
        Self { queue, pid }
    }
    fn wait(self) {
        use std::os::fd::AsRawFd;
        let mut event: libc::kevent = unsafe { std::mem::zeroed() };
        let timeout = libc::timespec { tv_sec: 10, tv_nsec: 0 };
        // NOTE_REAP proves the launching runtime finished wait(), before an owner can help it.
        assert_eq!(unsafe { libc::kevent(self.queue.as_raw_fd(), std::ptr::null(), 0, &mut event, 1, &timeout) }, 1, "the launching runtime did not reap its host independently");
        assert_eq!(event.flags & libc::EV_ERROR, 0);
        assert_ne!(event.fflags & libc::NOTE_REAP, 0);
        let mut status = 0;
        // WNOHANG cannot block; ECHILD proves the runtime already consumed this child's status.
        let result = unsafe { libc::waitpid(self.pid, &mut status, libc::WNOHANG) };
        let error = std::io::Error::last_os_error();
        assert_eq!(result, -1, "the host's child status was still owned by the test process");
        assert_eq!(error.raw_os_error(), Some(libc::ECHILD));
    }
}

#[cfg(feature = "real-hosts")]
async fn killed_codex_host_is_replaced(signal: libc::c_int, adopted: bool) {
    let slice = Slice::new();
    let trace = configured(&slice, "hold");
    let mut driver = launch(&slice);
    while Slice::lifecycle(&*slice.domain).activity() != ActivityView::Working { driver.observe_written().unwrap(); }
    if adopted {
        drop(driver);
        driver = adopt(slice.domain.clone(), &slice.backend, TASK.into(), Some(&slice.plugin)).unwrap();
    }
    let native = native_process(&mut driver);
    let host = driver.worker.stopper().unwrap().process().unwrap().unwrap();
    let reaped = HostReaped::watch(host.pid);
    let mut exits = alondra_process_group::Exits::new().unwrap(); exits.watch(&host).unwrap();
    signal_codex_process(host.pid, signal);
    exits.wait().unwrap();
    reaped.wait();
    slice.domain.enable_sdk(slice.backend.clone());
    let mut changed = slice.domain.subscribe();
    let mut owner = Owner::spawn(driver);
    changed.wait_for(|_| turns_started(&slice.domain) == 2 || owner.ended()).await.unwrap();
    assert_eq!(turns_started(&slice.domain), 2, "the killed host's turn resumed");
    assert_eq!(resumed_threads(&trace).len(), 1);
    assert!(!alondra_process_group::alive(&native).unwrap(), "the old native writer ended before replacement");
    owner.stop().unwrap();
}

#[cfg(feature = "real-hosts")]
#[tokio::test(flavor = "multi_thread")]
async fn a_sigterm_killed_codex_host_is_reaped_and_its_session_relaunched() {
    killed_codex_host_is_replaced(libc::SIGTERM, false).await;
}

#[cfg(feature = "real-hosts")]
#[tokio::test(flavor = "multi_thread")]
async fn a_sigkill_killed_codex_host_is_reaped_and_its_session_relaunched() {
    killed_codex_host_is_replaced(libc::SIGKILL, false).await;
}

#[cfg(feature = "real-hosts")]
#[tokio::test(flavor = "multi_thread")]
async fn a_sigkill_killed_adopted_codex_host_is_detected_and_its_session_relaunched() {
    killed_codex_host_is_replaced(libc::SIGKILL, true).await;
}


// Production, 0.3.9: after the release every Codex node stood still for good. Each saved native
// thread was refused for having been started under the previous release's node instructions, its
// host never said why, and its owner never looked again.
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_codex_node_cut_by_a_restart_goes_on_in_its_thread_under_the_new_release_instructions() {
    let (_slice, restarted, mut owner, trace) = codex_node_after_a_restart(|slice| {
        std::fs::write(slice.plugin.join("skills/alondra/SKILL.md"), "The next release's node instructions.").unwrap();
    }).await;
    assert!(open_card(&restarted, HOST_LOST_PREFIX).is_none(), "no card: the node goes on by itself");
    assert_eq!(turns_started(&restarted), 2, "the cut turn goes on in a new one");
    let resumed = resumed_threads(&trace);
    assert_eq!(resumed.len(), 1, "{resumed:?}");
    assert_eq!(resumed[0]["params"]["threadId"], "00000000-0000-4000-8000-000000000001", "the same native thread");
    assert_eq!(resumed[0]["params"]["developerInstructions"], "The next release's node instructions.");
    let turns: Vec<_> = transcript(&trace).into_iter().filter(|message| message["method"] == "turn/start").collect();
    assert!(turns[1]["params"]["input"][0]["text"].as_str().unwrap().starts_with("Your session was cut off when its host stopped"), "{turns:?}");
    owner.stop().unwrap();
}

// A new host whose Codex fails to start once is replaced by another that resumes the same thread,
// and the node goes on with no card.
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_codex_host_that_could_not_start_its_session_is_relaunched_and_the_node_goes_on() {
    let (_slice, restarted, mut owner, trace) = codex_node_after_a_restart(|slice| {
        std::fs::write(slice._home.join("codex-native.account.json"), r#"{"failResumes": 1}"#).unwrap();
    }).await;
    assert!(open_card(&restarted, HOST_LOST_PREFIX).is_none(), "no card: the second host took the input");
    assert_eq!(turns_started(&restarted), 2, "the cut turn goes on in a new one");
    let resumed = resumed_threads(&trace);
    assert_eq!(resumed.len(), 2, "the first new host failed to resume, the next one resumed: {resumed:?}");
    assert!(resumed.iter().all(|message| message["params"]["threadId"] == "00000000-0000-4000-8000-000000000001"));
    owner.stop().unwrap();
}

/// The private mappings from each session to its Codex thread can no longer be read, by the daemon
/// or a host: a folder stands where each file was. The daemon cannot tell whether the thread is
/// still there, so its session resumes as before, and no host can open it.
fn unreadable_thread_mappings(slice: &Slice) {
    for saved in std::fs::read_dir(slice.backend.state_root.join("native-threads")).unwrap() {
        let path = saved.unwrap().path();
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
    }
}

// 2026-11-09, after the update to 0.3.24: three Codex sessions that would not open ran out of
// relaunches and each put a host-lost card in front of the user. A session that cannot open is a
// technical end: its host is relaunched again and again, waiting longer each time, and nobody is
// asked.
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_codex_session_that_never_starts_is_relaunched_past_the_old_limit_without_a_card() {
    let slice = Slice::new();
    let trace = configured(&slice, "hold");
    let mut driver = launch(&slice);
    while Slice::lifecycle(&*slice.domain).activity() != ActivityView::Working { driver.observe_written().unwrap(); }
    slice.kill_host_and_daemon(driver);
    unreadable_thread_mappings(&slice);
    let restarted = slice.restart();
    restarted.enable_sdk(slice.backend.clone());
    let mut changed = restarted.subscribe();
    let owner = Owner::spawn(slice.take_over(&restarted));
    let reader = Arc::clone(&restarted);
    let relaunched = |trace: &Path| transcript(trace).into_iter().filter(|message| message["method"] == "initialize").count();
    let past_the_old_limit = 2 + 3 + 3;
    changed.wait_for(|_| {
        assert!(open_card(&reader, HOST_LOST_PREFIX).is_none(), "a session that cannot open never asks the user");
        relaunched(&trace) >= past_the_old_limit
    }).await.unwrap();
    assert!(!owner.ended(), "the owner keeps relaunching its host");
    assert_eq!(turns_started(&restarted), 1, "no turn ran after the restart");
    drop(owner);
    drop(slice);
}

// spec: session-recovery.lost-conversation/lost-starts-new-session
// Codex answers that it keeps no rollout of the session's thread: no host resumes it, and the task
// goes on in a new thread of the same model and account, from its records, with no card.
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_codex_session_whose_rollout_codex_no_longer_keeps_goes_on_in_a_new_thread_without_a_card() {
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    let trace = configured(&slice, "hold");
    let mut driver = launch(&slice);
    while Slice::lifecycle(&*slice.domain).activity() != ActivityView::Working { driver.observe_written().unwrap(); }
    slice.kill_host_and_daemon(driver);
    std::fs::write(slice._home.join("codex-native.account.json"), r#"{"turnMode":"complete"}"#).unwrap();
    let restarted = slice.restart();
    restarted.enable_sdk(slice.backend.clone());
    alondra_engine_doubles::accounts::of(restarted.ports()).lose_codex_threads();
    let started = |method: &str| transcript(&trace).into_iter().filter(|message| message["method"] == method).count();
    let (hosts, threads) = (started("initialize"), started("thread/start"));
    let taken = adopt(restarted.clone(), &slice.backend, task.clone(), Some(&slice.plugin)).err().expect("no host resumes the lost thread");
    assert!(taken.stepped_aside, "{}", taken.why);
    assert_eq!(started("initialize"), hosts, "no host was started to resume it");
    assert!(restarted.store.lock().unwrap().provider_transition(&task).unwrap().is_some_and(|change| change.plan.id.starts_with("refresh-")));

    crate::domain_messages::tell_sdk_node(&*restarted, &task, crate::node_push::ALONDRA, "Run the failing test again", "tell-lost-codex", false).unwrap();
    let (pulse, mut changed) = tokio::sync::watch::channel(0_u64);
    restarted.before_owner_publish(move || pulse.send_modify(|count| *count += 1));
    advance_until_moved(&slice, &restarted, &task, &mut changed).await;
    let prompts = || transcript(&trace).into_iter().filter(|message| message["method"] == "turn/start").filter_map(|message| message["params"]["input"][0]["text"].as_str().map(str::to_owned)).collect::<Vec<_>>();
    let mut published = restarted.subscribe();
    tokio::time::timeout(std::time::Duration::from_secs(60), published.wait_for(|_| prompts().iter().any(|prompt| prompt.contains("Run the failing test again")))).await
        .unwrap_or_else(|_| panic!("the new thread never got the input: {:?}", prompts())).unwrap();
    assert_eq!(started("thread/start"), threads + 1, "one new thread");
    assert!(resumed_threads(&trace).is_empty(), "the lost thread is never offered to a resume");
    let prompts = prompts();
    assert_eq!(prompts.iter().filter(|prompt| prompt.contains("Run the failing test again")).count(), 1, "{prompts:?}");
    let first = &prompts[1];
    assert!(first.contains("task-records.md") && first.contains("`git status`"), "the new thread's first input starts from the task's records: {prompts:?}");
    let state = restarted.state().unwrap();
    let moved = &state.tasks[&task];
    assert_eq!(moved.account_key(), AccountKey::native(Provider::Codex), "the same account");
    assert_eq!(moved.selection.as_ref().and_then(|selection| selection.effective.as_ref()).map(|model| model.model.model.as_str()), Some("fixture-model"), "the same model");
    assert!(open_card(&restarted, HOST_LOST_PREFIX).is_none());
    restarted.stop_sdk_owners();
    drop(slice);
}

// spec: session-recovery.lost-conversation/unknown-resumes-as-before
// Codex does not answer whether it keeps the thread: nothing is known of the conversation, so a host
// resumes the same thread as before and no new session starts.
#[cfg(not(feature = "real-hosts"))]
#[test]
fn a_codex_that_does_not_answer_about_its_thread_leaves_the_session_to_resume_it() {
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    let trace = configured(&slice, "hold");
    let mut driver = launch(&slice);
    while Slice::lifecycle(&*slice.domain).activity() != ActivityView::Working { driver.observe_written().unwrap(); }
    slice.kill_host_and_daemon(driver);
    std::fs::write(slice._home.join("codex-native.account.json"), r#"{"turnMode":"complete"}"#).unwrap();
    let restarted = slice.restart();
    restarted.enable_sdk(slice.backend.clone());
    alondra_engine_doubles::accounts::of(restarted.ports()).codex_threads_unanswered();
    let mut resumed = adopt(restarted.clone(), &slice.backend, task.clone(), Some(&slice.plugin)).expect("a host resumes the session");
    assert!(restarted.store.lock().unwrap().latest_provider_transition(&task).unwrap().is_none(), "no new session is started");
    crate::domain_messages::tell_sdk_node(&*restarted, &task, crate::node_push::ALONDRA, "Go on", "tell-unanswered-codex", false).unwrap();
    slice.rest(&mut resumed);
    let resumes = resumed_threads(&trace);
    assert!(!resumes.is_empty(), "the same thread resumes");
    assert!(resumes.iter().all(|resume| resume["params"]["threadId"] == "00000000-0000-4000-8000-000000000001"), "{resumes:?}");
    assert_eq!(transcript(&trace).iter().filter(|message| message["method"] == "thread/start").count(), 1, "no new thread");
    assert!(restarted.store.lock().unwrap().latest_provider_transition(&task).unwrap().is_none(), "no new session is started");
    resumed.stop().unwrap();
}

// A turn whose hosts keep ending is never resumed in a loop: the domain counts its ends since a
// turn last finished, durably, and past the limit the owner stops and the task shows the turn as
// one Alondra could not resume.
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_whose_hosts_keep_ending_stops_on_a_card_once_its_resumes_run_out() {
    let slice = Slice::new();
    let trace = configured(&slice, "hold");
    let mut driver = launch(&slice);
    while Slice::lifecycle(&*slice.domain).activity() != ActivityView::Working { driver.observe_written().unwrap(); }
    slice.kill_host_and_daemon(driver);
    unreadable_thread_mappings(&slice);
    let restarted = slice.restart();
    restarted.enable_sdk(slice.backend.clone());
    let mut changed = restarted.subscribe();
    let owner = Owner::spawn(slice.take_over(&restarted));
    let reader = Arc::clone(&restarted);
    tokio::time::timeout(std::time::Duration::from_secs(120), changed.wait_for(|_| open_card(&reader, HOST_LOST_PREFIX).is_some())).await
        .expect("the turn ends on a card once its resumes run out").unwrap();
    let relaunched = transcript(&trace).into_iter().filter(|message| message["method"] == "initialize").count();
    assert!(relaunched >= alondra_domain_model::RESUMES_WITHOUT_PROGRESS, "every resume it had was tried: {relaunched}");
    assert!(!restarted.read().state().resumes_left(&TaskId::from(TASK)));
    drop(owner);
    drop(slice);
}

#[cfg(not(feature = "real-hosts"))]
#[test]
fn relaunches_wait_longer_each_time_up_to_five_minutes_and_then_keep_that_pace() {
    let waits: Vec<u64> = (0..8).map(|earlier| relaunch_wait(earlier).as_secs()).collect();
    assert_eq!(waits, [2, 10, 30, 120, 300, 300, 300, 300]);
}

fn private_folder(path: &Path) {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(path).unwrap();
}

fn private_file(path: &Path, bytes: &[u8]) {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path).unwrap().write_all(bytes).unwrap();
}

fn archive(folder: &Path, name: &str) -> PathBuf {
    PathBuf::from(format!("{}.ended-{name}", folder.display()))
}

/// Ends the host left running in `folder`, through the hosts `domain` runs on.
#[cfg(not(feature = "real-hosts"))]
fn end_host_in(domain: &DomainRuntime, folder: &Path) {
    let hosts = alondra_engine_ports::agent_host::of(domain.ports()).unwrap();
    alondra_engine_ports::agent_host::AgentHost::end_holders(&*hosts, folder).unwrap();
}

/// A Codex node is mid-turn when the Mac goes down; `meanwhile` changes its host's folder before
/// the daemon that comes back takes it over, until the cut turn goes on or the task gets a card.
async fn codex_node_restarted_with_its_folder(meanwhile: impl FnOnce(&Path)) -> (Slice, Arc<DomainRuntime>, Owner, PathBuf, PathBuf) {
    let slice = Slice::new();
    let trace = configured(&slice, "hold");
    let mut driver = launch(&slice);
    while Slice::lifecycle(&*slice.domain).activity() != ActivityView::Working { driver.observe_written().unwrap(); }
    let folder = driver.worker.state_directory().to_path_buf();
    slice.kill_host_and_daemon(driver);
    meanwhile(&folder);
    let restarted = slice.restart();
    restarted.enable_sdk(slice.backend.clone());
    let mut changed = restarted.subscribe();
    let owner = Owner::spawn(slice.take_over(&restarted));
    let reader = Arc::clone(&restarted);
    changed.wait_for(|_| turns_started(&reader) == 2 || open_card(&reader, "").is_some()).await.unwrap();
    (slice, restarted, owner, trace, folder)
}

/// Its host is stopped before any assertion, so a failure leaves no host running.
fn assert_went_on_in_its_thread(restarted: &DomainRuntime, mut owner: Owner, trace: &Path) {
    let card = open_card(restarted, "").map(|card| card.card.title);
    let turns = turns_started(restarted);
    let resumed = resumed_threads(trace);
    owner.stop().unwrap();
    assert_eq!(card, None, "no card");
    assert_eq!(turns, 2, "the cut turn goes on in a new one");
    assert_eq!(resumed.len(), 1, "{resumed:?}");
    assert_eq!(resumed[0]["params"]["threadId"], "00000000-0000-4000-8000-000000000001", "the same native thread");
}

// 2026-11-06, 0.3.21, t-kiri-vs-docker-research: with the disk full, a relaunch retired the host's
// folder and its new host did not start, so the new folder never got the account identity. Every
// later relaunch read the identity from that folder only, and its host refused to resume: «The
// original Codex account identity is unavailable. Create a new node».
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_codex_node_whose_relaunch_left_its_folder_without_its_identity_resumes_with_the_kept_one() {
    let (_slice, restarted, owner, trace, _) = codex_node_restarted_with_its_folder(|folder| {
        let retired = archive(folder, "retired");
        std::fs::rename(folder, &retired).unwrap();
        for name in ["native-account.json", "native-auth-account.json"] { std::fs::remove_file(retired.join(name)).unwrap(); }
        private_folder(folder);
    }).await;
    assert_went_on_in_its_thread(&restarted, owner, &trace);
}

// The same node, stranded before Alondra kept identities apart: the folder of its first host,
// which a relaunch retired, still holds it, and one of a host that never started holds none.
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_codex_node_stranded_without_its_identity_recovers_it_from_its_ended_hosts() {
    let (_slice, restarted, owner, trace, folder) = codex_node_restarted_with_its_folder(|folder| {
        std::fs::remove_dir_all(folder.parent().unwrap().join("native-identity")).unwrap();
        std::fs::rename(folder, archive(folder, "first")).unwrap();
        private_folder(&archive(folder, "never-started"));
        private_folder(folder);
    }).await;
    let kept = folder.parent().unwrap().join("native-identity").join(folder.file_name().unwrap()).join("native-auth-account.json");
    assert_went_on_in_its_thread(&restarted, owner, &trace);
    assert!(kept.exists(), "what it recovered is kept for the next relaunch");
}

// 2026-11-06, 0.3.21, t-security-audit-cloud: a takeover launched a host and then failed to write
// the account identity in its folder. The host it launched went on with no owner until another
// takeover adopted it as if it were a live one.
#[cfg(not(feature = "real-hosts"))]
#[test]
fn a_codex_takeover_that_fails_after_launching_its_host_leaves_no_host_running() {
    let slice = Slice::new();
    configured(&slice, "hold");
    let mut driver = launch(&slice);
    while Slice::lifecycle(&*slice.domain).activity() != ActivityView::Working { driver.observe_written().unwrap(); }
    let folder = driver.worker.state_directory().to_path_buf();
    slice.kill_host_and_daemon(driver);
    std::fs::rename(&folder, archive(&folder, "first")).unwrap();
    private_folder(&folder);
    private_file(&folder.join("native-auth-account.json"), br#"{"authMethod":"chatgpt","email":"another@example.test","workspaceId":"another-workspace"}"#);
    let restarted = slice.restart();
    restarted.enable_sdk(slice.backend.clone());
    let taken = adopt(restarted.clone(), &slice.backend, TASK.into(), Some(&slice.plugin));
    let (refused, ran) = (taken.is_err(), slice.hosts.runs_in(&folder));
    drop(taken);
    if ran { end_host_in(&restarted, &folder); }
    assert!(refused, "the new host's folder holds another account's proof");
    assert!(!ran, "the host the takeover launched was ended");
}

// A host the domain already counts as ended still runs: its task ended, so no takeover will ever
// claim it, and without the sweep at the daemon's start it would run for good with no owner.
#[cfg(not(feature = "real-hosts"))]
#[test]
fn a_host_left_running_for_a_task_that_ended_is_ended_when_the_daemon_starts() {
    let slice = Slice::new();
    configured(&slice, "hold");
    let mut driver = launch(&slice);
    while Slice::lifecycle(&*slice.domain).activity() != ActivityView::Working { driver.observe_written().unwrap(); }
    let folder = driver.worker.state_directory().to_path_buf();
    let generation = Slice::lifecycle(&*slice.domain).execution().unwrap().generation();
    let agent = driver.agent().clone();
    drop(driver);
    slice.run(&user(), "cancel-ownerless-codex", Command::CancelTask { task_id: TASK.into(), reason: None });
    slice.run(&system(), "ended-ownerless-codex", Command::RecordHostEnded { task_id: TASK.into(), generation, resumes: false, ended_work: vec![], by_alondra: true });
    slice.run(&system(), "gone-ownerless-codex", Command::RecordNodeEnd { task_id: TASK.into(), end: NodeEnd::Gone, agent_id: Some(agent) });
    assert_eq!(Slice::lifecycle(&*slice.domain).phase(), alondra_domain::TaskPhase::Cancelled);
    assert!(slice.hosts.runs_in(&folder), "the fixture leaves the host of the cancelled task running with no owner");
    let restarted = slice.restart();
    restarted.enable_sdk(slice.backend.clone());
    adopt_all(&(restarted.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>), &slice.backend);
    let ran = slice.hosts.runs_in(&folder);
    if ran { end_host_in(&restarted, &folder); }
    assert!(!ran, "the daemon that starts ends it");
}


#[cfg(feature = "real-hosts")]
#[test]
fn stopping_a_codex_host_after_native_death_drains_unread_acceptance_and_final_evidence() {
    use std::io::{Read as _, Write as _};
    let slice = Slice::new();
    configured(&slice, "complete_then_exit");
    let ready_path = slice._home.join("turn-response-ready");
    let release_path = slice._home.join("turn-response-release");
    for path in [&ready_path, &release_path] {
        assert!(std::process::Command::new("/usr/bin/mkfifo").args(["-m", "600"]).arg(path).status().unwrap().success());
    }
    let mut ready = std::fs::OpenOptions::new().read(true).write(true).open(&ready_path).unwrap();
    let mut release = std::fs::OpenOptions::new().read(true).write(true).open(&release_path).unwrap();
    std::fs::write(slice._home.join("codex-native.account.json"), serde_json::to_vec(&serde_json::json!({
        "turnResponseReady": ready_path, "turnResponseBarrier": release_path,
    })).unwrap()).unwrap();
    let mut driver = launch(&slice);
    // The native process has read turn/start, but has not written its response yet.
    use std::os::fd::AsRawFd as _;
    let mut descriptor = libc::pollfd { fd: ready.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: the one pollfd and its open FIFO remain alive through this bounded readiness wait.
    assert_eq!(unsafe { libc::poll(&mut descriptor, 1, 10000) }, 1, "the native fixture never received turn/start");
    ready.read_exact(&mut [0]).unwrap();
    let native = native_process(&mut driver);
    let host = driver.worker.stopper().unwrap().process().unwrap().unwrap();
    let directory = driver.worker.state_directory().to_path_buf();
    stop_codex_host(host.pid);
    let mut exited = alondra_process_group::Exits::new().unwrap();
    exited.watch(&native).unwrap();
    release.write_all(b"R").unwrap();
    exited.wait().unwrap();
    // The stopped host cannot have read the response or final item left in its pipe.
    driver.stop().unwrap();
    let journal = std::fs::read(directory.join("outbox")).unwrap();
    let mut frames = Vec::new();
    let mut bytes = journal.as_slice();
    while !bytes.is_empty() {
        let size = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
        frames.push(serde_json::from_slice::<serde_json::Value>(&bytes[4..4 + size]).unwrap());
        bytes = &bytes[4 + size..];
    }
    let observations: Vec<_> = frames.iter().filter_map(|frame| (frame["body"]["type"] == "event").then_some(&frame["body"]["observation"])).collect();
    let accepted = observations.iter().position(|seen| seen["payload"]["method"] == "alondra/inputAccepted").expect("the native acceptance already written before death must remain durable");
    let final_item = observations.iter().position(|seen| seen["payload"]["method"] == "item/completed" && seen["payload"]["params"]["item"]["text"] == "Codex fixture final answer").expect("the native final answer already written before death must remain durable");
    let terminal = observations.iter().position(|seen| seen["type"] == "process_exited").expect("the native exit is durable");
    assert!(accepted < final_item && final_item < terminal, "native evidence drains before the terminal observation");
    assert!(alondra_process_group::process(host.pid).unwrap().is_none(), "cleanup reaps the host before returning");
}


// 21 November: on a loaded Mac the Codex host of a node's first input took longer than the I/O
// timeout to open its app-server and thread. The host answers that input only once its thread is
// open, so the owner gave the connection up while the host was still opening, and the node lost
// its host. The owner waits for that answer as long as the host lives, as for any event of it.
#[cfg(feature = "real-hosts")]
#[test]
fn a_codex_thread_that_opens_after_the_io_timeout_takes_the_first_input() {
    use std::io::{Read as _, Write as _};
    use std::time::{Duration, Instant};
    let mut slice = Slice::new();
    slice.backend.io_timeout_seconds = 5;
    let trace = configured(&slice, "complete");
    let ready_path = slice._home.join("thread-open-ready");
    let release_path = slice._home.join("thread-open-release");
    for path in [&ready_path, &release_path] {
        let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: the path is a new name inside the test's own folder.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    }
    let mut ready = std::fs::OpenOptions::new().read(true).write(true).open(&ready_path).unwrap();
    let mut release = std::fs::OpenOptions::new().read(true).write(true).open(&release_path).unwrap();
    std::fs::write(slice._home.join("codex-native.account.json"), serde_json::to_vec(&serde_json::json!({
        "threadOpenReady": ready_path, "threadOpenBarrier": release_path,
    })).unwrap()).unwrap();
    let io = Duration::from_secs(slice.backend.io_timeout_seconds);
    // The input was sent before Codex was asked for its thread: once a whole I/O timeout passed
    // after that ask, the owner's own wait for the input's answer is past its I/O timeout too.
    let opener = std::thread::spawn(move || {
        ready.read_exact(&mut [0]).unwrap();
        let late = Instant::now() + io;
        while Instant::now() <= late {
            std::thread::sleep(late.saturating_duration_since(Instant::now()) + Duration::from_millis(1));
        }
        release.write_all(b"R").unwrap();
    });
    let mut driver = launch(&slice);
    slice.settle(&mut driver);
    opener.join().unwrap();
    assert!(transcript(&trace).iter().any(|message| message["method"] == "turn/start"), "the first input reached the thread");
    driver.stop().unwrap();
}

#[cfg(feature = "real-hosts")]
fn signal_codex_process(pid: libc::pid_t, signal: libc::c_int) {
    // SAFETY: these tests signal only a kernel-identified process they launched in their fixture.
    assert_eq!(unsafe { libc::kill(pid, signal) }, 0, "{}", std::io::Error::last_os_error());
}

#[cfg(feature = "real-hosts")]
fn stop_codex_host(pid: libc::pid_t) {
    signal_codex_process(pid, libc::SIGSTOP);
    let mut status = 0;
    // SAFETY: status is writable, and pid is this test process's child; WUNTRACED consumes no exit.
    assert_eq!(unsafe { libc::waitpid(pid, &mut status, libc::WUNTRACED) }, pid);
    assert!(libc::WIFSTOPPED(status));
}

/// Makes `worktree` a repository's checkout on `branch`, as the doubled git keeps it.
pub fn on_branch(worktree:&Path,branch:&str){
    alondra_engine_doubles::worktrees::repository(worktree);
    alondra_engine_doubles::worktrees::checkout(worktree,branch);
}
/// What makes the task itself, which a move leaves as it was.
#[cfg(not(feature = "real-hosts"))]
fn identity(slice:&Slice)->(String,alondra_domain_model::RequestId,alondra_domain_model::TaskPriority,BTreeSet<TaskId>,Option<String>){
    let state=slice.domain.state().unwrap();let task=&state.tasks[&TaskId::from(TASK)];
    (task.title.clone(),task.request_id.clone(),task.priority,task.dependencies.clone(),slice.domain.task_worktree(&task.id).unwrap())
}
/// The steps the move's journal recorded, in order.
fn move_steps(slice:&Slice)->Vec<String>{
    let observer=slice.observer();let mut statement=observer.prepare("SELECT phase FROM provider_transition_steps WHERE task_id=?1 ORDER BY sequence").unwrap();
    statement.query_map([TASK],|row|row.get(0)).unwrap().map(Result::unwrap).collect()
}
/// A Codex node in the middle of its turn, with uncommitted work on its branch.
pub fn working_on_codex(slice:&Slice)->AgentId{
    configured(slice,"hold");claude_ready(slice);
    on_branch(&slice.worktree,"release-notes");
    slice.domain.enable_sdk(slice.backend.clone());
    let mut driver=launch(slice);
    while Slice::lifecycle(&*slice.domain).activity()!=ActivityView::Working{driver.observe_written().unwrap();}
    std::fs::write(slice.worktree.join("draft.md"),"unfinished notes").unwrap();
    let source=driver.agent.clone();slice.domain.add_sdk_owner(Owner::spawn(driver));
    source
}
pub fn request_move(slice:&Slice)->serde_json::Value{
    let stamp=slice.domain.state().unwrap().task_selection_stamp(&TASK.into()).unwrap();
    crate::provider_transition::request_move(&*slice.domain,&user(),&TASK.into(),AccountKey::native(Provider::Claude),&stamp,||Ok(())).unwrap()
}
/// Waits until the move is done *for readers*. The journal gets its `done` step in the commit,
/// but the committed state is published to readers only after the owner's hook has run, so the
/// journal alone says the move ended while the task still reads as moving.
pub async fn until_moved(slice:&Slice,changed:&mut tokio::sync::watch::Receiver<u64>){
    let mut published=slice.domain.subscribe();
    let moved=async{
        while !move_steps(slice).iter().any(|step|step=="done"){changed.changed().await.unwrap();}
        published.wait_for(|_|slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].pending_selection.is_none()).await.unwrap();
    };
    if tokio::time::timeout(std::time::Duration::from_secs(60),moved).await.is_err(){panic!("the move never ended: {:?}, {}",move_steps(slice),where_the_task_is(slice))}
}
fn where_the_task_is(slice:&Slice)->String{
    let lifecycle=Slice::lifecycle(&*slice.domain);
    format!("{:?} {:?} with inputs {:?}",lifecycle.phase(),lifecycle.live(),lifecycle.pending_inputs())
}
/// Advances the move after every owner commit, as the daemon's transition loop does, until it is
/// done. A step that fails or aborts the move fails the test with the steps it reached.
#[cfg(not(feature = "real-hosts"))]
async fn advance_until_moved(slice:&Slice,domain:&Arc<DomainRuntime>,task:&TaskId,changed:&mut tokio::sync::watch::Receiver<u64>){
    use crate::domain_store::provider_transition::Phase;
    let done=||move_steps(slice).iter().any(|step|step=="done");
    let mut published=domain.subscribe();
    let read_as_done=||domain.state().unwrap().tasks[task].pending_selection.is_none();
    while !done(){
        let advanced=crate::provider_transition::advance(&(domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>),task).await;
        if done(){published.wait_for(|_|read_as_done()).await.unwrap();return}
        match advanced{
            Ok(Phase::Aborted)=>panic!("the move was aborted after {:?}",move_steps(slice)),
            Ok(_)=>{}
            Err(error)=>panic!("the move stopped after {:?}: {}",move_steps(slice),error.message),
        }
        changed.changed().await.unwrap();
    }
}

#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_codex_task_moves_to_claude_as_itself_in_its_worktree_with_one_writer_at_a_time(){
    use crate::domain_store::provider_transition::Phase;
    let slice=Slice::new();let task:TaskId=TASK.into();
    let source=working_on_codex(&slice);
    let before=identity(&slice);
    request_move(&slice);
    let state=slice.domain.state().unwrap();
    assert!(crate::provider_transition::moving(&*slice.domain,&task));
    assert!(crate::provider_transition::holds_execution(&*slice.domain,&task),"nothing more reaches the node it leaves");
    assert!(!to_take(&*slice.domain,&state,&task),"no takeover starts a second writer while the source drains");
    let(pulse,mut changed)=tokio::sync::watch::channel(0_u64);slice.domain.before_owner_publish(move||pulse.send_modify(|count|*count+=1));
    assert_eq!(crate::provider_transition::advance(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>),&task).await.unwrap(),Phase::TargetAdmitted);
    until_moved(&slice,&mut changed).await;
    assert_eq!(move_steps(&slice),["requested","draining","source_fenced","context_ready","target_admitted","target_ready","consumed","done"]);
    let state=slice.domain.state().unwrap();let moved=&state.tasks[&task];
    assert_eq!(identity(&slice),before,"id, title, request, priority, dependencies and worktree stay the task's own");
    assert_eq!(state.tasks.len(),1,"a move creates no task and cancels none");
    assert_eq!(moved.account_key(),AccountKey::native(Provider::Claude));
    assert_ne!(moved.agent_id.as_ref(),Some(&source));
    assert!(moved.pending_selection.is_none());
    assert_eq!(moved.selection.as_ref().unwrap().effective.as_ref().unwrap().model.provider,Provider::Claude);
    let journal=&state.lifecycle_journal[&task];
    let ended=journal.iter().position(|record|matches!(record,LifecycleRecord::HostEnded{..})).expect("the source's end is recorded");
    let admitted:Vec<usize>=journal.iter().enumerate().filter(|(_,record)|matches!(record,LifecycleRecord::Admitted{..})).map(|(at,_)|at).collect();
    assert_eq!(admitted.len(),2,"one node before the move and one after it");
    assert!(admitted[1]>ended,"the new node is admitted only once the source ended");
    assert!(!state.interactions.keys().any(|card|card.0.starts_with("session-ended-")),"the move asks nobody how the task goes on");
    assert_eq!(slice.domain.ports().worktrees().branch_in(&slice.worktree).await.as_deref(),Some("release-notes"));
    assert_eq!(std::fs::read_to_string(slice.worktree.join("draft.md")).unwrap(),"unfinished notes");
    let prompt=slice.prompts().into_iter().find(|prompt|prompt.contains("The user moved this task to claude/default")).expect("Claude is told about the move");
    assert!(prompt.contains("Alondra task context (public records)") && prompt.contains("Write the release notes"),"the new node starts from the task's record: {prompt}");
    slice.domain.stop_sdk_owners();
}

/// The move's last commit is held between its write and its publication to readers, as a slow
/// publication leaves it: the journal says `done` while the task still reads as moving.
#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_move_is_awaited_until_its_commit_reaches_readers(){
    use crate::domain_store::provider_transition::Phase;
    let slice=Slice::new();let task:TaskId=TASK.into();
    working_on_codex(&slice);
    request_move(&slice);
    let(pulse,mut changed)=tokio::sync::watch::channel(0_u64);
    let(committed,commit_held)=tokio::sync::oneshot::channel::<()>();let(release,released)=std::sync::mpsc::channel::<()>();
    let observer=slice.observer();let mut committed=Some(committed);
    slice.domain.before_owner_publish(move||{
        pulse.send_modify(|count|*count+=1);
        let mut statement=observer.prepare("SELECT 1 FROM provider_transition_steps WHERE phase='done'").unwrap();
        if statement.exists([]).unwrap() && let Some(committed)=committed.take(){committed.send(()).unwrap();released.recv().unwrap();}
    });
    assert_eq!(crate::provider_transition::advance(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>),&task).await.unwrap(),Phase::TargetAdmitted);
    if tokio::time::timeout(std::time::Duration::from_secs(60),commit_held).await.is_err(){panic!("the move never committed: {:?}, {}",move_steps(&slice),where_the_task_is(&slice))}
    assert!(move_steps(&slice).iter().any(|step|step=="done"),"the journal has the move's end");
    assert!(slice.domain.state().unwrap().tasks[&task].pending_selection.is_some(),"readers still see the move pending");
    let mut waiting=std::pin::pin!(until_moved(&slice,&mut changed));
    tokio::select!{biased;()=&mut waiting=>panic!("the move was awaited as ended while readers still see it pending"),()=std::future::ready(())=>{}}
    release.send(()).unwrap();
    waiting.await;
    assert!(slice.domain.state().unwrap().tasks[&task].pending_selection.is_none());
    slice.domain.stop_sdk_owners();
}

#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_move_survives_a_daemon_restart_after_every_step_without_a_second_node(){
    use crate::domain_store::provider_transition::Phase;
    for died in [Phase::Draining,Phase::SourceFenced,Phase::ContextReady]{
        let slice=Slice::new();let task:TaskId=TASK.into();
        working_on_codex(&slice);
        request_move(&slice);
        *slice.domain.selection_changes().crash_at.lock().unwrap()=Some(died);
        let advanced=crate::provider_transition::advance(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>),&task).await;
        assert_eq!(move_steps(&slice).last().map(String::as_str),Some(died.key()),"the daemon died right after {died:?}: {advanced:?}");
        slice.domain.stop_sdk_owners();slice.domain.selection_changes().die();
        let domain=slice.restart();domain.enable_sdk(slice.backend.clone());
        let(pulse,mut changed)=tokio::sync::watch::channel(0_u64);domain.before_owner_publish(move||pulse.send_modify(|count|*count+=1));
        advance_until_moved(&slice,&domain,&task,&mut changed).await;
        let state=domain.state().unwrap();
        let admitted=state.lifecycle_journal[&task].iter().filter(|record|matches!(record,LifecycleRecord::Admitted{..})).count();
        assert_eq!(admitted,2,"a restart after {died:?} starts no second node for the move");
        assert_eq!(state.tasks[&task].account_key(),AccountKey::native(Provider::Claude));
        domain.stop_sdk_owners();
    }
}

#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_task_whose_host_was_resumed_after_it_ended_moves_too(){
    use crate::domain_store::provider_transition::Phase;
    let slice=Slice::new();let task:TaskId=TASK.into();
    working_on_codex(&slice);
    slice.domain.stop_sdk_owners();
    let resumed=adopt(slice.domain.clone(),&slice.backend,task.clone(),Some(&slice.plugin)).unwrap();
    assert!(slice.domain.state().unwrap().lifecycle_journal[&task].iter().any(|record|matches!(record,LifecycleRecord::HostEnded{..})),"the first host's end is recorded and a host that resumes the same execution runs");
    // The move is requested before the resumed host's owner runs: an owner that ran first could hand
    // the continuation to the host, whose held turn then leaves the task with nothing to start from.
    request_move(&slice);
    slice.domain.add_sdk_owner(Owner::spawn(resumed));
    // Its owner queues the continuation on its next cycle after the host is ready, and the move holds it.
    let mut published=slice.domain.subscribe();
    let ready=published.wait_for(|_|crate::provider_transition::ready_in(slice.domain.read().state(),&task).unwrap());
    if tokio::time::timeout(std::time::Duration::from_secs(60),ready).await.is_err(){panic!("the resumed task never became ready to start: {}",where_the_task_is(&slice))}
    let(pulse,mut changed)=tokio::sync::watch::channel(0_u64);slice.domain.before_owner_publish(move||pulse.send_modify(|count|*count+=1));
    assert_eq!(crate::provider_transition::advance(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>),&task).await.unwrap(),Phase::TargetAdmitted);
    until_moved(&slice,&mut changed).await;
    let state=slice.domain.state().unwrap();
    assert_eq!(state.tasks[&task].account_key(),AccountKey::native(Provider::Claude));
    assert_eq!(state.lifecycle_journal[&task].iter().filter(|record|matches!(record,LifecycleRecord::Admitted{..})).count(),2);
    slice.domain.stop_sdk_owners();
}

// 16 November: the owner of a task's resumed host handed it the task's next message and was stopped
// before the host's receipt reached it, so the handoff stayed uncertain. A move to another provider
// ended that host, which is never archived: nothing read the receipt its folder kept, and the new
// node's admission was refused for an unresolved dispatch, again on every try.
#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_move_requested_while_the_resumed_host_takes_its_message_admits_the_new_node(){
    for handoff in ["claimed","offered","uncertain"]{
        let slice=Slice::new();let task:TaskId=TASK.into();
        working_on_codex(&slice);
        slice.domain.stop_sdk_owners();
        let mut resumed=adopt(slice.domain.clone(),&slice.backend,task.clone(),Some(&slice.plugin)).unwrap();
        let claimed=match handoff{"claimed"=>resumed.claim_and_record_without_sending(),"offered"=>resumed.claim_record_and_offer_without_receipt(),_=>resumed.claim_record_and_offer_with_an_uncertain_receipt()};
        assert!(claimed,"the resumed host's owner claimed the continuation");
        request_move(&slice);
        let(pulse,mut changed)=tokio::sync::watch::channel(0_u64);slice.domain.before_owner_publish(move||pulse.send_modify(|count|*count+=1));
        let advanced=crate::provider_transition::advance(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>),&task).await;
        assert!(advanced.is_ok(),"{handoff}: the move went on after {:?}: {advanced:?}, {}",move_steps(&slice),where_the_task_is(&slice));
        until_moved(&slice,&mut changed).await;
        assert_eq!(slice.domain.state().unwrap().tasks[&task].account_key(),AccountKey::native(Provider::Claude));
        drop(resumed);
        slice.domain.stop_sdk_owners();
    }
}

// 10 November: a task's replacement host claimed its next message and died before the command was
// recorded, after the end of the host before it was already committed. Its move to another provider
// took that end as the source's and kept the claim: the new node's admission was refused for an
// unresolved dispatch, again on every try. The move ends the dead host and settles its claim first.
#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_move_from_a_dead_host_that_left_a_claimed_message_settles_it_and_admits_the_new_node(){
    use crate::domain_store::provider_transition::Phase;
    let slice=Slice::new();let task:TaskId=TASK.into();
    working_on_codex(&slice);
    slice.domain.stop_sdk_owners();
    let mut resumed=adopt(slice.domain.clone(),&slice.backend,task.clone(),Some(&slice.plugin)).unwrap();
    slice.run(&Actor::System,"told",Command::TellNode{task_id:TASK.into(),text:"Add the changelog".into(),from_user:false,answers:None});
    resumed.sealed();
    let permit=resumed.permits.pop_back().expect("the message waits for the host");
    resumed.domain.own(resumed.scope.clone(),|owner|owner.claim(permit)).unwrap();
    let _abandoned=resumed.sealed().attempts.pop().unwrap();
    resumed.stop().unwrap();
    drop(resumed);
    let left:i64=slice.observer().query_row("SELECT id FROM lifecycle_dispatches WHERE task_id=?1 AND status='claimed'",[TASK],|row|row.get(0)).expect("the dead host left its claim");
    let status=|slice:&Slice|->String{slice.observer().query_row("SELECT status FROM lifecycle_dispatches WHERE id=?1",[left],|row|row.get(0)).unwrap()};
    request_move(&slice);
    let(pulse,mut changed)=tokio::sync::watch::channel(0_u64);slice.domain.before_owner_publish(move||pulse.send_modify(|count|*count+=1));
    let advanced=crate::provider_transition::advance(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>),&task).await.unwrap();
    assert_eq!(status(&slice),"rejected","the move settled what the dead host claimed: it never got it");
    assert_eq!(advanced,Phase::TargetAdmitted);
    until_moved(&slice,&mut changed).await;
    assert_eq!(slice.domain.state().unwrap().tasks[&task].account_key(),AccountKey::native(Provider::Claude));
    slice.domain.stop_sdk_owners();
}

#[cfg(feature = "real-hosts")]
#[test]
fn a_test_that_leaves_a_codex_host_running_fails_and_the_host_ends_with_it() {
    let slice = Slice::new();
    configured(&slice, "complete");
    let driver = launch(&slice);
    let processes = alondra_process_group::members(driver.worker.host_group().unwrap()).unwrap();
    drop(driver);
    assert!(processes.iter().all(|process| alondra_process_group::alive(process).unwrap()), "a dropped owner leaves its host running");
    let failure = catch_unwind(AssertUnwindSafe(|| drop(slice))).unwrap_err();
    let message = failure.downcast_ref::<String>().unwrap();
    assert!(message.starts_with("the test left SDK hosts running: sdk-"), "{message}");
    assert_eq!(survivors(&processes), Vec::<String>::new(), "the Codex host's group ended with the test");
}

/// The test process `a_test_process_killed_mid_test_leaves_no_codex_host_and_no_folder` kills.
#[cfg(feature = "real-hosts")]
#[test]
#[ignore = "started by a_test_process_killed_mid_test_leaves_no_codex_host_and_no_folder"]
fn a_test_process_holding_a_codex_host() {
    let slice = Slice::new();
    configured(&slice, "complete");
    let driver = launch(&slice);
    println!("\nholding {} {}", driver.worker.host_group().unwrap(), slice.hosts.root.display());
    loop {
        std::thread::park();
    }
}

#[cfg(feature = "real-hosts")]
#[test]
fn a_test_process_killed_mid_test_leaves_no_codex_host_and_no_folder() {
    use std::io::Read;
    let mut owner = test_process_holding("sdk_owner::codex_tests::a_test_process_holding_a_codex_host");
    let mut errors = owner.stderr.take().unwrap();
    let holding = host_announcement(&mut owner);
    let (group, root) = holding.split_once(' ').unwrap();
    let processes = alondra_process_group::members(group.parse().unwrap()).unwrap();
    assert!(!processes.is_empty(), "the Codex host runs");
    owner.kill().unwrap();
    owner.wait().unwrap();
    let mut said = String::new();
    errors.read_to_string(&mut said).unwrap();
    assert_eq!(survivors(&processes), Vec::<String>::new(), "the reaper killed the Codex host's group: {said}");
    assert!(!Path::new(root).parent().unwrap().exists(), "the reaper removed the hosts' folder: {said}");
}

// 2026-11-10, t-task-list-queue-block: Codex's usage limit ended a turn whose end the domain
// refused to record, and the hold the limit puts on the task went with it. The task went on
// receiving the inputs queued after it: each a turn of a few seconds that the limit ended again,
// holding a working slot while tasks that could run on Claude waited. Also t-usage-limit-hold-on-refused-turn:
// the refused end leaves no card about a lost host.
#[cfg(not(feature = "real-hosts"))]
#[test]
fn a_usage_limit_whose_turn_end_the_domain_refuses_still_holds_the_task_and_its_queued_inputs() {
    let slice = Slice::new();
    let trace = configured(&slice, "quota");
    let mut driver = launch(&slice);
    crate::domain_store::refuse_next(crate::domain_store::Refuse::TurnEnd);
    slice.settle(&mut driver);
    let task = TaskId::from(TASK);
    let held = |slice: &Slice| slice.domain.state().unwrap().claude_held().iter().filter(|held| held.task == task && held.hold == alondra_domain_model::ProviderHold::Usage).count();
    let turns = |trace: &Path| transcript(trace).iter().filter(|request| request["method"] == "turn/start").count();
    assert_eq!(held(&slice), 1, "the limit holds the task although its turn end was refused");
    assert_eq!(slice.domain.state().unwrap().live_state(&task), Some(alondra_domain::LiveState::WaitingCapacity(alondra_domain::Capacity::Usage)), "the task holds no working slot");
    assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_none(), "no card about a lost host");

    slice.run(&system(), "queued-after-the-limit", Command::TellNode { task_id: task.clone(), text: "Carry on with the queue".into(), from_user: false, answers: None });

    assert_eq!(driver.pending_permits(), 0, "an input queued while the limit stands is not handed to the host");
    assert_eq!(turns(&trace), 1, "no turn starts before the limit is over");
    assert_eq!(held(&slice), 1, "the limit still holds the task");
    driver.stop().unwrap();
}

/// What the move is at once the daemon's passes can take it no further.
pub async fn settled_move(slice:&Slice)->String{
    let mut changed=slice.domain.subscribe();
    tokio::time::timeout(std::time::Duration::from_secs(60),async{
        loop{
            crate::provider_transition::pass(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>)).await;
            let last=move_steps(slice).last().cloned().unwrap_or_default();
            if matches!(last.as_str(),"done"|"aborted"){return last}
            changed.changed().await.unwrap();
        }
    }).await.unwrap_or_else(|_|panic!("the move stopped short of an outcome at {:?}",move_steps(slice).last()))
}
/// Waits, passing as the daemon does, until a node of the task runs on the account it moved to: a
/// move whose node rested by then defers its start to a later pass.
#[cfg(not(feature = "real-hosts"))]
async fn started_on_the_new_account(slice:&Slice){
    let mut changed=slice.domain.subscribe();
    tokio::time::timeout(std::time::Duration::from_secs(60),async{
        while admissions(slice)<2{
            crate::provider_transition::pass(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>)).await;
            if admissions(slice)<2{changed.changed().await.unwrap();}
        }
    }).await.expect("no node started on the account the task moved to");
}
/// The context the move handed to the task's next node, as its journal recorded it: what that node
/// starts from, whether it starts at once or on a later pass.
#[cfg(not(feature = "real-hosts"))]
fn handed_context(slice:&Slice)->String{
    let observer=slice.observer();
    let facts:String=observer.query_row("SELECT facts FROM provider_transition_steps WHERE task_id=?1 AND phase='context_ready' ORDER BY sequence DESC LIMIT 1",[TASK],|row|row.get(0)).unwrap();
    serde_json::from_str::<serde_json::Value>(&facts).unwrap()["context"].as_str().expect("the handed context").to_owned()
}
#[cfg(not(feature = "real-hosts"))]
pub fn paused_by_the_user(slice:&Slice)->bool{
    Slice::lifecycle(&*slice.domain).cards().iter().any(|(_,reason)|*reason==alondra_domain::WaitReason::Pause)
}
#[cfg(not(feature = "real-hosts"))]
pub fn admissions(slice:&Slice)->usize{
    slice.domain.state().unwrap().lifecycle_journal[&TaskId::from(TASK)].iter().filter(|record|matches!(record,LifecycleRecord::Admitted{..})).count()
}
fn source_host(slice:&Slice)->PathBuf{
    let instance=Slice::lifecycle(&*slice.domain).execution().unwrap().instance().as_str().to_owned();
    slice.backend.for_provider(Provider::Codex,slice.domain.home()).unwrap().state_root.join(instance)
}


// 2026-11-15: Codex ran out until Wednesday and its limit
// held the task. The user moved it to Claude and the move finished, but the task kept waiting for
// Codex's reset and no node started on Claude.
#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_task_held_by_the_codex_limit_starts_on_the_account_it_moved_to(){
    let slice=Slice::new();let task:TaskId=TASK.into();
    configured(&slice,"quota");claude_ready(&slice);
    on_branch(&slice.worktree,"release-notes");
    slice.domain.enable_sdk(slice.backend.clone());
    let mut driver=launch(&slice);
    slice.settle(&mut driver);
    let held=|slice:&Slice|slice.domain.state().unwrap().claude_held().iter().filter(|held|held.task==task&&held.hold==alondra_domain_model::ProviderHold::Usage).count();
    assert_eq!(held(&slice),1,"Codex's limit holds the task");
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    request_move(&slice);
    assert_eq!(settled_move(&slice).await,"done");
    assert_eq!(held(&slice),0,"the task no longer waits for Codex's reset");
    let mut changed=slice.domain.subscribe();
    while admissions(&slice)<2{
        crate::provider_transition::pass(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>)).await;
        if admissions(&slice)<2{tokio::time::timeout(std::time::Duration::from_secs(60),changed.changed()).await.expect("no node started on the account it moved to").unwrap();}
    }
    assert_eq!(slice.domain.state().unwrap().tasks[&task].account_key(),AccountKey::native(Provider::Claude));
    slice.domain.stop_sdk_owners();
}

#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_resting_task_moves_at_once(){
    let slice=Slice::new();let task:TaskId=TASK.into();
    let source=working_on_codex(&slice);
    let targets=vec![DeliveryTarget::Text{text:"The release notes".into()}];
    slice.run(&Actor::Agent{agent_id:source.clone()},"deliver-notes",Command::PresentResult{
        checklist:vec![],attachments:vec![],task_id:task.clone(),interaction_id:"notes".into(),
        body:"The release notes are written.".into(),targets:targets.clone(),is_final:true,nothing_to_review:false,
        card:CardSpec::delivery("Review the release notes",&targets,true),
    });
    request_move(&slice);
    assert_eq!(settled_move(&slice).await,"done");
    for _ in 0..3{crate::provider_transition::pass(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>)).await;}
    let state=slice.domain.state().unwrap();
    assert!(state.tasks[&task].pending_selection.is_none());
    assert_eq!(admissions(&slice),1,"no node starts until something resumes it");
    assert_eq!(Slice::lifecycle(&*slice.domain).phase(),alondra_domain::TaskPhase::Delivered);
    slice.domain.stop_sdk_owners();
}

// 2026-11-27 to 2026-12-04: 17 cards «Relaunch or cancel» after the user moved a task to another
// account while the Mac had no room for one more node. The move left the task without a node until
// the gate let it start on the new account, and that wait read as a launched task whose node had
// closed.
#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_task_moved_while_the_gate_has_no_room_waits_for_room_without_a_card_and_starts_on_the_new_account(){
    let slice=Slice::new();let task:TaskId=TASK.into();
    configured(&slice,"quota");claude_ready(&slice);
    on_branch(&slice.worktree,"release-notes");
    slice.domain.enable_sdk(slice.backend.clone());
    let mut driver=launch(&slice);
    slice.domain.record_model_decision(&crate::domain_store::model_metrics::Decision{
        task_id:task.0.clone(),request_id:slice.domain.state().unwrap().tasks[&task].request_id.0.clone(),agent_id:Some(driver.agent().0.clone()),at:alondra_core::now_millis(),
        kind:crate::domain_store::model_metrics::DecisionKind::Launch,model:None,effort:None,approach:None,
        chosen_by:ModelChooser::Orchestrator,reason:None,title:"Codex release notes".into(),provider:Some(Provider::Codex),tags:None,
    }).unwrap();
    slice.settle(&mut driver);
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    let limit=|slots|slice.domain.admission().tune(crate::admission::Tuning{spacing:0,limit:Some(crate::admission::Limit::Fixed(slots))});
    limit(0);
    request_move(&slice);
    assert_eq!(settled_move(&slice).await,"done");
    for _ in 0..3{crate::provider_transition::pass(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>)).await;}
    crate::start_retries::react(&*slice.domain,slice.domain.home()).await.unwrap();
    let state=slice.domain.state().unwrap();
    assert_eq!(admissions(&slice),1,"the gate let it start on the new account with no room");
    let facts=crate::start_failures::facts(&*slice.domain,&state).unwrap();
    assert_eq!(state.holder(&state.tasks[&task],&facts[&task]),Ok(alondra_domain_model::Holder::Gate(alondra_domain_model::GateCause::Room)),"the task waits for room");
    assert!(state.open_start_problem(&task).is_none(),"no card asks to relaunch or cancel the task");
    limit(1);
    started_on_the_new_account(&slice).await;
    crate::start_retries::react(&*slice.domain,slice.domain.home()).await.unwrap();
    let state=slice.domain.state().unwrap();
    assert_eq!(state.tasks[&task].account_key(),AccountKey::native(Provider::Claude));
    assert!(state.open_start_problem(&task).is_none(),"no card once it started there");
    slice.domain.stop_sdk_owners();
}

/// An earlier task this one built on ended with a long final result; every task that builds on it
/// reads an excerpt of it.
#[cfg(not(feature = "real-hosts"))]
fn built_on_a_compacted_result(slice:&Slice)->String{
    let earlier:TaskId="journal-robustness".into();
    slice.run(&Actor::Orchestrator{generation:0},"earlier-task",Command::CreateTask{priority: Default::default(),
        plan_items:None,continues:None,task_id:earlier.clone(),request_id:"sdk-slice-request".into(),title:"Make the journal robust".into(),
        agent_id:None,review_prs:false,dependencies:BTreeSet::new(),stack:None,launch:Some(LaunchPlan::new("journal",slice.worktree.to_str().unwrap())),
    });
    slice.run(&system(),"earlier-node",Command::RegisterAgent{agent_id:"journal-node".into(),name:"Journal".into(),at:0});
    slice.run(&user(),"assign-earlier",Command::AssignTask{task_id:earlier.clone(),agent_id:"journal-node".into(),model:None});
    let targets=vec![DeliveryTarget::Text{text:"The journal batches its writes".into()}];
    let body=format!("The journal batches its writes.\n\n{}","Every step the node measured is listed here. ".repeat(200));
    slice.run(&Actor::Agent{agent_id:"journal-node".into()},"earlier-result",Command::PresentResult{
        checklist:vec![],attachments:vec![],task_id:earlier.clone(),interaction_id:"journal-final".into(),body,targets:targets.clone(),
        is_final:true,nothing_to_review:false,card:CardSpec::delivery("Review the journal changes",&targets,true),
    });
    slice.run(&user(),"accept-earlier",Command::AcceptDelivery{presentation_id:"journal-final".into(),targets});
    slice.run(&system(),"end-earlier",Command::RecordNodeEnd{task_id:earlier.clone(),end:NodeEnd::Closed,agent_id:None});
    slice.run(&Actor::Orchestrator{generation:0},"depend-on-earlier",Command::SetDependencies{task_id:TASK.into(),dependencies:BTreeSet::from([earlier.clone()]),stack:None,reason:None});
    slice.domain.retain(alondra_core::now_millis()).unwrap();
    let state=slice.domain.state().unwrap();let whole=state.with_details_of([&earlier]).unwrap();
    let result=&whole.interactions[&alondra_domain_model::InteractionId::from("journal-final")];
    assert!(!result.shortened,"an ended task's result keeps its whole text");
    result.body.lines().next().unwrap().to_owned()
}

// Found in use: every task that built on an ended task with a long result refused to move,
// «Critical task context is incomplete», naming that other task's settled result.
#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_task_built_on_an_ended_task_whose_result_was_compacted_moves(){
    let slice=Slice::new();let task:TaskId=TASK.into();
    let excerpt=built_on_a_compacted_result(&slice);
    working_on_codex(&slice);
    request_move(&slice);
    assert_eq!(settled_move(&slice).await,"done","the move ends: {:?}",slice.domain.state().unwrap().tasks[&task].move_refused);
    started_on_the_new_account(&slice).await;
    let state=slice.domain.state().unwrap();
    assert!(state.tasks[&task].move_refused.is_none());
    assert_eq!(state.tasks[&task].account_key(),AccountKey::native(Provider::Claude));
    let prompt=slice.prompts().into_iter().find(|prompt|prompt.contains("The user moved this task to claude/default")).expect("Claude is told about the move");
    assert!(prompt.contains(&excerpt),"the new node reads the earlier result's excerpt: {prompt}");
    slice.domain.stop_sdk_owners();
}

/// An earlier task this one builds on, ended with a final result of about `size` characters.
#[cfg(not(feature = "real-hosts"))]
fn built_on_an_ended_task(slice:&Slice,earlier:&str,size:usize){
    let earlier:TaskId=earlier.into();
    slice.run(&Actor::Orchestrator{generation:0},&format!("{earlier}-task"),Command::CreateTask{priority: Default::default(),
        plan_items:None,continues:None,task_id:earlier.clone(),request_id:"sdk-slice-request".into(),title:format!("Research {earlier}"),
        agent_id:None,review_prs:false,dependencies:BTreeSet::new(),stack:None,launch:Some(LaunchPlan::new(&earlier.to_string(),slice.worktree.to_str().unwrap())),
    });
    let node=format!("{earlier}-node");
    slice.run(&system(),&format!("{earlier}-register"),Command::RegisterAgent{agent_id:node.as_str().into(),name:node.clone(),at:0});
    slice.run(&user(),&format!("{earlier}-assign"),Command::AssignTask{task_id:earlier.clone(),agent_id:node.as_str().into(),model:None});
    let targets=vec![DeliveryTarget::Text{text:format!("The {earlier} findings")}];
    let body=format!("The {earlier} findings.\n\n{}","Each measurement the node took is listed with its source. ".repeat(size/58));
    slice.run(&Actor::Agent{agent_id:node.as_str().into()},&format!("{earlier}-result"),Command::PresentResult{
        checklist:vec![],attachments:vec![],task_id:earlier.clone(),interaction_id:format!("{earlier}-final").into(),body,targets:targets.clone(),
        is_final:true,nothing_to_review:false,card:CardSpec::delivery("Review the findings",&targets,true),
    });
    slice.run(&user(),&format!("{earlier}-accept"),Command::AcceptDelivery{presentation_id:format!("{earlier}-final").into(),targets});
    slice.run(&system(),&format!("{earlier}-end"),Command::RecordNodeEnd{task_id:earlier,end:NodeEnd::Closed,agent_id:None});
}

// 2026-11-15: a task built on four research tasks, told fourteen things while it worked, the last
// an 18,000-character brief, refused to move: «Critical task context is incomplete», naming that
// last input. Its text was stored whole; the context only had a fixed 32,000-character budget, the
// work it built on took most of it, and a source that did not fit read as a missing one.
#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_task_built_on_four_tasks_and_told_a_long_brief_moves_with_every_input_whole(){
    let slice=Slice::new();let task:TaskId=TASK.into();
    let earlier=[("volume-research",2_300),("volume-measure",3_800),("volume-layout",3_100),("volume-cleanup",6_100)];
    for (id,size) in earlier{built_on_an_ended_task(&slice,id,size);}
    slice.run(&Actor::Orchestrator{generation:0},"depend-on-research",Command::SetDependencies{task_id:task.clone(),
        dependencies:earlier.iter().map(|(id,_)|TaskId::from(*id)).collect(),stack:None,reason:None});
    working_on_codex(&slice);
    let inputs:Vec<String>=(0..13).map(|n|format!("Input {n:02}. {}","Keep the doctor's checks read-only on the volume. ".repeat(40))).chain(
        std::iter::once(format!("The brief. {}","Report each worktree's size, owner and age in the doctor's output. ".repeat(270)))).collect();
    for (n,text) in inputs.iter().enumerate(){
        slice.run(&system(),&format!("input-{n}"),Command::TellNode{task_id:task.clone(),text:text.clone(),from_user:false,answers:None});
    }
    request_move(&slice);
    assert_eq!(settled_move(&slice).await,"done","the move ends: {:?}",slice.domain.state().unwrap().tasks[&task].move_refused);
    let context=handed_context(&slice);
    for text in &inputs{assert!(context.contains(text.as_str()),"every input reaches the new node whole: {}",&text[..20]);}
    for (id,_) in earlier{assert!(context.contains(&format!("The {id} findings.")),"the work it builds on reaches the new node: {id}");}
    slice.domain.stop_sdk_owners();
}

// Found in use: a task told many things while it worked refused to move once its inputs passed the
// context limit, «Critical task context is incomplete», naming inputs and work it still had.
#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_task_told_more_than_its_context_held_moves_with_every_input(){
    let slice=Slice::new();let task:TaskId=TASK.into();
    let excerpt=built_on_a_compacted_result(&slice);
    working_on_codex(&slice);
    let filler="The Mac has room for one more node again, so the node carries on. ".repeat(14);
    for n in 0..40{
        slice.run(&system(),&format!("notice-{n}"),Command::TellNode{task_id:task.clone(),text:format!("Notice {n:02}. {filler}"),from_user:false,answers:None});
    }
    slice.run(&system(),"newest",Command::TellNode{task_id:task.clone(),text:"Extend the task: also cover the closing path".into(),from_user:false,answers:None});
    request_move(&slice);
    assert_eq!(settled_move(&slice).await,"done","the move ends: {:?}",slice.domain.state().unwrap().tasks[&task].move_refused);
    let context=handed_context(&slice);
    assert!(context.contains("Extend the task: also cover the closing path"),"the newest input reaches the new node: {context}");
    for n in 0..40{assert!(context.contains(&format!("Notice {n:02}. {filler}")),"every earlier input reaches the new node whole: notice {n}");}
    assert!(context.contains(&excerpt),"the work it builds on reaches the new node: {context}");
    slice.domain.stop_sdk_owners();
}

// Found by the whole-machine model: a delivery moved while the user reviewed it read as starting
// for ever, and once the user sent it back nothing started it on the account it moved to.

#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_task_whose_host_died_moves(){
    let slice=Slice::new();let task:TaskId=TASK.into();
    working_on_codex(&slice);
    slice.domain.stop_sdk_owners();
    request_move(&slice);
    assert_eq!(settled_move(&slice).await,"done");
    assert_eq!(slice.domain.state().unwrap().tasks[&task].account_key(),AccountKey::native(Provider::Claude));
    slice.domain.stop_sdk_owners();
}

#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_task_whose_adopted_host_has_no_process_moves_or_is_refused(){
    let slice=Slice::new();let task:TaskId=TASK.into();
    working_on_codex(&slice);
    slice.domain.stop_sdk_owners();
    let adopted=adopt(slice.domain.clone(),&slice.backend,task.clone(),Some(&slice.plugin)).unwrap();
    let group=adopted.worker.host_group().unwrap();
    slice.hosts.kill(group);
    drop(adopted);
    request_move(&slice);
    let outcome=settled_move(&slice).await;
    let state=slice.domain.state().unwrap();
    assert!(state.tasks[&task].pending_selection.is_none(),"the move leaves nothing pending: {outcome}");
    match outcome.as_str(){
        "done"=>{}
        "aborted"=>assert!(state.tasks[&task].move_refused.as_ref().is_some_and(|refused|!refused.reason.is_empty()),"a refused move says why"),
        other=>panic!("the move ended in {other}"),
    }
    slice.domain.stop_sdk_owners();
}

#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_move_that_cannot_prove_its_source_ended_is_refused_with_its_reason(){
    let slice=Slice::new();let task:TaskId=TASK.into();
    working_on_codex(&slice);
    slice.domain.stop_sdk_owners();
    let before=slice.domain.state().unwrap().tasks[&task].selection.clone();
    let host=source_host(&slice);
    request_move(&slice);
    std::fs::remove_dir_all(&host).unwrap();
    assert_eq!(settled_move(&slice).await,"aborted");
    let state=slice.domain.state().unwrap();let held=&state.tasks[&task];
    assert!(held.pending_selection.is_none());
    assert_eq!(held.selection,before,"the task keeps the selection it had");
    assert_eq!(held.account_key().provider,Provider::Codex);
    let refused=held.move_refused.as_ref().expect("the task says why it did not move");
    assert_eq!(refused.account,AccountKey::native(Provider::Claude));
    assert!(!refused.reason.is_empty());
    assert!(!crate::provider_transition::moving(&*slice.domain,&task));
    assert!(!crate::provider_transition::holds_execution(&*slice.domain,&task),"the task takes inputs again");
    slice.domain.stop_sdk_owners();
}

#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_stored_uncertain_move_is_aborted_on_the_first_pass(){
    use crate::domain_store::provider_transition::Phase;
    let slice=Slice::new();let task:TaskId=TASK.into();
    working_on_codex(&slice);
    request_move(&slice);
    let id=slice.domain.store.lock().unwrap().provider_transition(&task).unwrap().unwrap().plan.id;
    let scope=alondra_store::AuthorityScope::new(slice.domain.read().state().data_epoch.clone()).unwrap();
    slice.domain.own(scope,|owner|owner.provider_transition_phase(&id,Phase::Requested,Phase::Uncertain,serde_json::json!({"reason":"An older daemon could not tell how the move went"}))).unwrap();
    crate::provider_transition::pass(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>)).await;
    assert_eq!(move_steps(&slice).last().map(String::as_str),Some("aborted"));
    let state=slice.domain.state().unwrap();
    assert!(state.tasks[&task].pending_selection.is_none());
    assert_eq!(state.tasks[&task].move_refused.as_ref().unwrap().reason,"An older daemon could not tell how the move went");
    slice.domain.stop_sdk_owners();
}

#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_task_created_with_a_codex_launch_plan_starts_on_codex() {
    use alondra_core::accounts::AccountsConfig;
    let slice = Slice::new();
    let trace = configured(&slice, "complete");
    let mut accounts = AccountsConfig::fresh();
    accounts.connect(Provider::Claude); accounts.connect(Provider::Codex);
    std::fs::write(alondra_core::options::path_in(&slice._home), accounts.to_toml()).unwrap();
    let plan = LaunchPlan { model: Some("codex/fixture-model".into()),
        ..LaunchPlan::new("release-notes", slice.worktree.to_str().unwrap()) };
    slice.domain.store.lock().unwrap().sqlite_mut().set_launch_plan(&TASK.into(), &plan, 1).unwrap();
    slice.domain.enable_sdk(slice.backend.clone());
    slice.domain.admission().ignore_mac();
    slice.domain.admission().tune(crate::admission::Tuning { spacing: 0, limit: Some(crate::admission::Limit::Fixed(4)) });
    let mut changed = slice.domain.subscribe();
    crate::auto_launch::pass(&*slice.domain, &slice._home).await.unwrap();
    loop {
        let state = slice.domain.state().unwrap();
        if state.lifecycle_journal[&TaskId::from(TASK)].iter().any(|record| matches!(record, LifecycleRecord::TurnStarted { .. })) {
            assert_eq!(state.tasks[&TaskId::from(TASK)].provider, Provider::Codex);
            break;
        }
        tokio::time::timeout(std::time::Duration::from_secs(60), changed.changed()).await.expect("the Codex plan never started").unwrap();
    }
    assert!(transcript(&trace).iter().any(|message| message["method"] == "thread/start"));
    slice.domain.stop_sdk_owners();
}

#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_reopened_task_with_unproven_claude_history_starts_codex_from_the_queue_without_retrying() {
    use alondra_core::accounts::AccountsConfig;

    let slice = Slice::new();
    let trace = configured(&slice, "complete");
    let mut accounts = AccountsConfig::fresh();
    accounts.connect(Provider::Claude);
    accounts.connect(Provider::Codex);
    std::fs::write(alondra_core::options::path_in(&slice._home), accounts.to_toml()).unwrap();
    slice.run(&system(), "reopen-account-order", Command::RecordAccountConfiguration {
        order: slice.domain.state().unwrap().accounts.iter().map(|account| AccountKey::new(account.provider, account.id.clone())).collect(),
        version: alondra_core::accounts::config_version(&accounts),
    });

    let approved = "# Publish the release notes\n\n- [ ] Preserve the approved release scope\n- [ ] Verify the published text\n";
    let targets = vec![DeliveryTarget::Text { text: "The release notes proposal".into() }];
    slice.run(&system(), "reporter", Command::RegisterAgent { agent_id: "reporter".into(), name: "Release notes report".into(), at: 0 });
    slice.run(&user(), "assign-reporter", Command::AssignTask { task_id: TASK.into(), agent_id: "reporter".into(), model: None });
    slice.run(&Actor::Agent { agent_id: "reporter".into() }, "report-plan", Command::PresentResult {
        checklist: vec![], attachments: vec![], task_id: TASK.into(), interaction_id: "report".into(),
        body: "The release notes can be published with the proposed checks.".into(), targets: targets.clone(),
        is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the release notes proposal", &targets, true).plan(approved),
    });
    slice.run(&user(), "approve-report-plan", Command::DecideProposedPlan {
        presentation_id: "report".into(), targets, choice: PlanChoice::Implement,
    });
    slice.run(&system(), "close-reporter", Command::RecordNodeEnd {
        task_id: TASK.into(), end: NodeEnd::Closed, agent_id: Some("reporter".into()),
    });
    let task = TaskId::from("reopened-build");
    let mission = "Publish the release notes. Keep the complete mission after reopening.";
    let plan = LaunchPlan {
        mission: Some(mission.into()), model: Some("claude/sonnet".into()), reason: Some("Prepare the approved release notes".into()),
        ..LaunchPlan::new("release-notes", slice.worktree.to_str().unwrap())
    };
    slice.run(&Actor::Orchestrator { generation: 0 }, "create-implementation", Command::CreateTask { priority: Default::default(),
        plan_items: None, continues: None, task_id: task.clone(), request_id: "implement-report".into(), title: "Publish the release notes".into(),
        agent_id: None, review_prs: false, dependencies: BTreeSet::new(), stack: None, launch: Some(plan),
    });
    let checklist = slice.domain.state().unwrap().checklists[&task].clone();
    let mut original = start(slice.domain.clone(), &slice.backend, Launch {
        task: task.clone(), name: "Release notes".into(), directory: slice.worktree.display().to_string(),
        prompt: mission.into(), plugin: slice.plugin.clone(), options: LaunchOptions::default(), model: None,
        account: AccountId::default_account(),
    }).unwrap();
    let old_node = original.agent().clone();
    slice.domain.record_model_decision(&crate::domain_store::model_metrics::Decision {
        task_id: task.0.clone(), request_id: "implement-report".into(), agent_id: Some(old_node.0.clone()), at: alondra_core::now_millis(),
        kind: crate::domain_store::model_metrics::DecisionKind::Launch, model: Some("sonnet".into()), effort: None, approach: None,
        chosen_by: ModelChooser::Orchestrator, reason: Some("Original Claude launch".into()), title: "Publish the release notes".into(),
        provider: Some(Provider::Claude), tags: None,
    }).unwrap();
    assert!(slice.domain.store.lock().unwrap().task_was_launched(&task).unwrap());
    let refusal = require_recoverable_session(&*slice.domain, &slice.backend, &task, Provider::Claude,
        &AccountId::default_account(), slice.worktree.to_str().unwrap()).unwrap_err();
    assert!(refusal.to_string().contains("The original native session cannot be proven"), "{refusal}");
    slice.run(&user(), "cancel-implementation", Command::CancelTask { task_id: task.clone(), reason: None });
    original.stop().unwrap();
    drop(original);
    slice.run(&system(), "close-original", Command::RecordNodeEnd {
        task_id: task.clone(), end: NodeEnd::Closed, agent_id: Some(old_node.clone()),
    });
    let terminal = slice.domain.state().unwrap();
    assert_eq!(terminal.tasks[&task].state, alondra_domain_model::TaskState::Cancelled);
    crate::domain_orchestrator_tools::update_launch_plan(&*slice.domain, &slice._home, serde_json::from_value(serde_json::json!({
        "task_id": task, "changes": {"model": "codex/fixture-model", "reasoning_effort": "high"},
    })).unwrap()).unwrap();
    assert_eq!(slice.domain.launch_plan(&task).unwrap().unwrap().mission.as_deref(), Some(mission));
    assert_eq!(*slice.domain.state().unwrap(), *terminal, "preparing the provider must not reopen or rewrite the task");
    assert_eq!(slice.domain.state().unwrap().checklists[&task], checklist);

    slice.domain.enable_sdk(slice.backend.clone());
    slice.domain.admission().ignore_mac();
    let before_starts = slice.starts();
    crate::admission::pass_at(&*slice.domain, &slice._home, alondra_core::now_millis()).await.unwrap();
    crate::auto_launch::pass(&*slice.domain, &slice._home).await.unwrap();
    assert_eq!(slice.starts(), before_starts, "admission between updating and reopening starts no node");
    assert!(!trace.exists(), "Codex has not started while the task is terminal");
    {
        let store = slice.domain.store.lock().unwrap();
        assert!(store.launch_queue().unwrap().is_empty());
        assert!(store.start_retries().unwrap().is_empty());
    }
    slice.run(&Actor::Orchestrator { generation: 0 }, "reopen-implementation", Command::ReopenTask { task_id: task.clone() });
    assert_eq!(slice.domain.store.lock().unwrap().launch_queue().unwrap()[0].body["body"]["model"], "codex/fixture-model");
    let mut changed = slice.domain.subscribe();
    crate::admission::pass_at(&*slice.domain, &slice._home, alondra_core::now_millis()).await.unwrap();
    let new_node = slice.domain.state().unwrap().tasks[&task].agent_id.clone()
        .expect("the first queue pass starts the reopened task instead of recording a retry");
    assert_ne!(new_node, old_node);
    loop {
        let state = slice.domain.state().unwrap();
        let lifecycle = state.lifecycle_of(&task).unwrap();
        if lifecycle.execution().is_some_and(|execution| execution.node() == &new_node)
            && lifecycle.activity() == ActivityView::Resting && lifecycle.pending_inputs().is_empty()
            && state.lifecycle_journal[&task].iter().filter(|record| matches!(record, LifecycleRecord::TurnEnded { .. })).count() == 1 + usize::from(alondra_domain::EMPTY_TURN_WAKES) { break; }
        changed.changed().await.unwrap();
    }
    let state = slice.domain.state().unwrap();
    assert_eq!(state.tasks[&task].provider, Provider::Codex);
    assert_eq!(state.checklists[&task], checklist);
    assert_eq!(state.lifecycle_of(&task).unwrap().execution().unwrap().generation(), 2);
    assert_eq!(state.agents.keys().filter(|agent| agent.0.starts_with("sdk-")).count(), 2);
    assert!(!state.interactions.keys().any(|card| card.0.starts_with("start-problem-")));
    {
        let store = slice.domain.store.lock().unwrap();
        assert!(store.start_retries().unwrap().is_empty(), "a permanent native-session refusal never becomes a retry");
        assert!(!store.launch_queue().unwrap().iter().any(|row| row.task_id == task));
    }
    let native = transcript(&trace);
    assert_eq!(native.iter().filter(|message| message["method"] == "thread/start").count(), 1);
    assert!(!native.iter().any(|message| message["method"] == "thread/resume"), "Codex cannot resume Claude's native history");
    let launch = native.iter().find(|message| message["method"] == "turn/start").unwrap();
    let prompt = launch["params"]["input"][0]["text"].as_str().unwrap();
    assert!(prompt.contains(mission), "{prompt}");
    assert!(prompt.contains(approved.trim()) && prompt.contains("do not plan again"), "{prompt}");
    assert_eq!(prompt.matches("Preserve the approved release scope").count(), 1, "the approved plan is carried once: {prompt}");

    crate::admission::pass_at(&*slice.domain, &slice._home, alondra_core::now_millis()).await.unwrap();
    crate::auto_launch::pass(&*slice.domain, &slice._home).await.unwrap();
    assert_eq!(slice.domain.state().unwrap().tasks[&task].agent_id.as_ref(), Some(&new_node));
    let after = transcript(&trace);
    for method in ["thread/start", "thread/resume", "turn/start"] {
        assert_eq!(after.iter().filter(|message| message["method"] == method).count(), native.iter().filter(|message| message["method"] == method).count(),
            "another admission pass cannot repeat {method}");
    }
    assert!(slice.domain.store.lock().unwrap().start_retries().unwrap().is_empty());
    slice.domain.stop_sdk_owners();
}

#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_paused_codex_session_loses_its_app_server_and_delivers_resume_and_message_to_its_replacement() {
    let slice = Slice::new();
    let trace = configured(&slice, "hold");
    let mut driver = launch(&slice);
    while Slice::lifecycle(&*slice.domain).activity() != ActivityView::Working { driver.observe_written().unwrap(); }
    let native = native_process(&mut driver);
    slice.domain.enable_sdk(slice.backend.clone());
    slice.domain.sdk_owners().driven_by_hand.lock().unwrap().insert(driver.agent().clone());
    slice.domain.admission().ignore_mac();
    let agent = driver.agent().0.clone();
    slice.domain.gate().pause_by_user(&agent, alondra_core::now_millis()).unwrap();
    while !slice.domain.read().state().lifecycle_journal[&TaskId::from(TASK)].iter().any(|record| matches!(record, LifecycleRecord::TurnEnded { .. })) {
        driver.step(&|| true).unwrap();
    }
    std::fs::write(slice._home.join("codex-native.account.json"), r#"{"turnMode":"complete"}"#).unwrap();
    slice.hosts.kill_native(&native);
    assert!(driver.step(&|| true).is_err());
    let mut replacement = driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap();
    crate::domain_messages::tell_sdk_node(&*slice.domain, &TASK.into(), crate::node_push::ALONDRA, "Keep this message through the paused host replacement", "tell-paused-codex", false).unwrap();
    replacement.step(&|| true).unwrap();
    assert!(replacement.paused(), "replacing a dead host does not release a user pause");
    assert_eq!(transcript(&trace).iter().filter(|request| request["method"] == "turn/start").count(), 1);
    assert!(slice.domain.gate().resume_now(&agent, alondra_core::now_millis()));
    crate::admission::pass_at(&*slice.domain, &slice._home, alondra_core::now_millis()).await.unwrap();
    while !Slice::lifecycle(&*slice.domain).pending_inputs().is_empty() || turns_started(&slice.domain) < 3 {
        replacement.step(&|| true).unwrap();
    }
    let prompts: Vec<_> = transcript(&trace).into_iter().filter(|request| request["method"] == "turn/start").map(|request| request["params"]["input"][0]["text"].as_str().unwrap().to_owned()).collect();
    assert_eq!(prompts.iter().filter(|prompt| prompt.contains("Keep this message through")).count(), 1, "{prompts:?}");
    assert_eq!(prompts.iter().filter(|prompt| prompt.contains("resumed you")).count(), 1, "{prompts:?}");
    assert_eq!(resumed_threads(&trace).len(), 1);
    replacement.stop().unwrap();
}

#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_paused_task_moves_at_once_and_starts_on_the_new_account_when_resumed(){
    let slice=Slice::new();let task:TaskId=TASK.into();
    let source=working_on_codex(&slice);
    slice.domain.admission().ignore_mac();
    let held=slice.domain.sdk_owners().retakes_held_after_waking.hold();
    slice.domain.gate().pause_by_user(&source.0,alondra_core::now_millis()).unwrap();
    slice.domain.subscribe().wait_for(|_|paused_by_the_user(&slice)).await.unwrap();
    request_move(&slice);
    assert_eq!(settled_move(&slice).await,"done","the halt that replaced the paused host woke the move before its thread returned");
    drop(held);
    let state=slice.domain.state().unwrap();
    assert!(state.tasks[&task].pending_selection.is_none());
    assert!(paused_by_the_user(&slice),"a paused task stays paused");
    assert_eq!(admissions(&slice),1,"nothing starts while it is paused");
    assert!(crate::provider_transition::moving(&*slice.domain,&task),"no node but the one on the new account may start it");
    let pause=Slice::lifecycle(&*slice.domain).cards().into_iter().find(|(_,reason)|*reason==alondra_domain::WaitReason::Pause).unwrap().0.clone();
    slice.run(&user(),"resume-moved",Command::AnswerQuestion{attachments:vec![],interaction_id:pause,option_id:alondra_domain_model::NODE_PAUSE_RESUME.into(),inputs:Default::default()});
    let mut changed=slice.domain.subscribe();
    while admissions(&slice)<2{
        crate::provider_transition::pass(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>)).await;
        if admissions(&slice)<2{tokio::time::timeout(std::time::Duration::from_secs(60),changed.changed()).await.expect("the resumed task never started").unwrap();}
    }
    let state=slice.domain.state().unwrap();
    assert_eq!(state.tasks[&task].account_key(),AccountKey::native(Provider::Claude));
    assert!(!crate::provider_transition::moving(&*slice.domain,&task));
    slice.domain.stop_sdk_owners();
}

/// Claude's catalog gives no window for its models: the move prepares a context sized against
/// 64,000 tokens, and the node on the new account starts from it with the message that resumes
/// the task, never refused against the 16,000 tokens the earlier conversation alone may add.
#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_moved_task_starts_with_a_long_message_when_the_destination_window_is_unknown(){
    let slice=Slice::new();let task:TaskId=TASK.into();
    let source=working_on_codex(&slice);
    claude_window(&slice,None,2);
    slice.domain.admission().ignore_mac();
    slice.domain.gate().pause_by_user(&source.0,alondra_core::now_millis()).unwrap();
    slice.domain.subscribe().wait_for(|_|paused_by_the_user(&slice)).await.unwrap();
    let brief="Read the whole volume layout before changing it. ".repeat(1_200);
    crate::domain_messages::tell_sdk_node(&*slice.domain,&task,crate::node_push::ALONDRA,&brief,"tell-long-brief",false).unwrap();
    request_move(&slice);
    assert_eq!(settled_move(&slice).await,"done");
    let pause=Slice::lifecycle(&*slice.domain).cards().into_iter().find(|(_,reason)|*reason==alondra_domain::WaitReason::Pause).unwrap().0.clone();
    slice.run(&user(),"resume-moved",Command::AnswerQuestion{attachments:vec![],interaction_id:pause,option_id:alondra_domain_model::NODE_PAUSE_RESUME.into(),inputs:Default::default()});
    let mut changed=slice.domain.subscribe();
    while admissions(&slice)<2{
        crate::provider_transition::pass(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>)).await;
        if admissions(&slice)<2{tokio::time::timeout(std::time::Duration::from_secs(60),changed.changed()).await.expect("the moved task never started").unwrap();}
    }
    assert_eq!(slice.domain.state().unwrap().tasks[&task].account_key(),AccountKey::native(Provider::Claude));
    slice.domain.stop_sdk_owners();
}

/// A moved task whose start on the new account is refused for good, here because its context
/// leaves no room in the destination's window for the message that resumes it, is tried once: the
/// move waits at `start_refused` and one card asks the user. Trying again from the card tries
/// once more; cancelling closes the task.
#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_moved_task_refused_on_its_new_account_waits_for_the_user_instead_of_starting_again_and_again(){
    let slice=Slice::new();let task:TaskId=TASK.into();
    let source=working_on_codex(&slice);
    slice.domain.admission().ignore_mac();
    slice.domain.gate().pause_by_user(&source.0,alondra_core::now_millis()).unwrap();
    slice.domain.subscribe().wait_for(|_|paused_by_the_user(&slice)).await.unwrap();
    request_move(&slice);
    assert_eq!(settled_move(&slice).await,"done");
    let context:i64=slice.observer().query_row("SELECT json_extract(facts,'$.context.estimated_context_tokens') FROM provider_transition_steps WHERE task_id=?1 AND phase='done'",[TASK],|row|row.get(0)).unwrap();
    let context=u64::try_from(context).unwrap();
    claude_window(&slice,Some(context+alondra_store::HANDOFF_RESERVED_TOKENS),2);
    let pause=Slice::lifecycle(&*slice.domain).cards().into_iter().find(|(_,reason)|*reason==alondra_domain::WaitReason::Pause).unwrap().0.clone();
    slice.run(&user(),"resume-moved",Command::AnswerQuestion{attachments:vec![],interaction_id:pause,option_id:alondra_domain_model::NODE_PAUSE_RESUME.into(),inputs:Default::default()});
    let refusals=||move_steps(&slice).iter().filter(|step|*step=="start_refused").count();
    let refused=|count:usize|{let slice=&slice;async move{
        let mut changed=slice.domain.subscribe();
        while move_steps(slice).iter().filter(|step|*step=="start_refused").count()<count{
            crate::provider_transition::pass(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>)).await;
            if move_steps(slice).iter().filter(|step|*step=="start_refused").count()<count{tokio::time::timeout(std::time::Duration::from_secs(60),changed.changed()).await.expect("the moved start was never refused").unwrap();}
        }
    }};
    refused(1).await;
    for _ in 0..5{crate::provider_transition::pass(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>)).await;}
    assert_eq!(refusals(),1,"no pass tries the refused start again by itself: {:?}",move_steps(&slice));
    assert_eq!(admissions(&slice),1,"nothing started on the new account");
    let state=slice.domain.state().unwrap();
    let refusal=state.tasks[&task].move_refused.clone().expect("the task says why it did not move");
    assert_eq!(refusal.account,AccountKey::native(Provider::Claude));
    let card=state.open_start_problem(&task).expect("a card asks the user").id.clone();
    assert!(matches!(alondra_domain_model::start_problem::from_body(&state.interactions[&card].body),Some(StartProblem::MoveStartRefused{account,..}) if account==AccountKey::native(Provider::Claude)));
    assert!(crate::provider_transition::moving(&*slice.domain,&task),"no other node starts it meanwhile");
    slice.run(&user(),"retry-moved",Command::AnswerQuestion{attachments:vec![],interaction_id:card.clone(),option_id:alondra_domain_model::START_RETRY.into(),inputs:Default::default()});
    refused(2).await;
    for _ in 0..5{crate::provider_transition::pass(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>)).await;}
    assert_eq!(refusals(),2,"trying again tries once: {:?}",move_steps(&slice));
    let state=slice.domain.state().unwrap();
    let again=state.open_start_problem(&task).expect("the refused retry asks again").id.clone();
    assert_ne!(again,card);
    slice.run(&user(),"cancel-moved",Command::AnswerQuestion{attachments:vec![],interaction_id:again,option_id:alondra_domain_model::START_CANCEL.into(),inputs:Default::default()});
    assert!(slice.domain.state().unwrap().tasks[&task].over(),"cancelling closes the task");
    for _ in 0..3{crate::provider_transition::pass(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>)).await;}
    assert_eq!(admissions(&slice),1);
    slice.domain.stop_sdk_owners();
}

#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_delivery_moved_while_reviewed_waits_for_the_user_and_starts_on_the_new_account_once_sent_back(){
    let slice=Slice::new();let task:TaskId=TASK.into();
    let source=working_on_codex(&slice);
    let targets=vec![DeliveryTarget::Text{text:"The release notes".into()}];
    slice.run(&Actor::Agent{agent_id:source.clone()},"deliver-notes",Command::PresentResult{
        checklist:vec![],attachments:vec![],task_id:task.clone(),interaction_id:"notes".into(),
        body:"The release notes are written.".into(),targets:targets.clone(),is_final:true,nothing_to_review:false,
        card:CardSpec::delivery("Review the release notes",&targets,true),
    });
    request_move(&slice);
    assert_eq!(settled_move(&slice).await,"done");
    for _ in 0..3{crate::provider_transition::pass(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>)).await;}
    let owed=Slice::lifecycle(&*slice.domain).obligation().map(|obligation|(obligation.party,obligation.owed));
    assert_eq!(owed,Some((alondra_domain::Party::User,alondra_domain::Owed::User)),"the delivery waits for the user's review");
    assert_eq!(admissions(&slice),1);
    slice.domain.admission().ignore_mac();
    slice.domain.admission().tune(crate::admission::Tuning{spacing:0,limit:Some(crate::admission::Limit::Fixed(0))});
    slice.run(&user(),"send-back",Command::SubmitFeedback{merge_failure:None,attachments:vec![],presentation_id:"notes".into(),
        targets:targets.clone(),body:"Add the date".into(),instruction:alondra_domain_model::Instruction::Changes});
    assert_eq!(Slice::lifecycle(&*slice.domain).obligation().map(|o|(o.party,o.owed)), Some((alondra_domain::Party::Alondra,alondra_domain::Owed::Start)));
    for _ in 0..3{crate::provider_transition::pass(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>)).await;}
    assert_eq!(admissions(&slice),1,"the gate holds the start while it has no slot");
    let restarted=slice.restart(); restarted.enable_sdk(slice.backend.clone());
    restarted.admission().ignore_mac();
    restarted.admission().tune(crate::admission::Tuning{spacing:0,limit:Some(crate::admission::Limit::Fixed(4))});
    let mut changed=restarted.subscribe();
    let admissions=||restarted.read().state().lifecycle_journal[&task].iter().filter(|record|matches!(record,LifecycleRecord::Admitted{..})).count();
    while admissions()<2{
        crate::provider_transition::pass(&(restarted.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>)).await;
        if admissions()<2{tokio::time::timeout(std::time::Duration::from_secs(60),changed.changed()).await.expect("the delivery sent back never started").unwrap();}
    }
    assert_eq!(restarted.state().unwrap().tasks[&task].account_key(),AccountKey::native(Provider::Claude));
    assert!(!crate::provider_transition::moving(&*restarted,&task));
    restarted.stop_sdk_owners();
}

#[cfg(not(feature = "real-hosts"))]
// A retake of a node whose live host no owner held reserved its owner; the user changed the model
// right then, and the change adopted the same host with a newer owner. The retake, now stale, read
// the provider state, failed and put a «could not resume» card while the change's owner worked with
// the host. The change takes the host in its turn: it waits for the retake and goes on with its owner.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_change_during_a_retake_waits_for_it_and_never_reads_the_host_as_lost() {
    use crate::domain_store::provider_transition::Phase;
    use std::sync::mpsc::channel;
    let slice = Slice::new();
    let trace = configured(&slice, "complete");
    let backend_path = slice._home.join("codex-backend.json");
    let mut backend: SdkBackend = serde_json::from_slice(&std::fs::read(&backend_path).unwrap()).unwrap();
    backend.native_environment.insert("ALONDRA_FAKE_MODELS".into(), "fixture-model,fixture-second".into());
    std::fs::write(backend_path, serde_json::to_vec(&backend).unwrap()).unwrap();
    slice.domain.enable_sdk(slice.backend.clone());
    let mut driver = launch(&slice);
    slice.settle(&mut driver);
    let agent = driver.agent.clone();
    drop(driver);
    assert!(!slice.domain.owns_sdk_host(&agent));

    let (pulse, mut changed) = tokio::sync::watch::channel(0_u64);
    slice.domain.before_owner_publish(move || pulse.send_modify(|count| *count += 1));
    let (reserved, retake_reserved) = channel();
    let (go, gone) = channel::<()>();
    slice.domain.after_owner_reserved(move || {
        reserved.send(()).unwrap();
        gone.recv().unwrap();
    });
    let (settled, change_settled) = channel();
    let waits = settled.clone();
    slice.domain.on_takeover_wait(move || drop(waits.send("waits")));
    crate::sdk_owner::retake(&*slice.domain, TASK.into());
    tokio::task::block_in_place(|| retake_reserved.recv()).expect("the retake never reserved its owner");
    let (intent, target, stamp) = transition_target(&slice, "fixture-second", "high");
    native_transition_request(&slice, intent, target.clone(), &stamp);
    let runtime = slice.domain.clone() as Arc<dyn alondra_engine_ports::Runtime>;
    let handle = tokio::runtime::Handle::current();
    let advanced = std::thread::scope(|scope| {
        let change = scope.spawn(|| {
            let advanced = handle.block_on(crate::provider_transition::advance(&runtime, &TASK.into()));
            drop(settled.send("advanced"));
            advanced
        });
        tokio::task::block_in_place(|| change_settled.recv()).expect("the model change neither adopted nor waited");
        go.send(()).unwrap();
        change.join().unwrap()
    });
    slice.domain.join_retakes();

    let lost = open_card(&slice.domain, HOST_LOST_PREFIX);
    assert!(lost.is_none(), "no card says the session could not be resumed: {lost:?}");
    assert!(!slice.domain.sdk_owners().host_losses_told.lock().unwrap().contains(&TaskId::from(TASK)), "the retake took the host: it was never given up as lost");
    assert_eq!(advanced.unwrap(), Phase::Draining);
    assert!(slice.domain.owns_sdk_host(&agent), "the retake's owner carries the host");
    assert_eq!(crate::provider_transition::advance(&runtime, &TASK.into()).await.unwrap(), Phase::Draining);
    while !slice.control_rows().iter().any(|(kind, _, status)| kind == "set_model" && status == "handed") { changed.changed().await.unwrap(); }
    assert_eq!(crate::provider_transition::advance(&runtime, &TASK.into()).await.unwrap(), Phase::Done);
    assert_eq!(slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].selection.as_ref().unwrap().effective, Some(target));
    assert_eq!(transcript(&trace).iter().filter(|message| message["method"] == "initialize").count(), 1, "one native process ran the node throughout");
    slice.domain.stop_sdk_owners();
}

/// A move that ended before its target started owns the task's start: the start-problem pass reads
/// it as waiting for the move, never as a node the user closed.
// spec: problem-cards.moved-task-start/moved-task-waits-for-a-slot-without-a-card
#[cfg(not(feature = "real-hosts"))]
#[tokio::test]
async fn a_moved_task_waiting_for_its_start_gets_no_relaunch_card(){
    let slice=Slice::new();let task:TaskId=TASK.into();
    let source=working_on_codex(&slice);
    slice.domain.store().lock().unwrap().set_auto_launch(&task,crate::domain_store::AutoLaunchState::Launched,None,None,alondra_core::now_millis()).unwrap();
    slice.domain.admission().ignore_mac();
    let held=slice.domain.sdk_owners().retakes_held_after_waking.hold();
    slice.domain.gate().pause_by_user(&source.0,alondra_core::now_millis()).unwrap();
    slice.domain.subscribe().wait_for(|_|paused_by_the_user(&slice)).await.unwrap();
    request_move(&slice);
    assert_eq!(settled_move(&slice).await,"done");
    drop(held);
    let state=slice.domain.state().unwrap();
    let mut facts=crate::engine::EngineOf::engine(&*slice.domain).start_facts(&state).unwrap();
    facts.get_mut(&task).unwrap().held=false;
    assert!(!state.react(&facts).contains(&alondra_domain_model::Reaction::Ask(task.clone(),alondra_domain_model::StartProblem::NodeClosed)),"{:?}",facts[&task]);
    slice.domain.stop_sdk_owners();
}
