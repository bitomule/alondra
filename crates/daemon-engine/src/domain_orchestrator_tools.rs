// implements: worktree-volume
//! What the orchestrator does outside the domain, as 8ccd131's orchestrator tools did: launch an
//! Agent for a Task, type a message into an Agent's session, press Esc in it and read the
//! machine. Each call carries the orchestrator execution's bearer; the domain changes a call
//! implies (the new Agent, an assignment, a reopened Task) are that orchestrator's commands.
use alondra_engine_kernel_api::sdk_backend::SdkOf as _;
use alondra_engine_kernel_api::domain_runtime::RuntimeRecords as _;
use crate::gate::GateOf as _;
use crate::hosts::HostsOf as _;
use crate::live::LiveOf as _;
use crate::locks::Poisonable as _;
use alondra_engine_ports::Runtime;
use crate::domain_store::model_metrics::{Decision, DecisionKind};
use alondra_engine_ports::worktrees::Workplace;
use alondra_domain_model::{Actor, AgentId, DomainError, DomainState, ModelChooser, RequestId, TaskId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use alondra_engine_kernel_api::launches::{
    CanonicalTaskContext, MissionAuthor, approved_plan, canonical_task_context, own_worktree, producer_prompt,
    validate_native_requirements, validate_request_selection,
};

/// The orchestrator's starting model, for a relaunch of a task that never recorded one.
const DEFAULT_MODEL: &str = "sonnet";

/// What the user chose when asking for a Request: its project, options, issue and files.
pub type Choices = crate::domain_store::RequestLaunch;

pub fn request_choices(domain: &dyn Runtime, request: &RequestId) -> anyhow::Result<Option<Choices>> {
    domain.request_launch(request)
}

/// The orchestrator a local bearer belongs to, while its generation is current. A call that may
/// change `what` is recorded against its execution before it acts.
pub fn orchestrator(domain: &dyn Runtime, bearer: Option<&str>, what: Option<&str>) -> Result<Actor, DomainError> {
    let refused = || DomainError::new("forbidden", "the orchestrator's capability is required");
    let bearer = bearer.ok_or_else(refused)?;
    let principal = match what {
        Some(what) => domain.admit_change(bearer, what),
        None => domain.resolve_bearer(bearer),
    }.map_err(|_| refused())?;
    match principal {
        crate::domain_authority::Principal::Orchestrator { generation, .. } => Ok(Actor::Orchestrator { generation }),
        _ => Err(refused()),
    }
}

fn state(domain: &dyn Runtime) -> Result<std::sync::Arc<DomainState>, DomainError> {
    Ok(domain.state())
}

/// What a node starting on `task` reads: `state` with the details of `task` and of the ended
/// tasks it builds on in memory, and what its mission adds of them (the approved plan, the
/// earlier work it builds on and the changes asked of it). A validator is told none of it: it
/// judges the commit against the approved specs alone.
pub fn start_reading(state: std::sync::Arc<DomainState>, task: &TaskId) -> Result<(std::sync::Arc<DomainState>, String), DomainError> {
    let whole = match state.with_details_for(task)? {
        std::borrow::Cow::Owned(whole) => std::sync::Arc::new(whole),
        std::borrow::Cow::Borrowed(_) => state,
    };
    let held = whole.tasks.get(task).ok_or_else(|| DomainError::new("not_found", "task does not exist"))?;
    if held.stages.role() == Some(alondra_domain_model::ExecutionRole::Validator) {
        return Ok((whole, String::new()));
    }
    let context = format!("{}{}{}", prefixed("\n\n", approved_plan(&whole, held)), prefixed("\n\n", follow_up_context(&whole, held)), prefixed("\n\n", alondra_domain_model::asked_changes(&whole, held)));
    Ok((whole, context))
}

/// An Agent by its id or its name.
fn agent(state: &DomainState, node: &str) -> Result<AgentId, DomainError> {
    let found: Vec<&AgentId> = state.agents.values().filter(|a| a.id.0 == node || a.name == node).map(|a| &a.id).collect();
    match found.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(DomainError::new("not_found", format!("no agent is called {node}"))),
        _ => Err(DomainError::new("conflict", format!("{node} names several agents; use its id"))),
    }
}

pub use alondra_daemon_engine_model::LaunchBody;

/// Who starts a launch: the orchestrator, or Alondra itself for a task whose time has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Orchestrator,
    Auto,
    /// A launch the orchestrator or the user asked for, which waited at the gate for its turn.
    Admitted,
}

/// Launches a Claude session for a Task with the options its Request was asked for, gives it its
/// bearer through its settings file and assigns it the Task.
pub async fn launch(domain: &dyn Runtime, home: &Path, body: LaunchBody,
    choices: impl FnOnce(&RequestId) -> Option<Choices>) -> Result<Value, DomainError> {
    launch_from(domain, home, body, choices, Origin::Orchestrator).await
}

/// `launch`, for either origin. An automatic launch holds the task's launch guard already.
pub async fn launch_from(domain: &dyn Runtime, home: &Path, body: LaunchBody,
    choices: impl FnOnce(&RequestId) -> Option<Choices>, origin: Origin) -> Result<Value, DomainError> {
    let task = body.task.clone();
    let cwd = body.cwd.clone().or_else(|| domain.launch_plan(&task).map(|plan| plan.cwd));
    let launched = if matches!(origin, Origin::Orchestrator | Origin::Admitted) {
        let _launching = Launching::begin(domain, &body.task)?;
        let body = if matches!(origin, Origin::Admitted) {
            let queue = domain.store().lock_or_exit("the domain store").launch_queue()
                .map_err(|error| DomainError::new("storage_unavailable", error.to_string()))?;
            match queue.into_iter().find(|row| row.task_id == body.task) {
                Some(row) => LaunchBody::from_queue(&row.body)
                    .map_err(|error| DomainError::new("storage_unavailable", error.to_string()))?,
                None => body,
            }
        } else { body };
        launch_guarded(domain, home, body, choices, origin, None).await
    } else {
        launch_guarded(domain, home, body, choices, origin, None).await
    };
    if launched.is_err() && crate::start_failures::ended(domain, &task).unwrap_or(false) {
        return launched;
    }
    match &launched {
        Ok(_) => remember_refusal(domain, &task, None),
        Err(error) if error.code == "launch_failed" => remember_refusal(domain, &task, Some(("launch_failed", Some(&error.message)))),
        Err(_) => {}
    }
    if let (Err(error), false) = (&launched, matches!(origin, Origin::Auto))
        && matches!(error.code.as_str(), "launch_failed" | "workspace_untrusted")
        && let Some(problem) = crate::start_failures::problem_of(&*domain.ports().accounts(), &error.code, &error.message, cwd.as_deref())
        && let Err(failure) = crate::start_failures::failed(domain, &task, problem, alondra_core::now_millis())
    {
        log!("could not record that the start of {task} failed: {failure:#}");
    }
    launched
}

/// Queues a launch the orchestrator or the user asked for; the gate starts it when its turn comes.
pub fn enqueue(domain: &dyn Runtime, body: &LaunchBody, origin: &str, now: alondra_core::Millis) -> anyhow::Result<()> {
    domain.store().lock_or_exit("the domain store").enqueue_launch(body.task_id(), &body.to_queue(), origin, now)?;
    domain.gate().poke();
    Ok(())
}

/// What the Tasks list says about a task that did not start: kept until it starts.
/// The orchestrator's launch waits in the gate's queue, which starts it by itself once there is room.
fn queue_at_gate(domain: &dyn Runtime, body: &LaunchBody, task: &TaskId, title: &str) -> Result<Value, DomainError> {
    let now = alondra_core::now_millis();
    enqueue(domain, body, "orchestrator", now)
        .map_err(|error| DomainError::new("storage_unavailable", format!("could not queue the launch: {error:#}")))?;
    Ok(json!({"task": task, "queued": true, "message": format!("“{title}” is queued. {}", domain.gate().queued_text(task, now))}))
}

fn remember_refusal(domain: &dyn Runtime, task: &TaskId, refusal: Option<(&str, Option<&str>)>) {
    let recorded = domain.store().lock_or_exit("the domain store")
        .set_launch_refusal(task, refusal, alondra_core::now_millis());
    if let Err(error) = recorded {
        log!("could not record why {task} did not start: {error:?}");
    }
}

/// A launch that waits for usage: the task says so and the gate tries it again once there is some.
fn usage_refusal(domain: &dyn Runtime, task: &TaskId, exhausted: &crate::usage_pause::Exhausted) -> DomainError {
    remember_refusal(domain, task, Some(("usage_exhausted", None)));
    if exhausted.no_session {
        return DomainError::new("usage_exhausted", format!(
            "No Claude account on this Mac has a session: {task} stays as it is and starts once one is signed in"));
    }
    let why = if exhausted.by_user { "The user paused Claude work" } else { "No Claude account on this Mac has usage left" };
    DomainError::new("usage_exhausted", format!(
        "{why} until {}: {task} stays as it is and can be launched after that",
        crate::usage_pause::clock_text(exhausted.until, alondra_core::now_millis(), false)))
}

/// The right to launch a task's node, given back however the launch ends, a panic included.
pub struct Launching<'a> {
    domain: &'a dyn Runtime,
    task: String,
}

impl<'a> Launching<'a> {
    pub fn begin(domain: &'a dyn Runtime, task: &TaskId) -> Result<Self, DomainError> {
        if !domain.live().begin_launch(&task.0) {
            return Err(DomainError::new("conflict", format!("{task} is being launched already")));
        }
        Ok(Self { domain, task: task.0.clone() })
    }
}

impl Drop for Launching<'_> {
    fn drop(&mut self) {
        self.domain.live().end_launch(&self.task);
    }
}

/// The orchestrator's `launch` with replace: it answers once the launch is checked and the old
/// node is about to be stopped, because waiting for that node's turn to end can take minutes.
/// The replacement and the message that tells the orchestrator how it ended run in a task of
/// their own, which neither a dropped call nor a panic in the replacement leaves untold.
pub async fn launch_replacing(domain: Arc<dyn Runtime>, home: PathBuf,
    body: LaunchBody, choices: impl FnOnce(&RequestId) -> Option<Choices> + Send + 'static) -> Result<Value, DomainError> {
    if !body.replace {
        return launch(&*domain, &home, body, choices).await;
    }
    let task = body.task.clone();
    let work_domain = Arc::clone(&domain);
    launch_replacement_work(domain, task, move |checked| async move {
        launch_guarded(&*work_domain, &home, body, choices, Origin::Orchestrator, Some(checked)).await
    }).await
}

pub async fn launch_replacement_work<F, W>(domain: Arc<dyn Runtime>, task: TaskId, work: F) -> Result<Value, DomainError>
where F: FnOnce(Box<dyn FnOnce() + Send>) -> W + Send + 'static,
      W: std::future::Future<Output = Result<Value, DomainError>> + Send + 'static,
{
    let (checked_tx, checked) = tokio::sync::oneshot::channel();
    let worker = tokio::spawn({
        let (domain, task) = (domain.clone(), task.clone());
        async move {
            let reached = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let replacement = tokio::spawn({
                let (domain, task, reached) = (domain.clone(), task.clone(), reached.clone());
                async move {
                    let _launching = Launching::begin(&*domain, &task)?;
                    let on_checked: Box<dyn FnOnce() + Send> = Box::new(move || {
                        reached.store(true, std::sync::atomic::Ordering::SeqCst);
                        let _ = checked_tx.send(());
                    });
                    work(on_checked).await
                }
            });
            let outcome = replacement.await.unwrap_or_else(|failure| Err(DomainError::new("launch_failed", format!(
                "the replacement stopped unexpectedly ({failure}); check the task with tasks_in_progress before launching it again"))));
            if let (true, Err(error)) = (reached.load(std::sync::atomic::Ordering::SeqCst), &outcome) {
                tell_replace_failed(&*domain, &task, error);
            }
            outcome
        }
    });
    if checked.await.is_err() {
        return worker.await.unwrap_or_else(|failure| Err(DomainError::new("launch_failed", format!("the launch stopped unexpectedly: {failure}"))));
    }
    Ok(json!({"task": task, "replacing": true, "message": format!(
        "Replacing the node of “{}”: Alondra waits for its turn to end (interrupting it if it takes too long), stops it and \
         starts the new node in its folder. This can take a few minutes; tasks_in_progress shows the new node once it works on the task. If \
         the new node does not start, Alondra starts it again by itself; you are told only if the old node keeps the task.", task_title(&*domain, &task))}))
}

/// The account paid per use the user chose for the request, while it is still registered, on and
/// paid per use: its tasks run there whatever the subscriptions' margin. Otherwise Alondra picks.
fn pinned_account(home: &Path, options: &alondra_core::options::Resolved) -> Option<alondra_core::accounts::AccountId> {
    let chosen = options.account()?;
    let config = crate::accounts::config(home).ok()?;
    config
        .accounts(alondra_core::accounts::Provider::Claude)
        .into_iter()
        .find(|account| account.id == chosen && account.enabled && account.billing == alondra_core::accounts::AccountBilling::PayPerUse)
        .map(|account| account.id)
}

pub fn authorize_user_request_selection(domain: &dyn Runtime, resolved: &mut alondra_core::options::Resolved, explicit_account: bool) {
    if let Some(intent) = resolved.selection.as_mut() {
        intent.paid_account_grant = None;
        if explicit_account { intent.authorize_paid_account(&domain.read().state().accounts); }
    }
}

/// The connected providers that can serve a model named without its provider.
pub(crate) fn providers_offering(domain: &dyn Runtime, accounts: &alondra_core::accounts::AccountsConfig, model: &str) -> Vec<alondra_core::accounts::Provider> {
    alondra_core::model_selection::providers_offering(domain.read().index().model_catalogs(), accounts.connected_providers(), model)
}

/// What the orchestrator gets back when a model name without a provider cannot be placed.
pub(crate) fn ambiguous_model(model: &str, offering: &[alondra_core::accounts::Provider]) -> DomainError {
    if offering.len() < 2 {
        return DomainError::new("invalid_input", format!("Specify the provider of “{model}”: name it claude/{model} or codex/{model}"));
    }
    let names: Vec<String> = offering.iter().map(|provider| provider.as_str().to_owned()).collect();
    let qualified: Vec<String> = offering.iter().map(|provider| format!("{}/{model}", provider.as_str())).collect();
    DomainError::new("invalid_input", format!("“{model}” is offered by {}: name it {}", names.join(" and "), qualified.join(" or ")))
}

pub fn native_launch(domain: &dyn Runtime, home: &Path, task: &alondra_domain_model::Task, requested: &alondra_core::options::Resolved, file: &alondra_core::options::OptionsFile, body: &LaunchBody, prior_native: bool, reopening: bool)
    -> Result<Option<(alondra_core::options::Resolved, alondra_core::accounts::AccountKey, String)>, DomainError>
{
    use alondra_core::accounts::Provider;
    use alondra_core::model_selection::{ModelKey, ModelProfile, TaskSelection};
    if requested.selection.is_none() && task.selection.is_none() && requested.effort != alondra_core::options::AUTO {
        requested.clone().with_orchestrator_model(file, body.model.as_deref(), body.effort.as_deref())
            .map_err(|why| DomainError::new("invalid_input", why))?;
        return Ok(None);
    }
    let unstarted = !prior_native && !reopening && !task.started && task.agent_id.is_none();
    let legacy_reselection = unstarted && task.selection.is_none() && requested.selection.is_none() && !file.accounts.any_enabled(Provider::Claude)
        && (requested.account_key().is_some() || file.accounts.any_enabled(Provider::Codex));
    let modern = legacy_reselection || task.selection.is_some() || requested.selection.is_some() || body.provider.is_some()
        || body.model.as_ref().is_some_and(|model| alondra_core::model_selection::ModelKey::names_provider(model) || (unstarted && file.accounts.any_enabled(Provider::Codex)));
    if !modern { return Ok(None); }
    let mut intent = task.selection.clone().or_else(|| requested.selection.clone()).unwrap_or_else(|| TaskSelection::automatic(ModelProfile::Implementation));
    if let Some(profile) = body.profile { intent.profile = profile; }
    if intent.account.is_none() { intent.account = requested.account_key(); }
    let mut initial = intent.clone();
    if let Some(model) = body.model.as_deref() {
        let offered = if alondra_core::model_selection::ModelKey::names_provider(model) {
            ModelKey::parse_wire(model).map_err(|why| DomainError::new("invalid_input", why))?
        } else {
            let native_model = file.model_flag(model).unwrap_or_else(|| model.to_owned());
            let model = native_model.as_str();
            let offering = providers_offering(domain, &file.accounts, model);
            let provider = body.provider.or_else(|| intent.requested.as_ref().map(|model| model.provider))
                .or_else(|| intent.effective.as_ref().map(|model| model.model.provider))
                .or_else(|| legacy_reselection.then_some(Provider::Claude))
                .or_else(|| (offering.len() == 1).then(|| offering[0]))
                .or_else(|| (file.accounts.connected_providers().len() == 1).then(|| file.accounts.connected_providers()[0]))
                .ok_or_else(|| ambiguous_model(model, &offering))?;
            ModelKey { provider, model: model.into() }
        };
        if body.provider.is_some_and(|provider| provider != offered.provider) { return Err(DomainError::new("invalid_input", "The model belongs to another provider")); }
        if intent.requested.as_ref().is_some_and(|requested| requested != &offered) {
            return Err(DomainError::new("model_is_binding", "The user selected the initial model; a launch cannot replace it before a permitted transition"));
        }
        initial.requested = Some(offered);
    } else if prior_native && initial.requested.is_none() {
        initial.requested = intent.effective.as_ref().map(|effective| effective.model.clone());
        initial.requested_reasoning_effort = intent.effective.as_ref().and_then(|effective| effective.reasoning_effort.clone());
    }
    if let Some(effort) = &body.effort {
        if intent.requested_reasoning_effort.as_ref().is_some_and(|requested| requested != effort) { return Err(DomainError::new("model_is_binding", "The requested reasoning effort is binding")); }
        initial.requested_reasoning_effort = Some(effort.clone());
    }
    let account_enabled = |key: &alondra_core::accounts::AccountKey| file.accounts.accounts(key.provider).iter().any(|account| account.id == key.account && account.enabled);
    let reselecting = unstarted && (intent.account.as_ref().is_some_and(|key| !account_enabled(key))
        || initial.requested.as_ref().is_some_and(|model| !file.accounts.any_enabled(model.provider))
        || initial.effective.as_ref().is_some_and(|model| !file.accounts.any_enabled(model.model.provider))
        || body.provider.is_some_and(|provider| !file.accounts.any_enabled(provider)));
    if unstarted {
        for selection in [&mut intent, &mut initial] {
            if selection.account.as_ref().is_some_and(|key| !account_enabled(key)) {
                selection.account = None;
                selection.paid_account_grant = None;
            }
            if selection.requested.as_ref().is_some_and(|model| !file.accounts.any_enabled(model.provider)) {
                selection.requested = None;
                selection.requested_reasoning_effort = None;
                selection.allow_model_substitution = true;
            }
            if selection.effective.as_ref().is_some_and(|model| !file.accounts.any_enabled(model.model.provider)) {
                selection.effective = None;
                selection.allow_model_substitution = true;
            }
        }
    }
    if initial.requested.is_none() && initial.requested_reasoning_effort.is_some() { return Err(DomainError::new("invalid_input", "Choose a model before its native reasoning effort")); }
    let active = (!reopening && (prior_native || task.selection.as_ref().and_then(|selection| selection.effective.as_ref()).is_some())).then(||task.account_key());
    let denied_tools = domain.schedule_request_tools(&task.request_id).map_err(|why| DomainError::new("storage_unavailable", why.to_string()))?.unwrap_or_default();
    validate_native_requirements(Some(&initial), &denied_tools)?;
    let family = initial.requested.as_ref().filter(|model| model.provider == Provider::Claude)
        .map(|model| alondra_core::model_label::model_family(&model.model));
    let automatic = unstarted && intent.requested.is_none() && intent.account.is_none() && requested.effort == alondra_core::options::AUTO;
    let provisional = automatic && family.as_deref() == Some("sonnet")
        && !body.tags.as_ref().is_some_and(|tags| tags.severe() || tags.risks.contains(&alondra_core::task_tags::TaskRisk::UnclearSpec));
    let select = |selection: &TaskSelection, provider| crate::accounts::select_for_node_with_tools(domain, home, selection,
        active.as_ref(), provider, &denied_tools, alondra_core::now_millis());
    let codex = || { let mut codex = initial.clone(); codex.requested = None; codex.requested_reasoning_effort = None; codex.effective = None; codex };
    let mut unavailable = None;
    let mut decision = if provisional {
        match select(&codex(), Some(Provider::Codex)) {
            Ok(mut decision) => { decision.reason = format!("Provisional Sonnet-level routing to Codex. {}", decision.reason); Ok(decision) }
            Err(error) if matches!(error.code.as_str(), "account_unavailable" | "model_unavailable") => {
                select(&initial, Some(Provider::Claude)).map(|mut decision| {
                    unavailable = Some(Provider::Codex);
                    decision.reason = format!("Codex cannot serve this Sonnet-level task: {}. {}", error.message, decision.reason); decision
                })
            }
            Err(error) => Err(error),
        }
    } else if automatic && matches!(family.as_deref(), Some("opus" | "fable")) {
        match select(&initial, Some(Provider::Claude)) {
            Err(claude) if claude.code == "account_unavailable" => select(&codex(), Some(Provider::Codex))
                .map(|mut decision| {
                    unavailable = Some(Provider::Claude);
                    decision.reason = format!("No Claude account has margin for this {}-level task: {}. {}", family.as_deref().unwrap_or_default(), claude.message, decision.reason); decision
                })
                .map_err(|_| claude),
            result => result,
        }
    } else {
        let provider = if automatic && family.as_deref() == Some("sonnet") { Some(Provider::Claude) }
            else if unstarted { None }
            else { body.provider.filter(|provider| denied_tools.is_empty() && file.accounts.any_enabled(*provider)) };
        if initial.requested.is_none() && unstarted && let Some(preferred) = body.provider {
            match select(&initial, Some(preferred)) {
                Err(error) if matches!(error.code.as_str(), "account_unavailable" | "model_unavailable") => select(&initial, provider),
                result => result,
            }
        } else { select(&initial, provider) }
    }
        .map_err(|error| if reselecting && error.code == "model_unavailable" { DomainError::new("account_unavailable", error.message) } else { error })?;
    if !decision.rejected_candidates.is_empty() {
        decision.reason.push_str(&format!(" Rejected alternatives: {}", decision.rejected_candidates.join("; ")));
    }
    if !reopening && !unstarted && let Some(current) = task.selection.as_ref().and_then(|selection| selection.effective.as_ref())
        && (task.account_key() != decision.account || current.model != decision.selection.model || current.reasoning_effort != decision.selection.reasoning_effort)
    { return Err(DomainError::new("selection_transition_required", "Continue this task through its durable model or account transition so its retained history is carried safely")); }
    if reselecting { intent.account = Some(decision.account.clone()); }
    intent.effective = Some(decision.selection.clone());
    intent.reason = Some(decision.reason.clone());
    intent.unavailable_provider = unavailable;
    let read = domain.read();
    let snapshot = read.state();
    decision.reason.push_str(&format!(" Quota: {}", alondra_view_model::accounts::decision_quota_summary(&snapshot.accounts, &snapshot.account_usage, Some(alondra_core::now_millis()), alondra_view_model::Lang::En)));
    drop(read);
    let mut resolved = requested.clone();
    resolved.flags.model = (decision.account.provider == Provider::Claude).then(|| decision.selection.model.model.clone());
    resolved.flags.effort = decision.selection.reasoning_effort.clone();
    resolved.selection = Some(intent);
    Ok(Some((resolved, decision.account, decision.reason)))
}

fn task_title(domain: &dyn Runtime, task: &TaskId) -> String {
    domain.state().tasks.get(task).map(|task| task.title.clone()).unwrap_or_else(|| task.0.clone())
}

/// Only a replacement that did not finish is told: one that did shows in tasks_in_progress and the
/// task, and one that left the task without a node is followed by the node Alondra starts by itself.
fn tell_replace_failed(domain: &dyn Runtime, task: &TaskId, error: &DomainError) {
    if domain.state().tasks.get(task).and_then(|task| task.released.as_ref()).is_some_and(|node| node.relaunch == crate::live::Relaunch::ByItself) {
        log!("the replacement of {task}'s node did not finish ({}); Alondra starts a new node by itself", error.message);
        return;
    }
    let title = task_title(domain, task);
    let text = format!("The replacement of the node of “{title}” ({task}) did not finish: {}", error.message);
    if let Err(error) = domain.tell_orchestrator(&format!("replaced-{task}-{}", alondra_foundation::random_hex(4)), None, text) {
        log!("could not tell the orchestrator how the replacement of {task}'s node ended: {error:?}");
    }
}

/// A start that failed after the worktree was made, of a task that never started: the worktree
/// goes unless it holds work of its own, and comes back when the task is admitted again.
async fn release_unstarted(domain: &dyn Runtime, task: &alondra_domain_model::TaskId) {
    if domain.state().tasks.get(task).is_none_or(|own| own.started) {
        return;
    }
    match alondra_engine_ports::task_worktrees::of(domain.ports()).release_idle(domain, task).await {
        Ok((0, _)) => {}
        Ok((_, bytes)) => log!("the start of {task} failed: its worktree went until it starts, freeing {}",
            alondra_core::machine_incident::bytes_text(bytes, alondra_view_model::Lang::En)),
        Err(error) => log!("the start of {task} failed and its worktree could not be released: {error:#}"),
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn launch_guarded(domain: &dyn Runtime, home: &Path, body: LaunchBody,
    choices: impl FnOnce(&RequestId) -> Option<Choices>, origin: Origin,
    checked: Option<Box<dyn FnOnce() + Send>>) -> Result<Value, DomainError> {
    let conflict = |message: String| DomainError::new("conflict", message);
    let (current, context) = start_reading(state(domain)?, &body.task)?;
    let task = current.tasks.get(&body.task).ok_or_else(|| DomainError::new("not_found", "task does not exist"))?;
    if let Some(handover) = task.stages.handover.as_ref().filter(|handover| task.stages.role() != Some(handover.to)) {
        return Err(DomainError::new("stage_handover", format!("{} passes to a new agent as its {}: Alondra starts that agent itself", task.id, handover.to.as_str())));
    }
    if domain.hosts().moving(&task.id) {
        return Err(DomainError::new("task_moving", format!("{} is moving to another account: Alondra starts its next node there itself", task.id)));
    }
    let reopening = current.pending_reopening(&task.id).map(str::to_owned);
    let prior_native = reopening.is_none() && (task.started || current.lifecycle_journal.get(&task.id).is_some_and(|records|records.iter()
        .any(|record|matches!(record,alondra_domain_model::LifecycleRecord::Admitted{execution:Some(_),..}|alondra_domain_model::LifecycleRecord::ResourceAvailable))));
    let assigned_before = task.agent_id.clone();
    let replaced = match (&assigned_before, body.replace) {
        (Some(old), true) => Some(old.clone()),
        (None, true) => return Err(DomainError::new("invalid_input", format!("{} has no node to replace: launch it without replace", body.task))),
        (_, false) => None,
    };
    let mut body = body;
    let mut inherited = None;
    if let Some(old) = &replaced {
        inherited = owned_worktree(domain, &old.0).filter(|dir| body.cwd.as_ref().is_none_or(|cwd| cwd == dir));
        body.cwd = body.cwd.or_else(|| node_folder(domain, &old.0));
        body.name = body.name.or_else(|| current.agents.get(old).map(|agent| agent.name.clone()));
    }
    if prior_native && body.cwd.is_none() {
        body.cwd = domain.task_worktree(&task.id).map_err(|error| DomainError::new("storage_unavailable", error.to_string()))?;
    }
    let plan = domain.stored_launch_plan(&task.id).map_err(|_| DomainError::new("storage_unavailable", "domain state unavailable"))?;
    if prior_native && body.model.is_none() && body.relaunch_model.is_none()
        && let Some(effective) = task.selection.as_ref().and_then(|selection| selection.effective.as_ref())
    {
        body.relaunch_model = Some(effective.model.wire_id());
        body.effort = body.effort.or_else(|| effective.reasoning_effort.clone());
    }
    let body = body.with_plan(plan.as_ref());
    if let Some(Err(why)) = body.tags.as_ref().map(alondra_core::task_tags::TaskTags::validate) {
        return Err(DomainError::new("invalid_input", why));
    }
    let (Some(name), Some(mut cwd)) = (body.name.clone(), body.cwd.clone()) else {
        return Err(DomainError::new("invalid_input", "name and cwd are required: this task has no stored launch plan"));
    };
    if task.over() {
        return Err(conflict(format!("{} is closed; reopen it first", body.task)));
    }
    if let Some(why) = crate::plan_reviews::held(&current, &task.id) {
        return Err(DomainError::new("plan_review_pending", why));
    }
    let waited = current.awaited_before_start(&task.id);
    if !waited.is_empty() {
        return Err(DomainError::new("dependency_not_done", format!(
            "“{}” waits for {} before it starts: Alondra starts it by itself once they land. To start it without them, change its dependencies with set_dependencies",
            task.title, waited.join(", "))));
    }
    if origin != Origin::Admitted && domain.gate().held_by_user(&task.id) {
        return Err(conflict(format!("The user paused “{}” in the queue: only the user resumes it", task.title)));
    }
    if replaced.is_none() && task.agent_id.as_ref().and_then(|id| current.agents.get(id)).is_some_and(|a| a.phase.live()) {
        return Err(conflict(format!("{} already has a connected agent; send it what to do", body.task)));
    }
    let choices = choices(&task.request_id);
    let file = crate::options::options_at(home).map_err(|error| DomainError::new("invalid_input", format!("options.toml: {error}")))?;
    let requested = match &choices {
        Some(choices) => choices.options.clone(),
        None => {
            let project = reopening.as_ref().and_then(|_| plan.as_ref().and_then(|plan| plan.project.clone()))
                .or_else(|| crate::options::project_of(&file, Path::new(&cwd)));
            file.orchestrator_defaults(project.as_deref(), None)
        }
    };
    let pinned = task.selection.as_ref().and_then(|selection| selection.account.clone()).or_else(|| requested.account_key());
    if prior_native && (pinned.is_some_and(|account|account!=task.account_key()) || body.provider.is_some_and(|provider|provider!=task.provider)) {
        return Err(DomainError::new("active_account_immutable","Choose account and provider when creating a node. The existing native session keeps its original account"));
    }
    let mut native = native_launch(domain, home, task, &requested, &file, &body, prior_native, reopening.is_some())
        .map_err(|error| match domain.live().usage_pause.current() {
            Some(exhausted) if error.code == "account_unavailable" => usage_refusal(domain, &task.id, &exhausted),
            _ => error,
        })?;
    if let Some((resolved, account, _)) = &mut native
        && !prior_native && reopening.is_none() && !task.started && task.agent_id.is_none()
        && let (Some(original), Some(selected)) = (&task.selection, &resolved.selection)
        && (original.account != selected.account || original.requested != selected.requested || original.allow_model_substitution != selected.allow_model_substitution)
    {
        let expected_selection = current.task_selection_stamp(&task.id).ok_or_else(|| conflict("The task's selection is unavailable".into()))?;
        domain.execute_system_command(alondra_domain_model::Command::MoveTask {
            task_id: task.id.clone(), expected_selection, account: account.clone(),
        }).map_err(|error| match error {
            crate::domain_store::StoreError::Domain(error) => error,
            error => DomainError::new("storage_unavailable", error.to_string()),
        })?;
        let moved = state(domain)?;
        let mut selection = moved.tasks[&task.id].selection.clone().expect("a move records its selection");
        selection.effective = selected.effective.clone();
        selection.reason = selected.reason.clone();
        selection.unavailable_provider = selected.unavailable_provider;
        resolved.selection = Some(selection);
    }
    let provider = native.as_ref().map_or(alondra_core::accounts::Provider::Claude, |(_, account, _)| account.provider);
    let pinned = choices.as_ref().and_then(|choices| pinned_account(home, &choices.options));
    let account = match (&native, &pinned) {
        (Some((_, key, _)), _) => Some(key.account.clone()),
        (None, Some(pinned)) => Some(pinned.clone()),
        (None, None) if prior_native => Some(task.account_key().account),
        (None, None) => crate::accounts::choose_for_launch(domain, home, alondra_core::now_millis()),
    };
    if prior_native && alondra_core::accounts::AccountKey::new(provider,account.clone().unwrap_or_else(alondra_core::accounts::AccountId::default_account)) != task.account_key() {
        return Err(DomainError::new("active_account_immutable","Choose account and provider when creating a node. The existing native session keeps its original account"));
    }
    if let Some(exhausted) = domain.live().usage_pause.current().filter(|exhausted| exhausted.by_user || (native.is_none() && pinned.is_none())) {
        return Err(usage_refusal(domain, &task.id, &exhausted));
    }
    let projects_root = crate::options::options_at(home).ok().map(|file| file.projects_root(&crate::options::user_home()));
    let account = account.unwrap_or_else(alondra_core::accounts::AccountId::default_account);
    let key = alondra_core::accounts::AccountKey::new(provider, account.clone());
    if !prior_native { crate::accounts::log_choice(domain, &format!("node for {}", task.id), &key, alondra_core::now_millis()); }
    let Some(plugin) = domain.ports().plugins().node(home) else {
        return Err(DomainError::new("unavailable", "Alondra's plugin was not found: run `alondra doctor --fix`"));
    };
    let request = current.requests.get(&task.request_id);
    let chosen = task.selection.clone().or_else(|| requested.selection.clone())
        .unwrap_or_else(|| alondra_core::model_selection::TaskSelection::automatic(alondra_core::model_selection::ModelProfile::Implementation));
    let auto = requested.effort == alondra_core::options::AUTO;
    let model = body.model.as_deref().or(body.relaunch_model.as_deref().filter(|_| auto));
    let resolved = match &native {
        Some((resolved, _, _)) => resolved.clone(),
        None => requested.with_orchestrator_model(&file, model, body.effort.as_deref()).map_err(|reason| DomainError::new("invalid_input", reason))?,
    };
    let reason = match (given(body.reason.as_deref()), native.as_ref().map(|(_, _, reason)| reason)) {
        (Some(intent), Some(actual)) => Some(format!("{intent}. {actual}")),
        (Some(intent), None) => Some(intent),
        (None, actual) => actual.cloned(),
    };
    if native.is_none() && auto && body.relaunch_model.is_none() && reason.is_none() {
        return Err(DomainError::new("invalid_input", "effort is auto for this request: pass reason, one short line on what the task is and why this model fits it"));
    }
    if origin == Origin::Orchestrator && replaced.is_none() {
        use alondra_engine_ports::admission::{Key, Waiting};
        let now = alondra_core::now_millis();
        let key = Key::Task(task.id.clone());
        let waiting = Waiting { key: key.clone(), priority: task.priority, resuming: false, since: now };
        if domain.gate().ask(waiting, now).is_err() {
            domain.gate().forget(&key);
            return queue_at_gate(domain, &body, &task.id, &task.title);
        }
    }
    let known = if reopening.is_some() {
        domain.hosts().original_directory(&task.id)
            .map_err(|error| DomainError::new("storage_unavailable", error.to_string()))?
            .or(domain.task_worktree(&task.id).map_err(plan_storage)?)
    } else { domain.task_worktree(&task.id).map_err(plan_storage)? }.map(PathBuf::from);
    let recorded = match &known {
        Some(path) => domain.store().lock_or_exit("the domain store").worktree_storage(&path.to_string_lossy()).map_err(plan_storage)?,
        None => None,
    };
    let configured_root = recorded.map(|record| record.root).or_else(|| file.worktrees_root.clone());
    let adopted = alondra_engine_ports::worktrees::root_for(&*domain.ports().worktrees(), home, configured_root).await;
    let worktrees_root = adopted.as_ref().ok().cloned().flatten();
    let slug = alondra_engine_ports::worktrees::slug(&task.id.0);
    let pr_head = current.pull_requests.values().filter(|pr| pr.task_id == task.id).map(|pr| pr.head.as_str()).last();
    if let Err(error) = alondra_engine_ports::task_worktrees::of(domain.ports()).restore_idle(domain, &task.id).await {
        log!("could not make the released worktree of {} again: {error:#}", task.id);
    }
    let retained = match &known {
        Some(known) => alondra_engine_ports::task_worktrees::of(domain.ports()).ready(domain, &known.to_string_lossy()).await.map_err(|why| alondra_engine_ports::worktrees::LaunchError::Storage(why.to_string())),
        None => Ok(()),
    };
    let storage = match retained.and_then(|()| adopted.map(drop)) { Ok(()) if worktrees_root.is_none() => Ok(PathBuf::from(&cwd)), Ok(()) => domain.ports().worktrees().storage_for(Path::new(&cwd), &slug, known.as_deref(), pr_head, worktrees_root.as_ref()).await, Err(why) => Err(why) };
    let storage = match storage {
        Ok(storage) => storage,
        Err(alondra_engine_ports::worktrees::LaunchError::Workspace(why) | alondra_engine_ports::worktrees::LaunchError::Remote(why)) => {
            return Err(DomainError::new("main_checkout", format!("{why}. {} stays as it is and was not launched", task.id)));
        }
        Err(alondra_engine_ports::worktrees::LaunchError::Storage(why)) => {
            domain.gate().not_started(&alondra_engine_ports::admission::Key::Task(task.id.clone()));
            remember_refusal(domain, &task.id, Some(("worktrees_unavailable", None)));
            if origin == Origin::Orchestrator && replaced.is_none() {
                return queue_at_gate(domain, &body, &task.id, &task.title);
            }
            return Err(DomainError::new("worktrees_unavailable", why));
        }
    };
    if reopening.is_none() && !Path::new(&cwd).is_dir() {
        return Err(DomainError::new("invalid_input", format!("directory {cwd} does not exist")));
    }
    if let Some(why) = domain.gate().refuse_launch(&storage) {
        domain.gate().not_started(&alondra_engine_ports::admission::Key::Task(task.id.clone()));
        if origin == Origin::Orchestrator && replaced.is_none() {
            return queue_at_gate(domain, &body, &task.id, &task.title);
        }
        remember_refusal(domain, &task.id, Some(("disk_low", None)));
        return Err(DomainError::new("disk_low", format!("{why}. {} stays as it is and can be launched after that", body.task)));
    }
    if prior_native {
        let (_, runtime) = domain.sdk().ok_or_else(|| DomainError::new("unavailable", crate::sdk_backend::NO_HOST))?;
        let original_directory = known.clone().unwrap_or_else(|| PathBuf::from(&cwd));
        runtime.hosts().require_recoverable_session(&task.id, provider, &account, original_directory.to_string_lossy().as_ref())
            .map_err(|error| DomainError::new("native_session_required", error.to_string()))?;
        if !domain.ports().worktrees().recovery_directory_matches(Path::new(&cwd), &original_directory).await {
            return Err(DomainError::new("native_session_required", "Recover this node in its original native directory. Create another node to choose a different workspace"));
        }
        cwd = original_directory.to_string_lossy().into_owned();
    }
    let profile = alondra_core::accounts::provider_folder(home, &key);
    if let Some(repository) = (provider == alondra_core::accounts::Provider::Claude).then(|| domain.ports().accounts().ensure_trusted(profile.as_deref(), Path::new(&cwd), projects_root.as_deref())).flatten() {
        remember_refusal(domain, &task.id, Some(("workspace_untrusted", Some(&repository.to_string_lossy()))));
        return Err(DomainError::new("workspace_untrusted", crate::claude_trust::instructions(&repository)));
    }
    let isolation = if reopening.is_some() {
        domain.ports().worktrees().reopen(Path::new(&cwd), &slug, known.as_deref().unwrap_or_else(|| Path::new(&cwd)), pr_head, worktrees_root.as_ref()).await
    } else {
        domain.ports().worktrees().isolate(Path::new(&cwd), &slug, known.as_deref(), pr_head, worktrees_root.as_ref()).await.map(|workplace| (workplace, false))
    };
    let (workplace, recover_directory) = match isolation {
        Ok(workplace) => workplace,
        Err(alondra_engine_ports::worktrees::LaunchError::Storage(why)) => {
            domain.gate().not_started(&alondra_engine_ports::admission::Key::Task(task.id.clone()));
            remember_refusal(domain, &task.id, Some(("worktrees_unavailable", None)));
            return Err(DomainError::new("worktrees_unavailable", why));
        }
        Err(why) => {
            if let Some(known) = &known
                && let Err(unavailable) = alondra_engine_ports::task_worktrees::of(domain.ports()).ready(domain, &known.to_string_lossy()).await {
                domain.gate().not_started(&alondra_engine_ports::admission::Key::Task(task.id.clone()));
                remember_refusal(domain, &task.id, Some(("worktrees_unavailable", None)));
                return Err(DomainError::new("worktrees_unavailable", unavailable.to_string()));
            }
            return Err(DomainError::new("main_checkout", format!("{why}. {} stays as it is and was not launched", task.id)));
        }
    };

    let reopening = reopening.map(|input| {
        domain.sdk().ok_or_else(|| DomainError::new("unavailable", crate::sdk_backend::NO_HOST))?;
        domain.hosts().prepare_reopening(&task.id, provider, &account, workplace.dir(), input, recover_directory)
            .map_err(|error| DomainError::new("native_session_required", error.to_string()))
    }).transpose()?;
    if prior_native {
        let (_, runtime) = domain.sdk().ok_or_else(|| DomainError::new("unavailable", crate::sdk_backend::NO_HOST))?;
        runtime.hosts().require_recoverable_session(&task.id, provider, &account, workplace.dir().to_string_lossy().as_ref())
            .map_err(|error| DomainError::new("native_session_required", error.to_string()))?;
    }
    own_worktree(domain, &task.id, &workplace).await?;
    let cwd = workplace.dir().to_string_lossy().into_owned();
    let mission = body.prompt.clone().unwrap_or_else(|| {
        if task.stages.role() == Some(alondra_domain_model::ExecutionRole::Validator) {
            return alondra_domain_model::stage_input(alondra_domain_model::ExecutionRole::Validator);
        }
        let body = request.filter(|r| !current.request_plans.contains_key(&r.id)).map(|r| r.body.as_str()).unwrap_or_default();
        let mut text = format!("{}\n\n{body}", task.title);
        if let Some(choices) = &choices {
            if let Some(issue) = choices.issue_text.as_deref() {
                text.push_str(&format!("\n\n{issue}"));
            }
            for attachment in &choices.attachments {
                text.push_str(&format!("\n\nAttached {}: {}", attachment.name, home.join(&attachment.content_reference).display()));
            }
        }
        text
    });
    let mission = format!("{mission}{context}");
    let mission = match (&workplace, &replaced) {
        (Workplace::Made(dir), _) => format!("{mission}\n\n{}", made_for(domain, dir).await),
        (Workplace::Reused(_), _) | (_, Some(_)) => format!("{mission}\n\n{}", continuing_in(domain, Path::new(&cwd)).await),
        (Workplace::Given(_), None) => mission,
    };
    let first_run = !prior_native && reopening.is_none() && task.stages.runs.is_empty();
    let staged = body.stages.as_ref().is_some_and(|choice| choice.staged) && first_run;
    let mission = if staged {
        format!("{mission}\n\n{}", alondra_engine_kernel_api::launches::AUTHOR_MISSION)
    } else {
        let settings = std::fs::read(Path::new(&cwd).join(alondra_domain_model::specs::SETTINGS_PATH)).ok();
        let chose_stages = body.stages.as_ref().is_some_and(|choice| choice.staged) || task.stages.staged;
        alondra_domain_model::unstaged_mission(&mission, chose_stages, first_run, settings.as_deref())
    };
    let prompt = crate::domain_orchestrator_tools::producer_prompt(&mission, crate::domain_orchestrator_tools::MissionAuthor::Orchestrator, &resolved, &task.id, body.approach.unwrap_or_default());
    if domain.sdk().is_none() {
        release_unstarted(domain, &task.id).await;
        return Err(DomainError::new("unavailable", crate::sdk_backend::NO_HOST));
    }
    if let Some(checked) = checked {
        checked();
    }
    {
        if let Some(old) = &replaced {
            if alondra_engine_ports::hosts::runs_through_sdk(&current, old) {
                crate::blocking_work::blocking(|| {
                    domain.hosts().stop(old)?;
                    domain.hosts().end_unowned_host(task.id.clone())
                })
                .map_err(|alondra_daemon_engine_model::Failed { why, .. }| conflict(format!("the node of {} could not be stopped to replace it: {why}", task.id)))?;
            }
            crate::node_exit::take_out(domain, &old.0, "node replaced by the orchestrator", Some(cwd.clone()), crate::live::Relaunch::ByItself)
                .map_err(|error| DomainError::new("storage_unavailable", format!(
                    "Alondra could not free {} from the node it replaces: {error:#}", task.id)))?;
        }
        let selected = resolved.selection.as_ref().and_then(|selection| selection.effective.as_ref());
        let options = alondra_daemon_engine_model::LaunchOptions {
            provider,
            selection: resolved.selection.clone(),
            model: selected.map(|selection| selection.model.model.clone()).or_else(|| resolved.flags.model.clone()),
            effort: selected.and_then(|selection| selection.reasoning_effort.clone()).or_else(|| resolved.flags.effort.clone()),
            disallowed_tools: domain.schedule_request_tools(&task.request_id).ok().flatten().unwrap_or_default(),
        };
        if first_run && let Some(choice) = &body.stages {
            record_stages(domain, &task.id, choice, &chosen)?;
        }
        let name = body.title.clone().unwrap_or(name);
        let launched = domain.hosts().launch(crate::hosts::Launch { task: task.id.clone(), name, directory: cwd.clone(), prompt, plugin, options,
            model: resolved.launch_model(), account }, reopening)
            .await;
        if launched.is_err() {
            release_unstarted(domain, &task.id).await;
        }
        let launched = launched
            .map_err(|error| match &replaced {
                Some(_) => DomainError { message: format!("{} The node it replaced was stopped, so Alondra starts a new node for “{}” ({}) by itself.",
                    error.message, task.title, task.id), ..error },
                None => error,
            })?;
        record_worktree(domain, launched["agent_id"].as_str(), &workplace, replaced.as_ref().zip(inherited.as_ref()));
        if origin == Origin::Auto {
            let _ = domain.store().lock_or_exit("the domain store")
                .set_auto_launch(&task.id, crate::domain_store::AutoLaunchState::Launched, None, None, alondra_core::now_millis());
        }
        record(domain, Decision {
            task_id: task.id.0.clone(), request_id: task.request_id.0.clone(),
            agent_id: launched["agent_id"].as_str().map(str::to_owned), at: alondra_core::now_millis(),
            kind: if body.relaunch_model.is_some() { DecisionKind::Relaunch } else { DecisionKind::Launch },
            model: selected.map(|selection| selection.model.wire_id()).or_else(|| resolved.flags.model.as_deref().map(alondra_core::model_label::model_family)),
            effort: selected.and_then(|selection| selection.reasoning_effort.clone()).or_else(|| resolved.flags.effort.clone()),
            approach: Some(body.approach.unwrap_or_default()),
            chosen_by: resolved.launch_model().map_or_else(|| chooser(auto), |launched| launched.chosen_by),
            reason, title: task.title.clone(), provider: Some(provider), tags: body.tags.clone(),
        });
        crate::usage_pause::raise_over_pace_card(domain, alondra_core::now_millis());
        Ok(launched)
    }
}

/// Records, before the first node of `task` starts, whether it goes in stages: each role of a
/// staged task starts from what the user chose for it, `chosen`, with the profile of its role.
pub fn record_stages(domain: &dyn Runtime, task: &TaskId, choice: &alondra_domain_model::StageChoice, chosen: &alondra_core::model_selection::TaskSelection) -> Result<(), DomainError> {
    let selections = if choice.staged { alondra_domain_model::TaskStages::role_selections(chosen) } else { Default::default() };
    domain.execute_system_command(alondra_domain_model::Command::RecordTaskStages {
        task_id: task.clone(), staged: choice.staged, reason: choice.reason.clone(), selections,
    }).map_err(|error| match error {
        crate::domain_store::StoreError::Domain(error) => error,
        error => DomainError::new("storage_unavailable", error.to_string()),
    })
}

/// The node took over the worktree Alondra chose for the task, or the one of the node it replaced.
fn record_worktree(domain: &dyn Runtime, agent: Option<&str>, workplace: &Workplace, inherited: Option<(&AgentId, &String)>) {
    let owned = match inherited {
        Some((old, dir)) => Some((dir.clone(), old.0.clone())),
        None => domain.ports().worktrees().chosen(workplace).map(|dir| (dir.to_string_lossy().into_owned(), "alondra".to_owned())),
    };
    if let (Some(agent), Some((dir, from))) = (agent, owned)
        && let Err(error) = domain.set_inherited_worktree(agent, &dir, &from)
    {
        log!("could not record that {agent} took over {dir}: {error:#}");
    }
}

/// What the node that takes over a worktree is told about where it works.
async fn continuing_in(domain: &dyn Runtime, dir: &Path) -> String {
    match domain.ports().worktrees().branch_in(dir).await {
        Some(branch) => format!("You continue in {}, branch {branch}: its files are the earlier node's work. Do not create another worktree and do not use EnterWorktree.", dir.display()),
        None => format!("You continue in {}: its files are the earlier node's work. Do not create another worktree and do not use EnterWorktree.", dir.display()),
    }
}

/// What the node Alondra made a worktree for is told about where it works.
async fn made_for(domain: &dyn Runtime, dir: &Path) -> String {
    let branch = domain.ports().worktrees().branch_in(dir).await.map(|branch| format!(", branch {branch}")).unwrap_or_default();
    format!("You work in {}{branch}, the worktree Alondra made for this task. Do not create another worktree and do not use EnterWorktree.", dir.display())
}

/// The worktree Alondra may delete with the node: the one Claude Code made for it, or the one it
/// inherited from the node it replaced. Never a folder it was only launched in.
pub fn owned_worktree(domain: &dyn Runtime, session: &str) -> Option<String> {
    match domain.ports().worktrees().origin(session) {
        Some(alondra_engine_ports::worktrees::WorktreeOrigin::Made(dir)) => dir.to_str().map(str::to_owned),
        _ => domain.inherited_worktree(session).ok().flatten(),
    }
}

/// Where a node works: the worktree Claude Code made for it, else the folder it started in.
fn node_folder(domain: &dyn Runtime, session: &str) -> Option<String> {
    domain.ports().worktrees().worktree_of(session).and_then(|dir| dir.to_str().map(str::to_owned))
        .or_else(|| crate::reports(domain).session(domain, session).and_then(|reported| reported.cwd))
}

/// A new node for a task whose node closed, launched with the task's mission in the folder the
/// closed node worked in, else the project its request was asked for.
pub async fn relaunch(domain: &dyn Runtime, home: &Path, task_id: &TaskId) -> Result<Value, DomainError> {
    relaunch_from(domain, home, task_id, Origin::Orchestrator).await
}

/// `relaunch`, for either origin. An automatic relaunch holds the task's launch guard already.
pub async fn relaunch_from(domain: &dyn Runtime, home: &Path, task_id: &TaskId, origin: Origin) -> Result<Value, DomainError> {
    let current = state(domain)?;
    let waiting = current.tasks.get(task_id)
        .filter(|task| task.state == alondra_domain_model::TaskState::NotStarted && task.agent_id.is_none() && !task.archived);
    let Some(task) = waiting else {
        return Err(DomainError::new("conflict", "This task is not waiting for a relaunch"));
    };
    let closed = match &task.released {
        Some(node) => node.clone(),
        None if domain.store().lock_or_exit("the domain store").task_was_launched(task_id).map_err(plan_storage)? => crate::live::ClosedNode { name: format!("node/{}", task_id.0), cwd: None, relaunch: crate::live::Relaunch::AskUser },
        None => return Err(DomainError::new("conflict", "This task is not waiting for a relaunch")),
    };
    let asked = request_choices(domain, &task.request_id).ok().flatten();
    let root = crate::options::options_at(home).ok().map(|file| file.projects_root(&crate::options::user_home()));
    let project_dir = asked.as_ref().and_then(|choices| choices.project.as_ref()).zip(root.as_ref()).map(|(project, root)| root.join(project));
    let original = domain.task_worktree(task_id).map_err(|error| DomainError::new("storage_unavailable", error.to_string()))?;
    let cwd = original.map(PathBuf::from).filter(|dir| dir.is_dir())
        .or(closed.cwd.map(PathBuf::from).filter(|dir| dir.is_dir()))
        .or(project_dir.filter(|dir| dir.is_dir()))
        .or(root)
        .and_then(|dir| dir.to_str().map(str::to_owned))
        .ok_or_else(|| DomainError::new("invalid_input", "no folder to launch the node in"))?;
    let mut body: LaunchBody = serde_json::from_value(json!({"name": closed.name, "cwd": cwd, "task": task_id}))
        .map_err(|error| DomainError::new("invalid_input", error.to_string()))?;
    body.relaunch_model = Some(task.model.as_ref().map_or(DEFAULT_MODEL, |m| m.model.as_str()).to_owned());
    launch_from(domain, home, body, |request| request_choices(domain, request).ok().flatten(), origin).await
}

const FOLLOW_UP_LIMIT: usize = 12_000;

fn prefixed(prefix: &str, text: String) -> String {
    if text.is_empty() { text } else { format!("{prefix}{text}") }
}

pub fn clipped(text: &str, limit: usize, mark: &str) -> alondra_domain_model::Clipped {
    if text.chars().count() <= limit {
        return alondra_domain_model::Clipped { text: text.to_owned(), shortened: false };
    }
    alondra_domain_model::Clipped { text: format!("{}{mark}", text.chars().take(limit).collect::<String>()), shortened: true }
}

/// What a task that builds on others starts from: each earlier task's final result and its pull
/// request, so its node does not need to be told by hand.
pub fn follow_up_context(state: &DomainState, task: &alondra_domain_model::Task) -> String {
    let mut sources: std::collections::BTreeSet<&TaskId> = task.dependencies.iter().chain(&task.delivered_dependencies).collect();
    if let Some(stack) = &task.stack {
        sources.insert(&stack.upstream_task);
    }
    let entries: Vec<String> = sources.into_iter().filter_map(|id| state.tasks.get(id)).map(|earlier| {
        let status = if earlier.state == alondra_domain_model::TaskState::Done {
            "done"
        } else if earlier.final_presentation.is_some() {
            "delivered, not finished yet"
        } else {
            "not finished yet"
        };
        let body = match earlier.final_presentation.as_ref().and_then(|id| state.interactions.get(id)) {
            Some(result) => alondra_domain_model::result_excerpt(&result.body).text,
            None => "No final result was recorded for it.".to_owned(),
        };
        let mut entry = format!("### “{}” ({status})\n{body}", earlier.title);
        for pr in state.task_prs(earlier) {
            let pr_state = match pr.state {
                alondra_domain_model::PrState::Merged => "merged",
                alondra_domain_model::PrState::Open => "open",
                alondra_domain_model::PrState::Closed => "closed",
            };
            entry.push_str(&format!("\nPull request: https://{}/{}/pull/{} ({pr_state})", pr.host, pr.repository, pr.number));
        }
        entry
    }).collect();
    if entries.is_empty() {
        return String::new();
    }
    clipped(&format!("## Earlier work this task builds on\n\n{}", entries.join("\n\n")), FOLLOW_UP_LIMIT, "").text
}

fn given(text: Option<&str>) -> Option<String> {
    text.map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned)
}

fn chooser(auto: bool) -> ModelChooser {
    if auto { ModelChooser::Orchestrator } else { ModelChooser::User }
}

/// The decision is evidence for tuning the model policy; failing to keep it never undoes the work.
pub fn record(domain: &dyn Runtime, decision: Decision) {
    if let Err(error) = domain.record_model_decision(&decision) {
        log!("could not record the model decision for {}: {error:#}", decision.task_id);
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SendBody {
    node: String,
    text: String,
    #[serde(default)]
    task: Option<TaskId>,
    #[serde(default)]
    approach: Option<alondra_core::options::Approach>,
    #[serde(default)]
    reason: Option<String>,
}

/// Sends the orchestrator's text to an Agent's session. A paused node keeps it with its task's
/// pending inputs and reads it when its pause ends: the message never wakes it, and nothing about
/// it is for the user. With a Task, the Agent is told which one;
/// the Task must be the Agent's own: a node works on one Task for its whole life and closes with
/// it, so a message never gives a node another Task nor brings a closed one back.
pub async fn send(domain: &dyn Runtime, home: &Path, actor: &Actor, body: SendBody) -> Result<Value, DomainError> {
    let current = state(domain)?;
    let agent_id = agent(&current, &body.node)?;
    let node_runs =crate::reports(domain).session(domain, &agent_id.0).and_then(|reported| reported.model);
    let node_model = node_runs.as_deref().map(alondra_core::model_label::model_family);
    if let Some(task_id) = &body.task {
        let task = current.tasks.get(task_id).ok_or_else(|| DomainError::new("not_found", "task does not exist"))?;
        if task.agent_id.as_ref() != Some(&agent_id) {
            return Err(DomainError::new("not_assigned", format!("{task_id} is not {}'s task: a node works only on the task it was launched for. Launch a new node for {task_id} with launch.", body.node)));
        }
        if task.over() {
            return Err(DomainError::new("task_closed", format!("{task_id} is closed, and its node closes with it. For more work, create a new task with create_task and dependencies [{task_id}]: its node gets this task's result.")));
        }
    }
    let text = match body.approach {
        Some(approach) => {
            let provider = body.task.as_ref().and_then(|id| current.tasks.get(id)).map(|task| task.provider);
            format!("{}\n\n{}", body.text.trim_end(), approach.how_to_work_for(provider).join("\n"))
        }
        None => body.text,
    };
    let message = serde_json::from_value(json!({"text": text, "task_id": body.task}))
        .map_err(|error| DomainError::new("invalid_input", error.to_string()))?;
    let delivered = crate::domain_messages::deliver(domain, home, actor, "The orchestrator", &agent_id, message, false).await?;
    if let Some(task) = body.task.as_ref().and_then(|id| current.tasks.get(id))
        && body.approach.is_some()
    {
        let auto = request_choices(domain, &task.request_id).ok().flatten().is_none_or(|choices| choices.options.effort == alondra_core::options::AUTO);
        record(domain, Decision {
            task_id: task.id.0.clone(), request_id: task.request_id.0.clone(), agent_id: Some(agent_id.0.clone()), at: alondra_core::now_millis(),
            kind: DecisionKind::Send, model: node_model, effort: None, approach: body.approach, chosen_by: chooser(auto),
            reason: given(body.reason.as_deref()), title: task.title.clone(), provider: Some(task.provider), tags: None,
        });
    }
    Ok(delivered)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaunchPlanBody {
    task_id: TaskId,
    launch: alondra_daemon_engine_model::LaunchPlan,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateLaunchPlanBody {
    task_id: TaskId,
    changes: LaunchPlanChanges,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct LaunchPlanChanges {
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "non_null")]
    model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "non_null", alias = "reasoning_effort")]
    effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "non_null")]
    approach: Option<alondra_core::options::Approach>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "non_null")]
    tags: Option<alondra_core::task_tags::TaskTags>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "non_null")]
    reason: Option<String>,
}

fn non_null<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

fn plan_storage(error: anyhow::Error) -> DomainError {
    log!("could not access the launch plan: {error:#}");
    DomainError::new("storage_unavailable", "the launch plan could not be read or stored")
}

pub fn get_launch_plan(domain: &dyn Runtime, task_id: &TaskId) -> Result<Value, DomainError> {
    let store = domain.store().lock_or_exit("the domain store");
    if !state(domain)?.tasks.contains_key(task_id) {
        return Err(DomainError::new("not_found", "task does not exist"));
    }
    let launch = store.launch_plan(task_id).map_err(plan_storage)?
        .ok_or_else(|| DomainError::new("not_found", "task has no stored launch plan"))?;
    Ok(json!({"task": task_id, "launch": launch}))
}

/// Replaces the plan Alondra starts a task with by itself.
pub fn set_launch_plan(domain: &dyn Runtime, home: &Path, body: LaunchPlanBody) -> Result<Value, DomainError> {
    change_launch_plan(domain, home, &body.task_id, Some(body.launch), None)
}

pub fn update_launch_plan(domain: &dyn Runtime, home: &Path, body: UpdateLaunchPlanBody) -> Result<Value, DomainError> {
    let changes = serde_json::to_value(body.changes).map_err(|error| DomainError::new("invalid_input", error.to_string()))?;
    if changes.as_object().is_none_or(|fields| fields.is_empty()) {
        return Err(DomainError::new("invalid_input", "changes must contain at least one launch-plan field"));
    }
    if let Some(chosen) = replace_gone_model(domain, &body.task_id, &changes)? {
        return Ok(chosen);
    }
    change_launch_plan(domain, home, &body.task_id, None, Some(changes))
}

/// The model the orchestrator chooses for a started task that cannot start because its account no
/// longer offers the model it ran: the next session of the task starts on it. Nothing for a task
/// that has not started or has ended, whose launch plan changes as before; any other started task
/// keeps its model.
fn replace_gone_model(domain: &dyn Runtime, task_id: &TaskId, changes: &Value) -> Result<Option<Value>, DomainError> {
    use alondra_core::model_selection::{ModelCandidate, ModelKey};
    let current = state(domain)?;
    let Some(task) = current.tasks.get(task_id) else { return Ok(None) };
    if !current.cannot_start(task_id) || task.state.terminal() {
        return Ok(None);
    }
    let account = task.account_key();
    let catalog = current.model_catalogs.iter().find(|catalog| catalog.account == account)
        .ok_or_else(|| DomainError::new("model_catalog_unavailable", format!("The models of {} are not known yet", account.wire_id())))?;
    let mut selection = task.selection.clone().ok_or_else(|| DomainError::new("conflict", format!("{task_id} has no model selection to change")))?;
    let running = selection.effective.clone().ok_or_else(|| DomainError::new("conflict", format!("{task_id} has no known model to replace")))?;
    if catalog.resolve(&ModelCandidate { model: running.model.model.clone(), reasoning_effort: running.reasoning_effort.clone() }).is_ok() {
        return Err(DomainError::new("conflict", format!("{} still offers {}, the model of {task_id}: its model does not change once it has started; have it try again with settle_stall",
            account.wire_id(), running.model.wire_id())));
    }
    let fields = changes.as_object().expect("the changes are an object");
    if let Some(field) = fields.keys().find(|field| !matches!(field.as_str(), "model" | "effort" | "reason")) {
        return Err(DomainError::new("invalid_input", format!("A started task whose model is gone can only change its model, reasoning effort and reason, not {field}")));
    }
    let named = fields.get("model").and_then(Value::as_str)
        .ok_or_else(|| DomainError::new("invalid_input", format!("Choose the model {task_id} goes on with: {} no longer offers {}", account.wire_id(), running.model.wire_id())))?;
    let model = if ModelKey::names_provider(named) { ModelKey::parse_wire(named).map_err(|why| DomainError::new("invalid_input", why))? } else { ModelKey { provider: account.provider, model: named.into() } };
    if model.provider != account.provider {
        return Err(DomainError::new("invalid_input", format!("{task_id} keeps its account {}: choose a model of {}", account.wire_id(), account.provider.display_name())));
    }
    let effort = fields.get("effort").and_then(Value::as_str).map(str::to_owned);
    let chosen = catalog.resolve(&ModelCandidate { model: model.model.clone(), reasoning_effort: effort })
        .map_err(|why| DomainError::new("invalid_input", format!("{why}: choose a model {} offers", account.wire_id())))?;
    selection.effective = Some(chosen.clone());
    let envelope = alondra_domain_model::CommandEnvelope {
        protocol_version: alondra_domain_model::PROTOCOL_VERSION,
        data_epoch: current.data_epoch.clone(),
        command_id: format!("gone-model-{}-{}", task_id.0, alondra_foundation::random_hex(8)).into(),
        expected_revision: current.revision,
        command: alondra_domain_model::Command::RecordTaskSelection { task_id: task_id.clone(), selection, pending: None },
    };
    domain.system_command(envelope)?;
    log!("{task_id} goes on with {} chosen by the orchestrator: {} no longer offers {}", chosen.model.wire_id(), account.wire_id(), running.model.wire_id());
    Ok(Some(json!({"task": task_id, "model": chosen.model.wire_id(), "effort": chosen.reasoning_effort, "stored": true})))
}

pub fn editable_plan<'a>(state: &'a DomainState, task_id: &TaskId, launched: bool) -> Result<&'a alondra_domain_model::Task, DomainError> {
    let task = state.tasks.get(task_id).ok_or_else(|| DomainError::new("not_found", "task does not exist"))?;
    if task.archived {
        return Err(DomainError::new("task_not_active", format!("{} is closed", task.id)));
    }
    if let Some(why) = crate::plan_reviews::held(state, task_id) {
        return Err(DomainError::new("plan_review_pending", format!(
            "{why}. Use settle_plan_review with the plan_changed outcome: launch-plan changes cannot bypass a plan review")));
    }
    if task.state.terminal() {
        if !state.requests.get(&task.request_id).is_some_and(|request| !request.closed) {
            return Err(DomainError::new("task_not_active", "Open Request required to prepare a task for reopening"));
        }
        let ended = matches!(task.wrap_up.node, Some(alondra_domain_model::NodeEnd::Closed | alondra_domain_model::NodeEnd::Gone))
            || (task.agent_id.is_none() && task.wrap_up.node.is_none());
        if task.ending.is_some() || !ended {
            return Err(DomainError::new("conflict", "The previous node must have ended before preparing this task's next launch choices"));
        }
        return Ok(task);
    }
    if task.over() {
        return Err(DomainError::new("task_not_active", format!("{} is closed", task.id)));
    }
    let prior_native = state.lifecycle_journal.get(task_id).is_some_and(|records| records.iter().any(|record| matches!(record,
        alondra_domain_model::LifecycleRecord::Admitted { execution: Some(_), .. } | alondra_domain_model::LifecycleRecord::ResourceAvailable)));
    if !matches!(task.state, alondra_domain_model::TaskState::NotStarted | alondra_domain_model::TaskState::WaitingDependency) || task.started || task.agent_id.is_some() || ((launched || prior_native) && state.pending_reopening(task_id).is_none()) {
        return Err(DomainError::new("conflict", "the launch plan can only change before the task has started"));
    }
    Ok(task)
}

fn change_launch_plan(domain: &dyn Runtime, home: &Path, task_id: &TaskId,
    replacement: Option<alondra_daemon_engine_model::LaunchPlan>, changes: Option<Value>) -> Result<Value, DomainError> {
    let _launching = Launching::begin(domain, task_id)?;
    let current = state(domain)?;
    let task = editable_plan(&current, task_id, false)?;
    let preparing_reopening = task.state.terminal() || current.pending_reopening(task_id).is_some();
    if preparing_reopening && (replacement.is_some() || changes.as_ref().and_then(Value::as_object)
        .is_none_or(|fields| fields.keys().any(|field| !matches!(field.as_str(), "model" | "effort" | "reason")))) {
        return Err(DomainError::new("invalid_input", "A terminal or reopened task can only change its next model, reasoning effort and reason; its mission, folder and approved scope stay unchanged"));
    }
    let original = domain.stored_launch_plan(task_id).map_err(plan_storage)?;
    let plan = match replacement {
        Some(plan) => plan,
        None => {
            let original = original.as_ref().ok_or_else(|| DomainError::new("not_found", "task has no stored launch plan"))?;
            let mut merged = serde_json::to_value(original).map_err(|error| DomainError::new("invalid_input", error.to_string()))?;
            merged.as_object_mut().unwrap().extend(changes.as_ref().unwrap().as_object().unwrap().clone());
            serde_json::from_value(merged).map_err(|error| DomainError::new("invalid_input", error.to_string()))?
        }
    };
    if let Some(choices) = request_choices(domain, &task.request_id).map_err(plan_storage)?
        && choices.options.effort != alondra_core::options::AUTO {
        return Err(DomainError::new("invalid_input", format!("the user chose effort {} for this request, which fixes its launch model and effort", choices.options.effort)));
    }
    if preparing_reopening {
        crate::launch_plans::validate_reopening(domain, home, &task.request_id, &plan)?;
    } else {
        crate::launch_plans::validate(domain, home, &task.request_id, &plan)?;
    }
    let mut store = domain.store().lock_or_exit("the domain store");
    let now = state(domain)?;
    editable_plan(&now, task_id, store.task_was_launched(task_id).map_err(plan_storage)?)?;
    if now.revision != current.revision || store.launch_plan(task_id).map_err(plan_storage)? != original {
        return Err(DomainError::new("conflict", "the task or its launch plan changed; read it again before updating"));
    }
    store.change_launch_plan(task_id, &plan, changes.as_ref(), alondra_core::now_millis()).map_err(plan_storage)?;
    drop(store);
    if let Err(error) = crate::start_failures::plan_changed(domain, task_id) {
        log!("could not withdraw the refused start of {task_id} after its plan changed: {error:#}");
    }
    Ok(json!({"task": task_id, "stored": true}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeBody {
    node: String,
}

/// Aborts the turn an Agent's session of the Agent SDK is running, to stop a call it is stuck in.
/// An agent whose stage of its task already ended has no turn left: the refusal names the agent the
/// task runs now.
pub fn interrupt(domain: &dyn Runtime, body: NodeBody) -> Result<Value, DomainError> {
    let current = state(domain)?;
    let agent_id = agent(&current, &body.node)?;
    if alondra_engine_ports::hosts::runs_through_sdk(&current, &agent_id) {
        let envelope = alondra_domain_model::CommandEnvelope {
            protocol_version: alondra_domain_model::PROTOCOL_VERSION,
            data_epoch: current.data_epoch.clone(),
            command_id: format!("interrupt-{}-{}", agent_id.0, alondra_foundation::random_hex(8)).into(),
            expected_revision: current.revision,
            command: alondra_domain_model::Command::InterruptTurn { agent_id: agent_id.clone() },
        };
        domain.system_command(envelope)?;
        return Ok(json!({"interrupted": agent_id.0}));
    }
    if let Some(task) = current.tasks.values().find(|task| task.agent_id.as_ref() != Some(&agent_id) && task.stages.runs.iter().any(|run| run.agent == agent_id)) {
        let now = task.agent_id.as_ref().map_or_else(|| "no agent".to_owned(), |now| format!("agent {now}"));
        return Err(DomainError::new("agent_ended", format!(
            "{agent_id}'s stage of task {} ended, so it has no turn to interrupt: the task runs {now} now. Nothing was sent", task.id)));
    }
    Err(DomainError::new("session_unreachable", "the node is not connected to Alondra: its session is stopped. Nothing was sent"))
}

#[cfg(test)]
mod tests;

