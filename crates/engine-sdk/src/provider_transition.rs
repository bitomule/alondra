// implements: task-close/session-change
// implements: antigravity/sessions
//! A requested selection stays durable while its current execution drains, is fenced and hands off.
use alondra_engine_kernel_api::sdk_backend::SdkOf as _;
use alondra_daemon_engine_model::LaunchOptionsFile as _;
use alondra_engine_ports::gate::GateOf as _;
use crate::sdk_owner::SdkOwners as _;
use crate::engine::EngineOf as _;
use alondra_engine_kernel_api::domain_runtime::RuntimeRecords as _;
use alondra_core::clock;
use crate::locks::Poisonable as _;
use alondra_engine_ports::Runtime;
use crate::domain_store::{Attached,OwnerJournal,StoreError};
use crate::domain_store::provider_transition::{Kind,Plan,Phase,Transition,prepared_facts};
use alondra_engine_ports::agent_host::{EndedHost,Retained};
use alondra_core::accounts::AccountKey;
use alondra_domain_model::*;
use alondra_core::model_selection::{ModelSelection,MoveRefused,PendingTaskSelection,TaskSelection};
use alondra_core::selection_transition::{ActiveSelection,SelectionTransition,TransitionCapabilities,classify_transition};
use alondra_domain::ActivityView;
use alondra_store::{AuthorityScope,ContextEntry,PreparedHandoff,HandoffBudget};
use serde_json::{Value,json};
use std::collections::BTreeMap;
use std::sync::{Arc,Mutex};

#[derive(Default)]
pub(crate) struct Transitions {
    advancing:tokio::sync::Mutex<()>,
    /// A holder that panics leaves it whole, so it is recovered: one insert or remove each.
    fences:Mutex<BTreeMap<String,EndedHost>>,
    pub(crate) crash_at:Mutex<Option<Phase>>,
    /// When each admitted change last asked a host to take its execution over, by change: a host
    /// that cannot start records its failure, which wakes the next look at once, so without a pause
    /// the looks would launch hosts back to back for as long as the launch fails.
    retaken:Mutex<BTreeMap<String,i64>>,
}
/// How long an admitted change waits before it asks again for a host to take its execution over.
const RETAKE_PAUSE_MS:i64=10_000;
impl Transitions {
    /// What a daemon that dies lets go of: the ended hosts it held as proof.
    pub(crate) fn die(&self){*self.crash_at.lock_or_recover("the transition's crash point")=None;self.fences.lock_or_recover("the transition fences").clear();self.retaken.lock_or_recover("the retakes of admitted changes").clear();}
}
fn failure(error:impl std::fmt::Display)->DomainError{DomainError::new("selection_transition",error.to_string())}
fn store_failure(error:StoreError)->DomainError{match error{StoreError::Domain(error)=>error,StoreError::Storage(error)=>failure(error)}}
fn scope(domain:&dyn Runtime)->Result<AuthorityScope,DomainError>{AuthorityScope::new(domain.read().state().data_epoch.clone()).map_err(failure)}
fn envelope(domain:&dyn Runtime,id:&str,command:Command)->CommandEnvelope{CommandEnvelope{protocol_version:PROTOCOL_VERSION,data_epoch:domain.read().state().data_epoch.clone(),command_id:id.into(),expected_revision:0,command}}
fn current(domain:&dyn Runtime,task:&TaskId)->Result<Option<Transition>,DomainError>{domain.store().lock_or_exit("the domain store").provider_transition(task).map_err(failure)}

pub(crate) fn denied_tools(domain:&dyn Runtime,task:&TaskId)->Result<Vec<String>,DomainError>{
    let state=domain.state();
    let task_data=state.tasks.get(task).ok_or_else(||DomainError::new("not_found","Task missing"))?;
    let execution=state.lifecycle_of(task)?.execution().cloned().ok_or_else(||failure("The task has no managed execution"))?;
    let (backend,_)=domain.sdk().ok_or_else(||failure("The provider runtime is unavailable"))?;
    let selected=backend.for_provider(task_data.provider,domain.home()).map_err(failure)?;
    alondra_daemon_engine_model::LaunchOptions::load(&selected.state_root.join(execution.instance().as_str())).map(|options|options.disallowed_tools).map_err(failure)
}

pub fn request(domain:&dyn Runtime,actor:&Actor,task:&TaskId,target_account:AccountKey,target_model:ModelSelection,intent:TaskSelection,reason:&str,expected_selection:&str,authorize:impl FnOnce()->Result<(),DomainError>)->Result<Value,DomainError>{
    let initial=domain.state();
    let held=initial.tasks.get(task).ok_or_else(||DomainError::new("not_found","Task missing"))?;
    let execution=initial.lifecycle_of(task)?.execution().cloned().ok_or_else(||failure("The task has no managed execution to change"))?;
    let (backend,_)=domain.sdk().ok_or_else(||failure("The provider runtime is unavailable"))?;
    let selected=backend.for_provider(held.provider,domain.home()).map_err(failure)?;
    let host_directory=selected.state_root.join(execution.instance().as_str());
    let id=format!("selection-{}",alondra_foundation::random_hex(16));
    let pending=PendingTaskSelection{account:target_account.clone(),model:target_model.clone(),reason:reason.into()};
    let command=envelope(domain,&id,Command::RequestTaskSelection{task_id:task.clone(),expected_selection:expected_selection.into(),selection:intent.clone(),pending});
    let ((),_)=domain.own(scope(domain)?,|owner|{
        authorize()?;
        if owner.state().lifecycle_of(task)?.execution()!=Some(&execution){return Err(DomainError::new("stale_execution","The active native session changed; refresh the model selection").into())}
        let source=owner.selection_source(task,host_directory)?;
        if target_account!=source.account{return Err(DomainError::new("immutable_account","Choose the account and provider when creating a new node; this session keeps its account").into())}
        let effective=source.selection.as_ref().and_then(|selection|selection.effective.as_ref()).ok_or_else(||DomainError::new("native_session_required","This older session cannot prove its active model; create a new node with the desired selection"))?;
        if effective.reasoning_effort!=target_model.reasoning_effort{return Err(DomainError::new("unsupported_live_effort","This native session cannot change reasoning effort with the verified model control; choose that effort when creating a new node").into())}
        if effective.model!=target_model.model && !source.turn_model{return Err(DomainError::new("unsupported_live_model","This native session cannot change its model in place; create a new node").into())}
        if target_account.provider.lacks_tool_denials() && !source.disallowed_tools.is_empty(){return Err(DomainError::new("unsupported_tool_policy",format!("{} cannot enforce this task's tool deny list; keep the current provider or explicitly revise the task policy",target_account.provider.display_name())).into())}
        owner.stage_command(actor,&command,Attached::None)?;
        owner.request_provider_transition(&Plan{id:id.clone(),kind:Kind::Model,task:task.clone(),expected_selection:expected_selection.into(),source,target_account,target_model,intent,reason:reason.into(),conversation_file:None,role:None,resume_session:None})
    }).map_err(store_failure)?;
    Ok(json!({"task_id":task,"transition":id,"status":"pending"}))
}

/// Moves the task to `account`. A task that already ran keeps the move open while its execution
/// ends, and a new node on `account` takes it over from its record; one that never ran just starts
/// there. The command and the move's first step commit together, or neither does.
pub fn request_move(domain:&dyn Runtime,actor:&Actor,task:&TaskId,account:AccountKey,expected_selection:&str,authorize:impl FnOnce()->Result<(),DomainError>)->Result<Value,DomainError>{
    let initial=domain.state();
    let (intent,pending)=initial.moved_selection(actor,task,&account)?;
    let id=format!("move-{}",alondra_foundation::random_hex(16));
    let command=envelope(domain,&id,Command::MoveTask{task_id:task.clone(),expected_selection:expected_selection.into(),account:account.clone()});
    let Some(pending)=pending else{
        domain.own(scope(domain)?,|owner|{authorize()?;owner.stage_command(actor,&command,Attached::None).map(drop)}).map_err(store_failure)?;
        return Ok(json!({"task_id":task,"status":"moved"}))
    };
    let execution=initial.lifecycle_of(task)?.execution().cloned().ok_or_else(||failure("The task has no execution to move"))?;
    let (backend,_)=domain.sdk().ok_or_else(||failure("The provider runtime is unavailable"))?;
    let selected=backend.for_provider(initial.tasks[task].provider,domain.home()).map_err(failure)?;
    let host_directory=selected.state_root.join(execution.instance().as_str());
    domain.own(scope(domain)?,|owner|{
        authorize()?;
        if owner.state().lifecycle_of(task)?.execution()!=Some(&execution){return Err(DomainError::new("stale_execution","The task's execution changed; refresh before moving it").into())}
        let source=owner.selection_source(task,host_directory)?;
        owner.stage_command(actor,&command,Attached::None)?;
        owner.request_provider_transition(&Plan{id:id.clone(),kind:Kind::Move,task:task.clone(),expected_selection:expected_selection.into(),source,target_account:account,target_model:pending.model,intent,reason:pending.reason,conversation_file:None,role:None,resume_session:None})
    }).map_err(store_failure)?;
    Ok(json!({"task_id":task,"transition":id,"status":"pending"}))
}

/// Moves the task to the Claude account the user's distribution picks, when it can take the task,
/// or else to the first one that can.
pub fn request_move_to_claude(domain:&dyn Runtime,home:&std::path::Path,actor:&Actor,task:&TaskId,expected_selection:&str,authorize:impl FnOnce()->Result<(),DomainError>)->Result<Value,DomainError>{
    use alondra_core::accounts::Provider;
    let state=domain.state();
    let takes=|account:&alondra_core::accounts::AccountId|state.move_task_action(task,AccountKey::new(Provider::Claude,account.clone())).enabled;
    let takers:Vec<_>=state.accounts.iter().filter(|account|account.provider==Provider::Claude&&takes(&account.id)).map(|account|account.id.clone()).collect();
    let account=domain.engine().choose_account(home,clock::now_millis()).filter(|chosen|takers.contains(chosen))
        .or_else(||takers.first().cloned())
        .ok_or_else(||DomainError::new("no_account","No Claude account can take this task: connect one or sign in to it"))?;
    request_move(domain,actor,task,AccountKey::new(Provider::Claude,account),expected_selection,authorize)
}

/// Moves the task to `account` of its provider in its own native session: its execution ends and
/// one on `account` resumes that session, with no summary of the task. Alondra asks it, so the
/// account the task moves to is not one the user chose.
pub(crate) fn request_resume(domain:&dyn Runtime,task:&TaskId,account:AccountKey)->Result<String,DomainError>{
    let initial=domain.state();
    let (intent,pending)=initial.moved_selection(&Actor::System,task,&account)?;
    let pending=pending.ok_or_else(||failure("The task never ran, so it has no session to resume"))?;
    let expected_selection=initial.task_selection_stamp(task).ok_or_else(||failure("The task's selection is unavailable"))?;
    let execution=initial.lifecycle_of(task)?.execution().cloned().ok_or_else(||failure("The task has no execution to move"))?;
    let provider=initial.tasks[task].provider;
    let session={
        let store=domain.store().lock_or_exit("the domain store");
        let metadata=store.conversation_metadata(task,execution.conversation().as_str()).map_err(failure)?.ok_or_else(||failure("The task's native session is not known"))?;
        alondra_engine_ports::agent_workers::of(domain.ports(),provider).map_err(failure)?.conversation_session(&metadata).ok_or_else(||failure("The task's native session is not known"))?
    };
    let (backend,_)=domain.sdk().ok_or_else(||failure("The provider runtime is unavailable"))?;
    let host_directory=backend.for_provider(provider,domain.home()).map_err(failure)?.state_root.join(execution.instance().as_str());
    let id=format!("move-{}",alondra_foundation::random_hex(16));
    let command=envelope(domain,&id,Command::MoveTask{task_id:task.clone(),expected_selection:expected_selection.clone(),account:account.clone()});
    domain.own(scope(domain)?,|owner|{
        if owner.state().lifecycle_of(task)?.execution()!=Some(&execution){return Err(DomainError::new("stale_execution","The task's execution changed before its move").into())}
        let source=owner.selection_source(task,host_directory)?;
        owner.stage_command(&Actor::System,&command,Attached::None)?;
        owner.request_provider_transition(&Plan{id:id.clone(),kind:Kind::Move,task:task.clone(),expected_selection,source,target_account:account,target_model:pending.model,intent,reason:pending.reason,conversation_file:None,role:None,resume_session:Some(session)})
    }).map_err(store_failure)?;
    Ok(id)
}

/// The tasks a usage limit keeps from going on, held by it or resumed while their account is out
/// of usage, that go on in their own session on another account of their provider, and where.
fn waiting_to_go_on_elsewhere(domain:&dyn Runtime,now:alondra_core::Millis)->Vec<(TaskId,AccountKey)>{
    let read=domain.read();let state=read.state();
    let held=state.claude_held().into_iter().filter(|held|held.hold==alondra_domain_model::ProviderHold::Usage)
        .map(|held|(held.task.clone(),alondra_domain_model::held_resets_at(state,&held,now)));
    let resumed=state.tasks.values().filter(|task|!task.over() && !task.archived)
        .filter(|task|state.out_of_quota(&task.id,now) && ready_in(state,&task.id).unwrap_or(false))
        .filter(|task|task.agent_id.as_ref().is_none_or(|agent|!domain.owns_sdk_host(agent)))
        .map(|task|(task.id.clone(),alondra_domain_model::limit_resets_at(state,&task.account_key(),now)));
    let candidates:std::collections::BTreeMap<TaskId,Option<alondra_core::Millis>>=held.chain(resumed).collect();
    candidates.into_iter().filter_map(|(task,resets_at)|Some((task.clone(),destination(domain,state,&task,resets_at,now)?))).collect()
}

/// The account of its provider a task whose account's limit holds it until `resets_at` goes on
/// with in its own session, if it moves at all.
fn destination(domain:&dyn Runtime,state:&DomainState,task:&TaskId,resets_at:Option<alondra_core::Millis>,now:alondra_core::Millis)->Option<AccountKey>{
    let held=state.tasks.get(task).filter(|held|held.pending_selection.is_none())?;
    if !matches!(current(domain,task),Ok(None)) || starts_elsewhere(domain,task) || !crate::sdk_owner::resumes_on_other_account(domain,held.provider){return None}
    let config=alondra_engine_kernel_api::accounts_file::config(domain.home()).ok()?;
    let cache_expires_at=domain.engine().last_request(task).map(|last|last.requested_at.saturating_add(last.cache_ms));
    let waiting=state.waiting_task(task,resets_at,cache_expires_at,config.distribution.move_when_exhausted)?;
    let shares=|other:&alondra_core::accounts::AccountId|alondra_engine_kernel_api::accounts_file::share_sessions(domain,&waiting.account.account,other);
    let to=alondra_domain_model::account_to_go_on(state,config.distribution.policy,&waiting,&shares,now,&alondra_daemon_engine_model::local_day(now))?;
    Some(AccountKey::new(waiting.account.provider,to))
}

/// The user resumed a task whose account is out of usage: it goes on in its own session on another
/// account of its provider when one may take it. False when it stays on its account.
pub(crate) fn resume_elsewhere(domain:&dyn Runtime,task:&TaskId)->bool{
    let now=alondra_core::now_millis();
    let to={
        let read=domain.read();let state=read.state();
        let Some(account)=state.tasks.get(task).filter(|_|state.out_of_quota(task,now)).map(alondra_domain_model::Task::account_key) else{return false};
        destination(domain,state,task,alondra_domain_model::limit_resets_at(state,&account,now),now)
    };
    let Some(to)=to else{return false};
    match request_resume(domain,task,to.clone()){
        Ok(_)=>{log!("{task} was resumed while its account is out of usage: it goes on with account {} in the same session",to.wire_id());true}
        Err(error)=>{log!("{task} could not go on with account {}: {}",to.wire_id(),error.message);false}
    }
}

/// What a resumed session starts from: the conversation it resumes, and nothing Alondra writes.
fn resumed_context()->PreparedHandoff{
    PreparedHandoff{context:String::new(),new_input:alondra_domain_model::MOVED_ON.into(),digest:vec![],references:vec![],coverage:Default::default(),omitted_items:0,estimated_context_tokens:0,destination_window_known:false,destination_window:None}
}

/// Whether a move holds the task: no node but the one it moves to may start for it.
pub fn moving(domain:&dyn Runtime,task:&TaskId)->bool{
    if domain.read().state().tasks.get(task).is_some_and(owes_role_change){return true}
    (domain.read().state().moving_to(task).is_some() && matches!(current(domain,task),Ok(Some(change)) if change.plan.kind==Kind::Move))
        || starts_elsewhere(domain,task)
}
/// Whether the task moved before a node started on its new account and none has started there
/// yet: its last execution is still the one it moved from.
fn starts_elsewhere(domain:&dyn Runtime,task:&TaskId)->bool{
    let held={let store=domain.store().lock_or_exit("the domain store");store.deferred_move(task).and_then(|deferred|match deferred{Some(change)=>Ok(Some(change)),None=>store.refused_move(task)})};
    let Ok(Some(change))=held else{return false};
    let read=domain.read();let state=read.state();
    let open=state.lifecycle_of(task).is_ok_and(|lifecycle|!matches!(lifecycle.phase(),alondra_domain::TaskPhase::Finishing|alondra_domain::TaskPhase::Completed|alondra_domain::TaskPhase::Cancelled));
    let last=state.lifecycle_journal.get(task).and_then(|journal|journal.iter().rev().find_map(|record|match record{LifecycleRecord::Admitted{execution:Some(execution),..}=>Some(execution.instance.as_str().to_owned()),_=>None}));
    open && last.as_deref()==Some(change.plan.source.instance.as_str())
}

/// Whether the task is moving to another session (a move, a new session, a change of role) and that
/// change is neither done nor aborted: until it is, Alondra itself may hold the folder of the host
/// it ended as the proof of that end. Its end commits a change of the task's selection, or of its
/// execution, which wakes whoever waits for it. A change of model the same session applies is not
/// one, and neither is a start that was refused, which holds no host.
pub(crate) fn changes_session(domain:&dyn Runtime,task:&TaskId)->bool{
    matches!(current(domain,task),Ok(Some(change)) if change.plan.kind!=Kind::Model && !matches!(change.phase,Phase::StartRefused|Phase::Uncertain|Phase::Done|Phase::Aborted))
}

pub(crate) fn holds_source_inputs(domain:&dyn Runtime,task:&TaskId,instance:&str)->bool{
    if domain.read().state().tasks.get(task).is_some_and(owes_role_change){return true}
    if domain.read().state().tasks.get(task).is_none_or(|task|task.pending_selection.is_none()){return false}
    match current(domain,task){Ok(Some(change))=>change.plan.source.instance==instance,Ok(None)=>false,Err(_)=>true}
}
/// Whether the task owes a change of role its current execution does not play: nothing reaches
/// that execution, and nothing takes it up again, until the new one starts.
pub(crate) fn owes_role_change(task:&alondra_domain_model::Task)->bool{
    task.stages.handover.as_ref().is_some_and(|handover|handover.owed_by(task.stages.role()))
}
pub(crate) fn holds_execution(domain:&dyn Runtime,task:&TaskId)->bool{
    let read=domain.read();let instance=read.state().lifecycle_of(task).ok().and_then(|lifecycle|lifecycle.execution().map(|stamp|stamp.instance().as_str().to_owned()));
    instance.is_some_and(|instance|holds_source_inputs(domain,task,&instance))
}
fn phase(domain:&dyn Runtime,change:&Transition,next:Phase,facts:Value)->Result<(),DomainError>{domain.own(scope(domain)?,|owner|owner.provider_transition_phase(&change.plan.id,change.phase,next,facts)).map_err(store_failure).map(drop)}
fn applied(plan:&Plan)->TaskSelection{let mut selected=plan.intent.clone();selected.effective=Some(plan.target_model.clone());selected}
fn apply_selection(domain:&dyn Runtime,plan:&Plan,from:Phase,to:Phase,facts:Value)->Result<(),DomainError>{
    domain.own(scope(domain)?,|owner|{
        owner.validate_selection_source(plan)?;
        owner.stage_command(&Actor::System,&envelope(domain,&format!("{}-effective",plan.id),Command::RecordTaskSelection{task_id:plan.task.clone(),selection:applied(plan),pending:None}),Attached::None)?;
        owner.provider_transition_phase(&plan.id,from,to,facts)
    }).map_err(store_failure).map(drop)
}
fn abort_unapplied_model_change(domain: &dyn Runtime, change: &Transition) -> Result<bool, DomainError> {
    let plan = &change.plan;
    domain.own(scope(domain)?, |owner| {
        owner.validate_selection_binding(plan)?;
        let status = owner.transition_model_control_status(plan)?;
        let code = if status.as_deref() == Some("rejected") {
            "native_model_control_rejected"
        } else { return Ok(false) };
        let task = owner.state().tasks.get(&plan.task).ok_or_else(|| failure("The task is missing"))?;
        let expected_pending = PendingTaskSelection { account: plan.target_account.clone(), model: plan.target_model.clone(), reason: plan.reason.clone() };
        if task.selection.as_ref() != Some(&plan.intent) || task.pending_selection.as_ref() != Some(&expected_pending) {
            return Err(DomainError::new("stale_selection", "The requested selection changed; the earlier model control cannot clear it").into())
        }
        let selection = plan.intent.clone();
        let notice_id = format!("native-model-change-{}", plan.id);
        owner.stage_command(&Actor::System, &envelope(domain, &format!("{}-not-applied", plan.id), Command::RecordTaskSelection {
            task_id: plan.task.clone(), selection, pending: None,
        }), Attached::None)?;
        owner.stage_command(&Actor::System, &envelope(domain, &format!("{}-notice", plan.id), Command::PublishInformation {
            interaction_id: notice_id.as_str().into(), scope: Scope::Task { task_id: plan.task.clone() }, recipient: Recipient::User,
            body: code.into(), attachments: vec![], card: CardSpec::new(CardKind::Know, "The model change was not applied"),
        }), Attached::None)?;
        owner.provider_transition_phase(&plan.id, change.phase, Phase::Aborted, json!({"reason":code,"model_applied":false}))?;
        Ok(true)
    }).map_err(store_failure).map(|(aborted, _)| aborted)
}
/// The context the execution of `task` of this `generation` took over with, for a host that opens
/// its session after the first one ended without opening it.
pub(crate) fn execution_handover(domain:&dyn Runtime,task:&TaskId,generation:u64)->Result<Option<String>,DomainError>{
    let prepared=domain.store().lock_or_exit("the domain store").execution_handover(task,generation).map_err(failure)?;
    Ok(prepared.map(|prepared|prepared.context).filter(|context|!context.is_empty()))
}
fn classify(plan:&Plan)->SelectionTransition{
    if matches!(plan.kind,Kind::Move|Kind::Refresh|Kind::Stage){return SelectionTransition::CreateWithHandoff}
    if plan.target_account!=plan.source.account{return SelectionTransition::Reject("An active node keeps its account and provider".into())}
    let Some(model)=plan.source.selection.as_ref().and_then(|selection|selection.effective.clone()) else{return SelectionTransition::CreateWithHandoff};
    let current=ActiveSelection{account:plan.source.account.clone(),model,configuration:plan.source.configuration.clone()};
    let target=ActiveSelection{account:plan.target_account.clone(),model:plan.target_model.clone(),configuration:if plan.target_account==plan.source.account{plan.source.configuration.clone()}else{plan.target_account.wire_id()}};
    let capabilities=TransitionCapabilities{turn_scoped_model:plan.source.turn_model,turn_scoped_reasoning:false,native_resume:false,pinned_account:plan.intent.account.clone(),requested_model:plan.intent.requested.clone(),requested_reasoning_effort:plan.intent.requested_reasoning_effort.clone(),allow_model_substitution:plan.intent.allow_model_substitution,..Default::default()};
    classify_transition(&current,&target,&capabilities,None)
}
/// The context the target of the change `id` starts from, the file of the conversation before it
/// that a refresh lets it read, and the native session a move resumes.
pub(crate) fn retained_handoff(domain:&dyn Runtime,task:&TaskId,id:&str)->Result<(PreparedHandoff,Option<std::path::PathBuf>,Option<String>),DomainError>{
    let change=match current(domain,task)?{
        Some(change)=>change,
        None=>domain.store().lock_or_exit("the domain store").deferred_move(task).map_err(failure)?.ok_or_else(||failure("The transfer context is missing"))?,
    };
    if change.plan.id!=id || !matches!(change.phase,Phase::ContextReady|Phase::Done){return Err(failure("The transfer is not ready for its target"))}
    let (file,session)=(change.plan.conversation_file.clone(),change.plan.resume_session.clone());
    Ok((serde_json::from_value(prepared_facts(change)).map_err(failure)?,file,session))
}
fn drained(domain:&dyn Runtime,plan:&Plan)->Result<bool,DomainError>{
    let state=domain.state();let lifecycle=state.lifecycle_of(&plan.task)?;
    let unoffered=domain.own(scope(domain)?,|owner|owner.source_inputs_unoffered(&plan.task)).map_err(store_failure)?.0;
    Ok(unoffered && lifecycle.execution().is_some_and(|stamp|stamp.instance().as_str()==plan.source.instance) && lifecycle.turn().is_none()
        && !matches!(lifecycle.activity(),ActivityView::Working|ActivityView::OwnWork)
        && lifecycle.cards().iter().all(|(card,_)|lifecycle.card_callback(card).is_none()) && lifecycle.doubts().is_empty())
}
/// The task's canonical context, or why it cannot move: Alondra no longer has part of it.
pub(crate) fn critical_context(state:&DomainState,task:&alondra_domain_model::Task)->Result<String,DomainError>{
    let canonical=alondra_engine_kernel_api::launches::canonical_task_context(state,task);
    if !canonical.missing_sources.is_empty(){return Err(failure(format!("Critical task context is missing: {}",canonical.missing_sources.join(", "))))}
    Ok(canonical.text)
}
fn handoff_refusal(error:alondra_store::HandoffError)->String{
    match error{
        alondra_store::HandoffError::CriticalContextTooLarge{needed,available}=>format!("The task's context does not fit the destination model: it needs about {needed} tokens and {available} are available"),
        alondra_store::HandoffError::NewInputTooLarge=>"The message that continues the task does not fit the destination model".into(),
        alondra_store::HandoffError::IncompleteHistory(reason)=>format!("The task's public conversation is incomplete: {reason}"),
    }
}
fn branch_of(directory:&str)->Option<String>{
    let output=alondra_foundation::outside::Command::new("git").arg("-C").arg(directory).args(["rev-parse","--abbrev-ref","HEAD"]).output().ok()?;
    let name=String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !name.is_empty()).then_some(name)
}
/// What a refresh starts from: the worktree, the plan and the assistant's last message, with the
/// task's complete records and the plan written beside the conversation file to read on demand.
fn refresh_handoff(state:&DomainState,plan:&Plan,home:&std::path::Path,canonical:&str,entries:&[ContextEntry],window:Option<u64>)->Result<PreparedHandoff,StoreError>{
    let task=state.tasks.get(&plan.task).ok_or_else(||failure("Task missing"))?;
    let from=FilesHandoff{directory:&plan.source.directory,conversation_file:plan.conversation_file.as_deref(),returned:plan.conversation_file.is_none() && task.stages.returned,moved:false};
    files_handoff(state,task,home,&from,canonical,entries,"Continue this Alondra task.",window)
}
/// Where a handoff that names files starts: the worktree, the conversation file of the session
/// before when there is one, and whether delivered work came back or the task moved.
struct FilesHandoff<'a>{directory:&'a str,conversation_file:Option<&'a std::path::Path>,returned:bool,moved:bool}
/// A handoff of bounded size that names the task's records and its approved plan, written to the
/// task's private folder (or beside the conversation file), instead of carrying them.
#[allow(clippy::too_many_arguments)]
fn files_handoff(state:&DomainState,task:&alondra_domain_model::Task,home:&std::path::Path,from:&FilesHandoff,canonical:&str,entries:&[ContextEntry],new_input:&str,window:Option<u64>)->Result<PreparedHandoff,StoreError>{
    let folder=match from.conversation_file{
        Some(conversation)=>conversation.parent().ok_or_else(||failure("The conversation file has no folder"))?.to_path_buf(),
        None=>{
            let folder=alondra_engine_ports::files_retention::task_scratch(home,&task.id.0).ok_or_else(||failure("The task has no folder of its own"))?;
            std::os::unix::fs::DirBuilderExt::mode(std::fs::DirBuilder::new().recursive(true),0o700).create(&folder).map_err(|error|failure(format!("The task's folder could not be made: {error}")))?;
            folder
        }
    };
    let write=|name:&str,text:&str|->Result<String,StoreError>{
        let file=folder.join(name);
        alondra_foundation::save::atomic(&file,text.as_bytes()).map_err(|error|failure(format!("{name} could not be written: {error}")))?;
        Ok(file.display().to_string())
    };
    let records_file=write("task-records.md",canonical)?;
    let approved=alondra_engine_kernel_api::launches::approved_plan_for_a_new_session(state,task);
    let plan_file=if approved.is_empty(){None}else{Some(write("approved-plan.md",&approved)?)};
    let parts=alondra_store::RefreshParts{
        worktree:from.directory.to_owned(),
        branch:branch_of(from.directory),
        pull_requests:state.task_prs(task).map(|pr|format!("https://{}/{}/pull/{}{}",pr.host,pr.repository,pr.number,if pr.state==alondra_domain_model::PrState::Merged{" (merged)"}else{""})).collect(),
        plan:Some(approved).filter(|text|!text.is_empty()),plan_file,
        last_assistant_message:entries.iter().rev().find(|entry|entry.item.source==alondra_store::ContextSource::Assistant).map(|entry|entry.item.content.clone()),
        records_file,conversation_file:from.conversation_file.map(|conversation|conversation.display().to_string()),
        returned:from.returned,
        moved:from.moved,
    };
    let through=entries.last().map(|entry|entry.reference.clone());
    alondra_store::prepare_refresh_handoff(&parts,new_input,through,HandoffBudget{destination_context_tokens:window,reserved_tokens:alondra_store::HANDOFF_RESERVED_TOKENS}).map_err(|error|failure(handoff_refusal(error)).into())
}
/// The context window of `model` on `account`: the one the account's catalog gives or, when it
/// gives none, the last one a session of that account reported for that model.
fn window(domain:&dyn Runtime,state:&DomainState,account:&AccountKey,model:&str)->Option<u64>{
    state.model_catalogs.iter().find(|catalog|&catalog.account==account)
        .and_then(|catalog|catalog.models.iter().find(|candidate|candidate.model==model)).and_then(|model|model.context_window)
        .or_else(||domain.engine().reported_window(account,model))
}
/// What of a record goes with the first input of a moved task: a host takes an input of 1 MiB once
/// encoded, so a longer record goes to a file though the model would hold it.
const INLINE_RECORD_BYTES:usize=512*1024;
/// The context the new execution of `plan` starts from, within the window of the model it starts
/// with: the packet of a role for a change of role and for every session of a validator; for any
/// other, the task's canonical context and its retained public records, or files that hold them
/// when they do not fit.
fn handoff(owner:&mut dyn OwnerJournal,plan:&Plan,domain:&dyn Runtime)->Result<PreparedHandoff,StoreError>{
    let whole=owner.state().with_details_for(&plan.task)?.into_owned();
    let task=whole.tasks.get(&plan.task).ok_or_else(||failure("Task missing"))?;
    let home=domain.home();
    let window=window(domain,&whole,&plan.target_account,&plan.target_model.model.model);
    let role=if plan.kind==Kind::Stage{Some(plan.role.ok_or_else(||failure("A change of role names the role it hands over to"))?)}else{validating(task)};
    if let Some(role)=role{return role_handoff(&whole,task,role,&plan.source.directory,window,home)}
    let canonical=critical_context(&whole,task)?;
    let (entries,coverage)=retained_entries(&*owner,&plan.task)?;
    if plan.source.selection.as_ref().and_then(|selection|selection.effective.as_ref()).is_none(){return Err(failure("This older execution has no complete retained public history; continue its current native session").into())}
    if plan.kind==Kind::Refresh{return refresh_handoff(&whole,plan,home,&canonical,&entries,window)}
    let new_input="Continue this Alondra task from its public records. The user changed its provider or model. Preserve completed work and answer through Alondra.";
    let prepared=alondra_store::prepare_context_handoff(&canonical,new_input,&entries,&coverage,None,HandoffBudget{destination_context_tokens:window,reserved_tokens:alondra_store::HANDOFF_RESERVED_TOKENS});
    match prepared{
        Ok(prepared) if prepared.context.len()<=INLINE_RECORD_BYTES=>Ok(prepared),
        Ok(_)|Err(alondra_store::HandoffError::CriticalContextTooLarge{..})=>{
            let from=FilesHandoff{directory:&plan.source.directory,conversation_file:None,returned:false,moved:true};
            files_handoff(&whole,task,home,&from,&canonical,&entries,new_input,window)
        }
        Err(error)=>Err(failure(handoff_refusal(error)).into()),
    }
}
/// The validator's role when the task's current execution plays it: every session of it starts
/// from its packet, never from the task's record or a conversation.
fn validating(task:&alondra_domain_model::Task)->Option<ExecutionRole>{
    task.stages.role().filter(|role|*role==ExecutionRole::Validator)
}
/// Every public record the task retains, in order, and how complete they are.
fn retained_entries(owner:&dyn OwnerJournal,task:&TaskId)->Result<(Vec<ContextEntry>,alondra_store::HistoryCoverage),StoreError>{
    let mut entries:Vec<ContextEntry>=vec![];let mut after=None;let mut coverage;
    loop{
        let page=owner.retained_context(task,after.as_ref(),128)?;coverage=page.coverage;
        let next=page.next;let last=page.entries.last().map(|entry|entry.reference.clone());entries.extend(page.entries);
        if entries.len()>8192{return Err(failure("Public context exceeds the supported transfer page bound").into())}
        if next.is_none(){break}
        if last.as_ref().is_none_or(|last|Some(last.sequence)!=next){return Err(failure("Public context pagination did not advance").into())}
        after=last;
    }
    Ok((entries,coverage))
}
/// What a node starts from when its provider no longer holds its native session: as after a reset,
/// the task's records and approved plan written to the task's private folder and a handoff of
/// bounded size that names them, so it fits the host's startup data however long the task's
/// history is. A validator starts from its packet, as in every other start.
pub(crate) fn forgotten_session_handoff(domain:&dyn Runtime,task:&TaskId,account:&AccountKey,model:Option<&str>,directory:&str)->Result<String,DomainError>{
    let home=domain.home().to_path_buf();
    domain.own(scope(domain)?,|owner|{
        let whole=owner.state().with_details_for(task)?;
        let state=whole.as_ref();
        let task=state.tasks.get(task).ok_or_else(||failure("Task missing"))?;
        let window=model.and_then(|model|window(domain,state,account,model));
        if let Some(role)=validating(task){
            let prepared=role_handoff(state,task,role,directory,window,&home)?;
            return Ok(format!("{}\n{}",prepared.context,prepared.new_input))
        }
        let canonical=critical_context(state,task)?;
        let (entries,_)=retained_entries(&*owner,&task.id)?;
        let from=FilesHandoff{directory,conversation_file:None,returned:false,moved:false};
        let prepared=files_handoff(state,task,&home,&from,&canonical,&entries,"Continue this Alondra task. The provider no longer holds the session this node ran in. Preserve completed work and answer through Alondra.",window)?;
        Ok(format!("{}\n{}",prepared.context,prepared.new_input))
    }).map_err(store_failure).map(|(value,_)|value)
}
/// What a new execution that plays `role` in `directory` starts from: the packet Alondra writes for
/// it, never the conversation before it. The files the packet names go to the task's folder in
/// `home`, written again on every attempt.
fn role_handoff(state:&DomainState,task:&alondra_domain_model::Task,role:ExecutionRole,directory:&str,window:Option<u64>,home:&std::path::Path)->Result<PreparedHandoff,StoreError>{
    use alondra_engine_kernel_api::stage_packet::{self,StageFileBody};
    let missing=|missing:Vec<String>|failure(format!("Critical task context is missing: {}",missing.join(", ")));
    let folder=alondra_engine_ports::files_retention::task_scratch(home,&task.id.0).ok_or_else(||failure("The task has no folder of its own"))?;
    let packet=stage_packet::stage_packet(state,task,role,directory,branch_of(directory).as_deref(),&folder.display().to_string()).map_err(missing)?;
    let images=alondra_engine_ports::kept_images::HomeImages::new(home);
    for file in stage_packet::stage_files(state,task,role).map_err(missing)?{
        let bytes=match file.body{
            StageFileBody::Text(text)=>text.into_bytes(),
            StageFileBody::Spec(alondra_domain_model::specs::SpecContent::Text(text))=>text.clone().into_bytes(),
            StageFileBody::Spec(alondra_domain_model::specs::SpecContent::Mockup(image))=>alondra_domain_model::specs::KeptImages::read(&images,image)
                .ok_or_else(||failure(format!("The copy of the mockup {} is gone from Alondra's files",file.path)))?,
        };
        if std::path::Path::new(&file.path).components().any(|part|!matches!(part,std::path::Component::Normal(_))){
            return Err(failure(format!("{} is not a path inside the task's folder",file.path)).into())
        }
        let path=folder.join(&file.path);
        if let Some(parent)=path.parent(){std::fs::create_dir_all(parent).map_err(|error|failure(format!("The task's folder could not be made: {error}")))?;}
        alondra_foundation::save::atomic(&path,&bytes).map_err(|error|failure(format!("{} could not be written: {error}",file.path)))?;
    }
    alondra_store::prepare_packet_handoff(&packet,&stage_input(role),HandoffBudget{destination_context_tokens:window,reserved_tokens:alondra_store::HANDOFF_RESERVED_TOKENS})
        .map_err(|error|failure(handoff_refusal(error)).into())
}
/// Starts, when it is due, the change of role the staged task owes: the account and model of its
/// next role are chosen now, its current execution keeps every input from then on, and the change
/// waits for it to rest before it ends it. False when nothing is due or another change holds it.
pub(crate) fn request_stage(domain:&Arc<dyn Runtime>,task:&TaskId)->Result<bool,DomainError>{
    let initial=domain.state();
    let Some(held)=initial.tasks.get(task) else{return Ok(false)};
    let Some(handover)=held.stages.handover.clone().filter(StageHandover::due) else{return Ok(false)};
    if held.specs.being_written(){return Ok(false)}
    if held.state.terminal() || held.ending.is_some() || held.pending_selection.is_some() || initial.live_continuation(task).is_some() || current(&**domain,task)?.is_some(){return Ok(false)}
    let Some(execution)=initial.lifecycle_of(task)?.execution().cloned() else{
        if !starts_elsewhere(&**domain,task){refuse_stage_without_execution(&**domain,task,&handover)?;}
        return Ok(false)
    };
    let intent=held.stages.selections.get(&handover.to).cloned().ok_or_else(||failure("The task has no selection for the role it hands over to"))?;
    let (backend,_)=domain.sdk().ok_or_else(||failure("The provider runtime is unavailable"))?;
    let selected=backend.for_provider(held.provider,domain.home()).map_err(failure)?;
    let host_directory=selected.state_root.join(execution.instance().as_str());
    let denied=alondra_daemon_engine_model::LaunchOptions::load(&host_directory).map(|options|options.disallowed_tools).map_err(failure)?;
    let now=alondra_core::now_millis();
    let trial=initial.trial_arm_due(held).and_then(|arm|domain.engine().select_account(domain.home(),&arm.selection(&intent),&denied,now).ok().map(|decision|(decision,arm)));
    let (decision,trial_arm)=match trial{
        Some((decision,arm))=>(decision,Some(arm)),
        None=>(domain.engine().select_account(domain.home(),&intent,&denied,now)?,None),
    };
    let id=format!("stage-{}",alondra_foundation::random_hex(16));
    let arm_reason=trial_arm.as_ref().map(|arm|format!(" It runs the implementer trial's arm {} at effort {}.",arm.model,arm.reasoning_effort)).unwrap_or_default();
    let reason=format!("The {} takes the task over. {}{arm_reason}",handover.to.as_str(),decision.reason).chars().take(1900).collect::<String>();
    let pending=PendingTaskSelection{account:decision.account.clone(),model:decision.selection.clone(),reason:reason.clone()};
    let expected_selection=initial.task_selection_stamp(task).unwrap_or_default();
    let command=envelope(&**domain,&format!("{id}-begin"),Command::BeginStageHandover{task_id:task.clone(),expected_selection:expected_selection.clone(),transition:id.clone(),pending,trial_arm});
    domain.own(scope(&**domain)?,|owner|{
        if owner.state().lifecycle_of(task)?.execution()!=Some(&execution){return Err(DomainError::new("stale_execution","The task's execution changed; the change of role waits for the next look").into())}
        let source=owner.selection_source(task,host_directory)?;
        owner.stage_command(&Actor::System,&command,Attached::None)?;
        owner.request_provider_transition(&Plan{id:id.clone(),kind:Kind::Stage,task:task.clone(),expected_selection,source,target_account:decision.account,target_model:decision.selection,intent,reason,conversation_file:None,role:Some(handover.to),resume_session:None})
    }).map_err(store_failure)?;
    log!("{task} hands over to its {}: {id}",handover.to.as_str());
    Ok(true)
}
/// A change of role leaves from the task's execution: without one no look can ever start it, so
/// it waits for the user. A task has one open start problem at a time, so it waits while another
/// one is open.
fn refuse_stage_without_execution(domain:&dyn Runtime,task:&TaskId,handover:&StageHandover)->Result<(),DomainError>{
    let id=format!("stage-{}",alondra_foundation::random_hex(16));
    domain.own(scope(domain)?,|owner|{
        let due=owner.state().tasks.get(task).is_some_and(|held|held.stages.handover.as_ref()==Some(handover));
        if !due || owner.state().open_start_problem(task).is_some() || owner.state().lifecycle_of(task)?.execution().is_some(){return Ok(())}
        owner.stage_command(&Actor::System,&envelope(domain,&format!("{id}-failed"),Command::StageHandoverFailed{task_id:task.clone(),transition:None,refused:true}),Attached::None)?;
        owner.stage_command(&Actor::System,&envelope(domain,&format!("{id}-start-problem"),Command::RaiseStartProblem{task_id:task.clone(),problem:StartProblem::StageStartRefused{role:handover.to,error:"The task has no execution to hand over from".into()}}),Attached::None)?;
        Ok(())
    }).map_err(store_failure).map(drop)
}
/// What the measures keep of a stage's new execution: its model, provider and why, by the agent
/// that runs it, whose role the task's record says.
fn record_stage_launch(domain:&dyn Runtime,plan:&Plan){
    let read=domain.read();
    let Some(task)=read.state().tasks.get(&plan.task) else{return};
    let decision=crate::domain_store::model_metrics::Decision{
        task_id:task.id.0.clone(),request_id:task.request_id.0.clone(),agent_id:task.agent_id.as_ref().map(|agent|agent.0.clone()),at:alondra_core::now_millis(),
        kind:crate::domain_store::model_metrics::DecisionKind::Launch,model:Some(plan.target_model.model.wire_id()),effort:plan.target_model.reasoning_effort.clone(),
        approach:None,chosen_by:alondra_domain_model::ModelChooser::Orchestrator,reason:Some(plan.reason.clone()),title:task.title.clone(),provider:Some(plan.target_account.provider),tags:None,
    };
    drop(read);
    if let Err(error)=domain.record_model_decision(&decision){log!("could not record the model of {}'s new stage: {error:#}",plan.task);}
}
/// Whether the execution a stage leaves rests with nothing pending: no turn, no work of its own,
/// no decision or question it waits on, no input already sent to it.
fn stage_drained(domain:&dyn Runtime,plan:&Plan)->Result<bool,DomainError>{
    let state=domain.state();
    Ok(drained(domain,plan)? && state.lifecycle_of(&plan.task)?.cards().is_empty() && !state.asks_open(&plan.task,&plan.source.agent))
}
fn prepare_context(domain:&dyn Runtime,plan:&Plan)->Result<PreparedHandoff,DomainError>{
    domain.own(scope(domain)?,|owner|{
        let prepared=handoff(owner,plan,domain)?;
        if let Some(through)=&prepared.coverage.through{owner.pin_context(&plan.id,through)?;}
        owner.provider_transition_phase(&plan.id,Phase::SourceFenced,Phase::ContextReady,serde_json::to_value(&prepared).map_err(failure)?)?;
        Ok(prepared)
    }).map_err(store_failure).map(|(value,_)|value)
}
/// Why a session starts anew: its conversation's prompt cache expired, and the new session reads
/// that conversation from a file when it needs to; its session cannot open, and the new one starts
/// in `directory` when the task's folder could not come back where it was; or delivered work came
/// back to a task without stages and its new round starts in a new session.
pub(crate) enum Anew{CacheExpired{conversation_file:std::path::PathBuf},Fresh{cause:alondra_domain_model::FreshSessionCause,directory:Option<String>},WorkReturned}
/// Starts the task's execution in `host_directory` again as a new session of its model and
/// account, in the owner's transaction that decided it: the new session carries on from the task's
/// records, and from the conversation before it when Claude still has it. The task keeps a pending
/// selection equal to its own until the new session took its input, so every hold of a selection
/// change holds it meanwhile, and keeps why Claude lost its session's history. Nothing is
/// requested when the handoff could not be prepared now, nor in place of a session whose history
/// is missing that never started a turn: a new one would not start either.
pub(crate) fn request_refresh(owner:&mut dyn OwnerJournal,domain:&dyn Runtime,task:&TaskId,host_directory:std::path::PathBuf,anew:Anew)->Result<String,StoreError>{
    let (reason,conversation_file,missing,moved_to)=match anew{
        Anew::CacheExpired{conversation_file}=>("The prompt cache of the conversation expired",Some(conversation_file),None,None),
        Anew::Fresh{cause,directory}=>(fresh_reason(&cause),None,Some(cause),directory),
        Anew::WorkReturned=>("Delivered work came back: its new round starts in a new session",None,None,None),
    };
    if missing.is_some() && moved_to.is_none() && !ran_a_turn(owner.state(),task){return Err(failure("The task's session never started a turn; a new one would not start either").into())}
    let conversation_file=conversation_file.filter(|_|owner.state().tasks.get(task).is_none_or(|held|validating(held).is_none()));
    let mut source=owner.selection_source(task,host_directory)?;
    if let Some(folder)=moved_to{source.directory=folder;}
    let mut intent=source.selection.clone().ok_or_else(||failure("The task has no model selection"))?;
    let last=intent.effective.as_ref().ok_or_else(||failure("The execution's model is unknown"))?;
    let target_model=owner.state().current_model(&source.account,last)?;
    intent.effective=Some(target_model.clone());
    let plan=Plan{id:format!("refresh-{}",alondra_foundation::random_hex(16)),kind:Kind::Refresh,task:task.clone(),expected_selection:owner.state().task_selection_stamp(task).unwrap_or_default(),
        target_account:source.account.clone(),target_model,intent,reason:reason.into(),conversation_file,role:None,resume_session:None,source};
    handoff(owner,&plan,domain)?;
    owner.validate_selection_source(&plan)?;
    if let Some(cause)=missing{
        let command=CommandEnvelope{protocol_version:PROTOCOL_VERSION,data_epoch:owner.state().data_epoch.clone(),command_id:format!("{}-fresh",plan.id).as_str().into(),expected_revision:0,
            command:Command::RecordFreshSession{task_id:task.clone(),cause:cause.clone()}};
        owner.stage_command(&Actor::System,&command,Attached::None)?;
    }
    let pending=PendingTaskSelection{account:plan.target_account.clone(),model:plan.target_model.clone(),reason:plan.reason.clone()};
    let command=CommandEnvelope{protocol_version:PROTOCOL_VERSION,data_epoch:owner.state().data_epoch.clone(),command_id:format!("{}-pending",plan.id).as_str().into(),expected_revision:0,
        command:Command::RecordTaskSelection{task_id:task.clone(),selection:plan.intent.clone(),pending:Some(pending)}};
    owner.stage_command(&Actor::System,&command,Attached::None)?;
    owner.request_provider_transition(&plan)?;
    Ok(plan.id)
}
/// Why the session of the task cannot go on, as the change that replaces it says.
fn fresh_reason(cause:&alondra_domain_model::FreshSessionCause)->&'static str{
    use alondra_domain_model::FreshSessionCause as Cause;
    match cause{
        Cause::WorktreeRecreatedFromBranch|Cause::WorktreeRecreatedFromBase{..}=>"The task's work folder was deleted and Alondra made it again, so the earlier session cannot go on there",
        Cause::ResumedSessionNeverStarted=>"Claude did not start in the earlier session",
        Cause::HostLaunchRefused{..}=>"Alondra refused to launch the host of the earlier session: its startup data cannot be handed to a host",
        _=>"Claude could not resume the earlier session, whose history is gone",
    }
}
/// Whether the task's current execution started a turn since its admission.
pub(crate) fn ran_a_turn(state:&DomainState,task:&TaskId)->bool{
    let Some(journal)=state.lifecycle_journal.get(task) else{return false};
    let admitted=journal.iter().rposition(|record|matches!(record,LifecycleRecord::Admitted{..})).unwrap_or(0);
    journal.iter().skip(admitted).any(|record|matches!(record,LifecycleRecord::TurnStarted{..}))
}
/// Ends the execution a task moves from and seals it: its host stops, what it did is committed
/// with its end, and the ended host is the proof that nothing of it writes any more.
fn end_source(domain:&Arc<dyn Runtime>,plan:&Plan)->Result<(),DomainError>{
    domain.own(scope(&**domain)?,|owner|owner.validate_selection_binding(plan)).map_err(store_failure)?;
    let alive=!matches!(alondra_engine_ports::agent_host::of(domain.ports()).and_then(|hosts|hosts.claim(&plan.source.host_directory)),Ok(Retained::Ended(_)));
    if source_never_hosted(&**domain,plan)?{
        return domain.own(scope(&**domain)?,|owner|owner.source_unhosted(plan)).map_err(store_failure).map(drop);
    }
    let fenced=domain.selection_changes().fences.lock_or_recover("the provider transition fences").contains_key(&plan.id);
    if !fenced && (alive || !host_ended(&**domain,&plan.task)? || crate::sdk_owner::claims_left(&**domain,&plan.task).map_err(failure)?){end_and_fence(domain,plan)?;}
    ensure_fence(&**domain,plan)?;
    let fences=domain.selection_changes().fences.lock_or_recover("the provider transition fences");
    domain.own(scope(&**domain)?,|owner|owner.source_fenced(plan,fences.get(&plan.id).unwrap())).map_err(store_failure).map(drop)
}
/// Whether no host ever wrote its bootstrap in the source's folder, which is still there, and no claim
/// of the task is left: a launch that failed before its host existed has nothing that could still
/// write. A folder that is gone proves nothing.
fn source_never_hosted(domain:&dyn Runtime,plan:&Plan)->Result<bool,DomainError>{
    let absent=plan.source.host_directory.is_dir() && matches!(alondra_engine_ports::agent_host::of(domain.ports()).and_then(|hosts|hosts.claim(&plan.source.host_directory)),Ok(Retained::Absent));
    Ok(absent && !crate::sdk_owner::claims_left(domain,&plan.task).map_err(failure)?)
}
/// Whether the end of the task's current execution is already committed. A host that resumed the
/// same execution after it may still run: only the host's lock says whether one does.
fn host_ended(domain:&dyn Runtime,task:&TaskId)->Result<bool,DomainError>{
    let read=domain.read();
    let journal=read.state().lifecycle_journal.get(task).ok_or_else(||failure("The task has no lifecycle"))?;
    let admitted=journal.iter().rposition(|record|matches!(record,LifecycleRecord::Admitted{..})).unwrap_or(0);
    Ok(journal.iter().skip(admitted).any(|record|matches!(record,LifecycleRecord::HostEnded{..}|LifecycleRecord::HostStopped{..}|LifecycleRecord::ExecutionReleased{..})))
}
/// The move ends now, before its target starts: the task leaves its execution and keeps the
/// selection it moved with, and its next node starts on the new account from the prepared context
/// when something resumes it. A paused task stays paused.
fn defer(domain:&dyn Runtime,change:&Transition)->Result<(),DomainError>{
    let plan=&change.plan;
    domain.own(scope(domain)?,|owner|{
        owner.stage_command(&Actor::System,&envelope(domain,&format!("{}-deferred",plan.id),Command::DeferTaskMove{task_id:plan.task.clone(),account:plan.target_account.clone()}),Attached::None)?;
        owner.provider_transition_phase(&plan.id,Phase::ContextReady,Phase::Done,json!({"deferred_start":true,"context":change.facts}))
    }).map_err(store_failure).map(drop)
}
fn start_target(domain:&Arc<dyn Runtime>,plan:&Plan,prepared:PreparedHandoff)->Result<(),DomainError>{
    let task=&plan.task;
    let (backend,_)=domain.sdk().ok_or_else(||failure("Provider runtime missing"))?;
    let plugin=domain.ports().plugins().node(domain.home()).filter(|plugin|plugin.is_dir()).or_else(||Some(domain.home().join(crate::plugins::NODE)).filter(|plugin|plugin.is_dir())).ok_or_else(||failure("Alondra's task plugin is unavailable; run alondra doctor --fix"))?;
    let launch=crate::sdk_owner::Launch{task:task.clone(),name:domain.read().state().tasks[task].title.clone(),directory:plan.source.directory.clone(),prompt:prepared.new_input,plugin,options:alondra_daemon_engine_model::LaunchOptions{provider:plan.target_account.provider,selection:Some(applied(plan)),model:Some(plan.target_model.model.model.clone()),effort:plan.target_model.reasoning_effort.clone(),disallowed_tools:plan.source.disallowed_tools.clone()},model:None,account:plan.target_account.account.clone()};
    let driver=crate::sdk_owner::continue_session(Arc::clone(domain),backend,launch,crate::sdk_owner::Continuation::Transition{id:plan.id.clone()})
        .map_err(|failed|failed.refusal.unwrap_or_else(||failure(failed.why)))?;
    domain.add_sdk_owner(crate::sdk_owner::Owner::spawn(driver));
    Ok(())
}
/// Starts on its new account the task a move left waiting, once it has something to go on with.
pub(crate) async fn start_moved(domain:&Arc<dyn Runtime>,task:&TaskId)->Result<bool,DomainError>{
    let _advance=domain.selection_changes().advancing.lock().await;
    if !starts_elsewhere(&**domain,task) || !ready_to_start(&**domain,task)? || !admitted(&**domain,task){return Ok(false)}
    let change=domain.store().lock_or_exit("the domain store").deferred_move(task).map_err(failure)?.ok_or_else(||failure("The move is missing"))?;
    let prepared=serde_json::from_value(prepared_facts(change.clone())).map_err(failure)?;
    match start_target(domain,&change.plan,prepared){
        Err(error) if REFUSED_STARTS.contains(&error.code.as_str())=>{refuse_start(&**domain,&change,&error.message)?;Ok(false)}
        started=>started.map(|()|true),
    }
}
/// The refusals of a new role's start that last only until an account has quota or a session again,
/// and its models were read again: the change of role waits for one, as an automatic launch does, and
/// tries again on the next look.
const WAITS_FOR_ACCOUNT:[&str;4]=["account_unavailable","account_signed_out","account_check_in_progress","model_catalog_unavailable"];
/// The refusals the start of a moved task or of a new role gets again however often it is tried: its context does not
/// fit the destination, its model is no longer offered there, or the account cannot take it until
/// the user acts.
const REFUSED_STARTS:[&str;4]=["handoff_budget","model_unavailable","account_unavailable","paid_authorization_required"];
/// Ends the start of a moved task that is refused for good: the move waits at `StartRefused`, the
/// task says why it did not move, and a card asks the user to try again or cancel the task.
fn refuse_start(domain:&dyn Runtime,change:&Transition,reason:&str)->Result<(),DomainError>{
    let plan=&change.plan;
    let reason:String=reason.chars().take(1900).collect();
    log!("{} cannot start on {}; it waits for the user: {reason}",plan.task,plan.target_account.wire_id());
    domain.own(scope(domain)?,|owner|{
        let selection=owner.state().tasks.get(&plan.task).ok_or_else(||failure("Task missing"))?.selection.clone();
        let refused=MoveRefused{account:plan.target_account.clone(),reason:reason.clone()};
        owner.stage_command(&Actor::System,&envelope(domain,&format!("{}-start-refused-{}",plan.id,alondra_core::now_millis()),Command::AbortTaskSelection{task_id:plan.task.clone(),selection,refused:Some(refused)}),Attached::None)?;
        owner.stage_command(&Actor::System,&envelope(domain,&format!("{}-start-problem-{}",plan.id,alondra_core::now_millis()),Command::RaiseStartProblem{task_id:plan.task.clone(),problem:StartProblem::MoveStartRefused{account:plan.target_account.clone(),error:reason.clone()}}),Attached::None)?;
        owner.provider_transition_phase(&plan.id,Phase::Done,Phase::StartRefused,json!({"reason":reason,"context":change.facts["context"]}))
    }).map_err(store_failure).map(drop)
}
/// The user chose to try again the refused start of a moved task: its move goes back to waiting
/// for its target to start, and the next pass tries it once more.
fn retry_refused(domain:&dyn Runtime,change:&Transition)->Result<bool,DomainError>{
    let retry={
        let read=domain.read();let state=read.state();
        state.open_start_problem(&change.plan.task).is_none() && state.last_start_problem(&change.plan.task).is_some_and(|card|!card.withdrawn && matches!(&card.payload,
            InteractionPayload::Question{answer:Some(answer),..} if answer.option_id==START_RETRY)
            && matches!(alondra_domain_model::start_problem::from_body(&card.body),Some(StartProblem::MoveStartRefused{..})))
    };
    if !retry{return Ok(false)}
    log!("{} tries again to start on {}, as the user asked",change.plan.task,change.plan.target_account.wire_id());
    phase(domain,change,Phase::Done,json!({"deferred_start":true,"context":change.facts["context"]}))?;
    Ok(true)
}
/// Whether the gate lets the moved task's next node start, as it lets a queued task: a free slot,
/// the disk's floor and the Mac's memory hold it until there is room.
fn admitted(domain:&dyn Runtime,task:&TaskId)->bool{
    let Some(priority)=domain.read().state().tasks.get(task).map(|task|task.priority) else{return false};
    let now=alondra_core::now_millis();
    domain.gate().ask(alondra_engine_ports::admission::Waiting{key:alondra_engine_ports::admission::Key::Task(task.clone()),priority,resuming:false,since:now},now).is_ok()
}
/// Whether the task has something to go on with and nobody else to wait for: the moment its next
/// node starts, as the node it moved from would have resumed then. A delivery goes on once the
/// user sent it back.
fn ready_to_start(domain:&dyn Runtime,task:&TaskId)->Result<bool,DomainError>{
    ready_in(domain.read().state(),task)
}
/// `ready_to_start` over a state: the decision the daemon and the whole-machine model share.
pub(crate) fn ready_in(state:&DomainState,task:&TaskId)->Result<bool,DomainError>{
    use alondra_domain::{Capacity,LiveState,Owed,TaskPhase};
    let lifecycle=state.lifecycle_of(task)?;
    let goes_on=match lifecycle.phase(){
        TaskPhase::InProgress=>matches!(lifecycle.live(),Some(LiveState::Working(_)|LiveState::WaitingCapacity(Capacity::Gate))),
        TaskPhase::Delivered=>lifecycle.obligation().is_some_and(|obligation|obligation.owed==Owed::Start),
        _=>false,
    };
    Ok(!lifecycle.pending_inputs().is_empty() && goes_on)
}
/// How a move whose source has ended goes on: its target starts now, or the move ends at once and
/// the target starts when something resumes the task. A move never waits for the task to be ready.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum MoveStart{Start,Defer}
pub(crate) fn move_start(state:&DomainState,task:&TaskId)->Result<MoveStart,DomainError>{
    Ok(if ready_in(state,task)?{MoveStart::Start}else{MoveStart::Defer})
}
/// Stops the source's host and commits its end, keeping as the fence the folder the end was read
/// from, still locked: a lock released and taken again can be held meanwhile by a child this
/// daemon forked that has not exec'd yet, which would read as a host that still runs.
fn end_and_fence(domain:&Arc<dyn Runtime>,plan:&Plan)->Result<(),DomainError>{
    let (backend,_)=domain.sdk().ok_or_else(||failure("The provider runtime is unavailable"))?;
    domain.stop_sdk_host(&plan.source.agent).map_err(failure)?;
    let claimed=crate::sdk_owner::end_and_claim_unowned_host(Arc::clone(domain),backend,plan.task.clone()).map_err(failure)?;
    if let Some(proof)=claimed.filter(|proof|proof.state_dir()==plan.source.host_directory){
        domain.selection_changes().fences.lock_or_recover("the provider transition fences").insert(plan.id.clone(),proof);
    }
    ensure_fence(&**domain,plan)
}
/// Keeps `proof`, the claim on the ended host the change takes the task from, as the proof of its
/// end the change needs before its target starts.
pub(crate) fn keep_fence(domain:&dyn Runtime,id:&str,proof:EndedHost){
    domain.selection_changes().fences.lock_or_recover("the provider transition fences").insert(id.to_owned(),proof);
}
fn ensure_fence(domain:&dyn Runtime,plan:&Plan)->Result<(),DomainError>{
    if domain.selection_changes().fences.lock_or_recover("the provider transition fences").contains_key(&plan.id) || source_never_hosted(domain,plan)?{return Ok(())}
    let retained=alondra_engine_ports::agent_host::of(domain.ports()).and_then(|hosts|hosts.claim(&plan.source.host_directory)).map_err(failure)?;
    let proof=match retained{Retained::Ended(proof)=>proof,Retained::Held=>return Err(failure("The source host still holds its native execution")),Retained::Absent=>return Err(failure("The source host fence is missing; its absence is not continuation proof"))};
    domain.selection_changes().fences.lock_or_recover("the provider transition fences").insert(plan.id.clone(),proof);
    Ok(())
}

/// Ends a change of a task that is ending: the context it prepared is released and no agent
/// starts. The task's cancel already dropped the change of role it carried.
fn abort_for_ended_task(domain:&dyn Runtime,change:&Transition)->Result<(),DomainError>{
    let plan=&change.plan;
    domain.own(scope(domain)?,|owner|{
        owner.release_context(&plan.id,&plan.task)?;
        owner.provider_transition_phase(&plan.id,change.phase,Phase::Aborted,json!({"previous_phase":change.phase,"task_ended":true}))
    }).map_err(store_failure)?;
    domain.selection_changes().fences.lock_or_recover("the provider transition fences").remove(&plan.id);
    Ok(())
}
/// Ends a change whose new execution already took its first input up: no observation of a host
/// records it once that host is gone.
fn settle_taken_up(domain:&dyn Runtime,change:&Transition)->Result<Option<Phase>,DomainError>{
    let task=&change.plan.task;
    let taken_up={
        let read=domain.read();let state=read.state();
        let lifecycle=state.lifecycle_of(task)?;
        change.facts["input"].as_str().is_some_and(|input|state.took_up(task,input)).then(||lifecycle.execution().cloned().zip(lifecycle.cursor())).flatten()
    };
    let Some((execution,cursor))=taken_up else{return Ok(None)};
    domain.own(scope(domain)?,|owner|owner.observe_provider_transition(&execution,cursor)).map_err(store_failure)?;
    let finished=domain.store().lock_or_exit("the domain store").provider_transition_finished(&change.plan.id).map_err(failure)?;
    Ok(finished.then_some(Phase::Done))
}
/// Whether the task is ending or ended, so no change may start a new agent for it.
fn task_ending(domain:&dyn Runtime,task:&TaskId)->Result<bool,DomainError>{
    let read=domain.read();
    let ended=matches!(read.state().lifecycle_of(task)?.phase(),alondra_domain::TaskPhase::Finishing|alondra_domain::TaskPhase::Completed|alondra_domain::TaskPhase::Cancelled);
    Ok(ended || read.state().tasks.get(task).is_none_or(|held|held.ending.is_some() || held.state.terminal()))
}

pub async fn advance(domain:&Arc<dyn Runtime>,task:&TaskId)->Result<Phase,DomainError>{
    let _advance=domain.selection_changes().advancing.lock().await;
    loop{
        let change=current(&**domain,task)?.ok_or_else(||failure("No selection change is pending"))?;
        if *domain.selection_changes().crash_at.lock_or_recover("the transition's crash point")==Some(change.phase){return Err(failure("the daemon died"))}
        let plan=&change.plan;
        if plan.kind==Kind::Model && plan.target_account!=plan.source.account{return Err(failure("The account and provider of this native session cannot change; create a new node"))}
        if plan.kind==Kind::Model && matches!(change.phase,Phase::SourceFenced|Phase::ContextReady|Phase::TargetAdmitted|Phase::Consumed){return Err(failure("Session transfer is disabled; the node keeps its original account and native history"))}

        if (matches!(change.phase,Phase::Requested|Phase::Draining|Phase::TargetAdmitted|Phase::TargetReady) || (plan.kind==Kind::Stage && matches!(change.phase,Phase::SourceFenced|Phase::ContextReady))) && task_ending(&**domain,task)?{
            abort_for_ended_task(&**domain,&change)?;
            return Ok(Phase::Aborted)
        }
        match change.phase{
            Phase::Requested=>match classify(plan){
                SelectionTransition::Reject(reason)=>return Err(failure(reason)),
                SelectionTransition::Keep=>{apply_selection(&**domain,plan,Phase::Requested,Phase::Done,json!({"unchanged_execution":true}))?;return Ok(Phase::Done)},
                SelectionTransition::ApplyNextTurn=>phase(&**domain,&change,Phase::Draining,json!({}))?,
                SelectionTransition::CreateWithHandoff if matches!(plan.kind,Kind::Move|Kind::Refresh|Kind::Stage)=>phase(&**domain,&change,Phase::Draining,json!({}))?,
                _=>return Err(failure("This change requires a new native session; create a new node instead")),
            },
            Phase::Draining if plan.kind==Kind::Stage=>{
                if crate::sdk_owner::being_retaken(&**domain,task){return Ok(Phase::Draining)}
                if !domain.owns_sdk_host(&plan.source.agent){
                    let (backend,_)=domain.sdk().ok_or_else(||failure("The provider runtime is unavailable"))?;
                    let plugin=domain.home().join(crate::plugins::NODE);
                    if crate::sdk_owner::adopt_for_transition(Arc::clone(domain),backend,task.clone(),Some(&plugin)).map_err(failure)?{return Ok(Phase::Draining)}
                }
                let ended=matches!(alondra_engine_ports::agent_host::of(domain.ports()).and_then(|hosts|hosts.claim(&plan.source.host_directory)),Ok(Retained::Ended(_)));
                if !ended && !stage_drained(&**domain,plan)?{return Ok(Phase::Draining)}
                end_source(domain,plan)?
            }
            Phase::Draining if matches!(plan.kind,Kind::Move|Kind::Refresh)=>{
                if crate::sdk_owner::being_retaken(&**domain,task){return Ok(Phase::Draining)}
                end_source(domain,plan)?
            }
            Phase::Draining=>{
                if matches!(classify(plan), SelectionTransition::ApplyNextTurn) && abort_unapplied_model_change(&**domain, &change)? { return Ok(Phase::Aborted) }
                domain.own(scope(&**domain)?,|owner|owner.validate_selection_source(plan)).map_err(store_failure)?;
                if !drained(&**domain,plan)? {
                    if !domain.owns_sdk_host(&plan.source.agent){
                        let (backend,_)=domain.sdk().ok_or_else(||failure("Provider runtime missing"))?;
                        let plugin=domain.home().join(crate::plugins::NODE);
                        if crate::sdk_owner::adopt_for_transition(Arc::clone(domain),backend,task.clone(),Some(&plugin)).map_err(failure)?{return Ok(Phase::Draining)}
                        if !drained(&**domain,plan)?{return Err(failure("The source ended with unresolved work or delivery; its native input cannot be repeated"))}
                    }else{return Ok(Phase::Draining)}
                }
                if !domain.owns_sdk_host(&plan.source.agent){
                    let (backend,_)=domain.sdk().ok_or_else(||failure("The native runtime is unavailable"))?;
                    let plugin=domain.ports().plugins().node(domain.home()).ok_or_else(||failure("The node plugin is unavailable; run alondra doctor --fix"))?;
                    if !crate::sdk_owner::adopt_for_transition(Arc::clone(domain),backend,task.clone(),Some(&plugin)).map_err(failure)?{return Err(failure("The existing native session cannot be adopted; create a new node instead of transferring it"))}
                    return Ok(Phase::Draining)
                }
                let available=domain.read().state().lifecycle_of(task)?.resource()==Some(alondra_domain::ResourceEvidence::Available);
                if available && matches!(classify(plan),SelectionTransition::ApplyNextTurn){
                    let handed=match domain.own(scope(&**domain)?,|owner|owner.configure_transition_model(plan)).map_err(store_failure) {
                        Ok((handed, _)) => handed,
                        Err(error) if error.code == "native_model_control_rejected" => {
                            if abort_unapplied_model_change(&**domain, &change)? { return Ok(Phase::Aborted) }
                            return Err(error)
                        }
                        Err(error) => return Err(error),
                    };
                    if !handed{return Ok(Phase::Draining)}
                    crate::sdk_owner::retain_selection_options(&plan.source.host_directory,applied(plan)).map_err(failure)?;
                    apply_selection(&**domain,plan,Phase::Draining,Phase::TargetReady,json!({"same_host":true}))?;
                    let now=current(&**domain,task)?.unwrap();phase(&**domain,&now,Phase::Done,json!({"same_host":true}))?;return Ok(Phase::Done)
                }
                if !available || !matches!(classify(plan),SelectionTransition::ApplyNextTurn){return Err(failure("The existing native session cannot apply this model change; create a new node"))}
                end_and_fence(domain,plan)?;
                let fences=domain.selection_changes().fences.lock_or_recover("the provider transition fences");
                domain.own(scope(&**domain)?,|owner|owner.source_fenced(plan,fences.get(&plan.id).unwrap())).map_err(store_failure)?;
            }
            Phase::SourceFenced if plan.resume_session.is_some()=>{
                ensure_fence(&**domain,plan)?;
                domain.own(scope(&**domain)?,|owner|owner.provider_transition_phase(&plan.id,Phase::SourceFenced,Phase::ContextReady,serde_json::to_value(resumed_context()).map_err(failure)?)).map_err(store_failure)?;
            }
            Phase::SourceFenced=>{ensure_fence(&**domain,plan)?;prepare_context(&**domain,plan)?;}
            Phase::ContextReady=>{
                ensure_fence(&**domain,plan)?;
                match if plan.kind==Kind::Move{move_start(domain.read().state(),task)?}else{MoveStart::Start}{
                    MoveStart::Defer=>{defer(&**domain,&change)?;return Ok(Phase::Done)}
                    MoveStart::Start=>{
                        if plan.kind==Kind::Stage && !domain.gate().may_take_turn(task,alondra_core::now_millis()){return Ok(Phase::ContextReady)}
                        if plan.kind==Kind::Stage && task_ending(&**domain,task)?{
                            abort_for_ended_task(&**domain,&change)?;
                            return Ok(Phase::Aborted)
                        }
                        match start_target(domain,plan,serde_json::from_value(change.facts.clone()).map_err(failure)?){
                            Err(error) if plan.kind==Kind::Stage && WAITS_FOR_ACCOUNT.contains(&error.code.as_str())=>{
                                log!("the change of role of {task} waits for an account to start its {} on: {}",plan.role.map_or("next agent",|role|role.as_str()),error.message);
                                domain.gate().not_started(&alondra_engine_ports::admission::Key::Task(task.clone()));
                                return Ok(Phase::ContextReady)
                            }
                            started=>started?,
                        }
                        if plan.kind==Kind::Stage{record_stage_launch(&**domain,plan);}
                        return Ok(Phase::TargetAdmitted)
                    }
                }
            }
            Phase::TargetReady if change.facts["same_host"].as_bool()==Some(true)=>{phase(&**domain,&change,Phase::Done,change.facts.clone())?;return Ok(Phase::Done)}
            Phase::TargetAdmitted|Phase::TargetReady=>{
                ensure_fence(&**domain,plan)?;
                if let Some(done)=settle_taken_up(&**domain,&change)?{return Ok(done)}
                if let Some(agent)=domain.read().state().tasks.get(task).and_then(|task|task.agent_id.clone()) && !domain.owns_sdk_host(&agent) && !crate::sdk_owner::execution_in_hand(&**domain,task) && retake_due(&**domain,&plan.id){crate::sdk_owner::retake(&**domain,task.clone());}
                return Ok(change.phase)
            }
            Phase::Consumed=>{phase(&**domain,&change,Phase::Done,change.facts.clone())?;}
            Phase::Done|Phase::Aborted|Phase::StartRefused=>{domain.selection_changes().fences.lock_or_recover("the provider transition fences").remove(&plan.id);return Ok(change.phase)}
            Phase::Uncertain=>{
                abort(&**domain,task,change.facts["reason"].as_str().unwrap_or("The move was left without an outcome"),false,false)?;
                return Ok(Phase::Aborted)
            }
        }
    }
}

pub async fn run(domain:Arc<dyn Runtime>){
    let mut changed=domain.subscribe();
    loop{
        pass(&domain).await;
        tokio::select!{result=changed.changed()=>if result.is_err(){return},_=clock::sleep(std::time::Duration::from_secs(10))=>{}}
    }
}

/// Whether the admitted change `plan` may ask for a host again: never before `RETAKE_PAUSE_MS` after
/// its last ask, whatever woke the look. A due ask is recorded as made.
fn retake_due(domain:&dyn Runtime,plan:&str)->bool{
    let now=alondra_core::now_millis();
    let mut retaken=domain.selection_changes().retaken.lock_or_recover("the retakes of admitted changes");
    retaken.retain(|_,at|now.saturating_sub(*at)<RETAKE_PAUSE_MS);
    if retaken.contains_key(plan){return false}
    retaken.insert(plan.to_owned(),now);
    true
}

/// Whether the change's new execution is admitted: the task runs there already, so what failed is
/// its host, which the next look takes over again, and aborting would leave an execution nothing
/// starts.
fn target_admitted(domain:&dyn Runtime,task:&TaskId)->bool{
    current(domain,task).ok().flatten().is_some_and(|change|matches!(change.phase,Phase::TargetAdmitted|Phase::TargetReady|Phase::Consumed))
}

/// One look at every selection change: each advances as far as it can, ends aborted when a step
/// fails, and a task a move left waiting starts on its new account once it can.
pub async fn pass(domain:&Arc<dyn Runtime>){
    release_finished_fences(&**domain);
    crate::spec_writes::note_settings(&**domain);
    crate::spec_writes::write_owed(&**domain).await;
    let owed:Vec<TaskId>={
        let read=domain.read();
        read.state().tasks.values().filter(|task|task.stages.handover.as_ref().is_some_and(StageHandover::due) && !task.specs.being_written() && read.state().live_continuation(&task.id).is_none()).map(|task|task.id.clone()).collect()
    };
    for task in owed{
        if let Err(error)=request_stage(domain,&task){log!("the change of role of {task} could not start: {}",error.message);}
    }
    let pending=domain.store().lock_or_exit("the domain store").provider_transitions();
    for change in pending.unwrap_or_default(){
        if let Err(error)=advance(domain,&change.plan.task).await{
            log!("selection change of {} could not finish: {}",change.plan.task,error.message);
            if target_admitted(&**domain,&change.plan.task){
                log!("{} keeps its change: its new execution was admitted, so the next look takes it over again",change.plan.task);
                continue
            }
            if let Err(failed)=abort(&**domain,&change.plan.task,&error.message,REFUSED_STARTS.contains(&error.code.as_str()),error.code=="conflict"){log!("selection change of {} could not be aborted: {}",change.plan.task,failed.message);}
        }
    }
    let refused=domain.store().lock_or_exit("the domain store").refused_moves();
    for change in refused.unwrap_or_default(){
        if let Err(error)=retry_refused(&**domain,&change){log!("the refused start of {} could not be tried again: {}",change.plan.task,error.message);}
    }
    for (task,account) in waiting_to_go_on_elsewhere(&**domain,alondra_core::now_millis()){
        match request_resume(&**domain,&task,account.clone()){
            Ok(_)=>log!("{task} waits on its account's usage limit and would lose its prompt cache anyway: it goes on with account {} in the same session",account.wire_id()),
            Err(error)=>log!("{task} could not go on with account {}: {}",account.wire_id(),error.message),
        }
    }
    let moved=domain.store().lock_or_exit("the domain store").deferred_moves();
    for change in moved.unwrap_or_default(){
        if let Err(error)=start_moved(domain,&change.plan.task).await{log!("{} could not start on {}: {}",change.plan.task,change.plan.target_account.wire_id(),error.message);}
    }
}

pub(crate) fn release_finished_fences(domain:&dyn Runtime){
    let ids:Vec<String>=domain.selection_changes().fences.lock_or_recover("the provider transition fences").keys().cloned().collect();
    for id in ids{
        let ended=domain.store().lock_or_exit("the domain store").provider_transition_finished(&id).unwrap_or(false);
        if ended{domain.selection_changes().fences.lock_or_recover("the provider transition fences").remove(&id);}
    }
}
/// Ends a selection change that cannot finish: the task keeps the selection it had before, nothing
/// stays pending, and a move says on the task why it did not happen. A change of role that is
/// `refused` for good waits for the user at once. A refusal of the task's own records (`own_records`)
/// says nothing the user can act on, so its card words it itself.
pub(crate) fn abort(domain:&dyn Runtime,task:&TaskId,reason:&str,refused:bool,own_records:bool)->Result<(),DomainError>{
    let Some(change)=current(domain,task)? else{return Ok(())};
    let plan=&change.plan;
    let reason:String=reason.chars().take(1900).collect();
    let fresh_not_started=plan.kind==Kind::Refresh && plan.conversation_file.is_none()
        && matches!(change.phase,Phase::Requested|Phase::Draining|Phase::SourceFenced|Phase::ContextReady);
    let new_session_not_started=fresh_not_started && !own_records;
    domain.own(scope(domain)?,|owner|{
        if let Some(held)=owner.state().tasks.get(task).filter(|held|held.pending_selection.is_some()){
            let selection=if held.account_key()==plan.source.account{plan.source.selection.clone()}else{held.selection.clone()};
            let refused=(plan.kind==Kind::Move).then(||MoveRefused{account:plan.target_account.clone(),reason:reason.clone()});
            if fresh_not_started{
                if let Some(conversation)=owner.state().lifecycle_of(task).ok().and_then(|lifecycle|lifecycle.execution().map(|execution|execution.conversation().as_str().to_owned())){
                    owner.stage_command(&Actor::System,&envelope(domain,&format!("{}-cancelled",plan.id),Command::RecordCancelledNewSession{task_id:task.clone(),conversation}),Attached::None)?;
                }
            }
            owner.stage_command(&Actor::System,&envelope(domain,&format!("{}-aborted",plan.id),Command::AbortTaskSelection{task_id:task.clone(),selection,refused}),Attached::None)?;
        }
        owner.release_context(&plan.id,task)?;
        if plan.kind==Kind::Stage{
            owner.stage_command(&Actor::System,&envelope(domain,&format!("{}-failed",plan.id),Command::StageHandoverFailed{task_id:task.clone(),transition:Some(plan.id.clone()),refused}),Attached::None)?;
            if let (Some(role),true)=(plan.role,owner.state().tasks.get(task).and_then(|held|held.stages.handover.as_ref()).is_some_and(|handover|handover.refused)){
                owner.stage_command(&Actor::System,&envelope(domain,&format!("{}-start-problem",plan.id),Command::RaiseStartProblem{task_id:task.clone(),problem:StartProblem::StageStartRefused{role,error:if own_records{String::new()}else{reason.clone()}}}),Attached::None)?;
            }
        }
        owner.provider_transition_phase(&plan.id,change.phase,Phase::Aborted,json!({"previous_phase":change.phase,"reason":reason}))
    }).map_err(store_failure)?;
    domain.selection_changes().fences.lock_or_recover("the provider transition fences").remove(&plan.id);
    if new_session_not_started{crate::sdk_owner::new_session_cancelled(domain,task,&reason);}
    Ok(())
}

alondra_engine_kernel_api::extension!(Transitions);

pub trait TransitionsOf {
    fn selection_changes(&self) -> &Transitions;
}

impl<R: alondra_engine_ports::Runtime + ?Sized> TransitionsOf for R {
    fn selection_changes(&self) -> &Transitions {
        alondra_engine_ports::extension(self.as_runtime())
    }
}
