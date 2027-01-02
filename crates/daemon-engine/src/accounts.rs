//! The provider accounts nodes may run on: `GET/PUT /settings/accounts` read and change the
//! `[accounts]` section of `options.toml`, of which the daemon is the only writer, and the daemon
//! checks each account's sign-in and records what it saw in the domain, where every screen reads
//! it. An added account gets its folder, linked to the user's `~/.claude`; a removed one is signed
//! out and its folder deleted. `~/.claude` itself is never changed. Each launch starts on the
//! account the user's distribution picks (`choose_for_launch`).
use alondra_engine_kernel_api::sdk_backend::SdkOf as _;
use crate::gate::GateOf as _;
use crate::live::LiveOf as _;
use alondra_core::clock;
use crate::locks::Poisonable as _;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use alondra_engine_ports::accounts::Accounts;
use alondra_engine_ports::agent_host::{AgentHost, ProbeRun};
use std::time::Duration;

use alondra_core::accounts::{AccountBilling, AccountChange, AccountId, AccountKey, AccountState, AccountStatus, AccountsConfig, Policy, Provider};
use alondra_core::claude_account;
use alondra_domain_model::{Actor, Command, CommandEnvelope, PROTOCOL_VERSION};
use alondra_core::usage::Share;
use alondra_view_model::Lang;
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::json;

use crate::reply::Reply;
use alondra_engine_ports::Runtime;

pub use alondra_engine_kernel_api::accounts_file::{config, profiles, registered, registered_provider, share_sessions};

pub use alondra_engine_ports::accounts::{CHECK, PATH};
const CHECK_EVERY: Duration = Duration::from_secs(10 * 60);

/// How Claude Code runs to read or end an account's sign-in: the executable and environment the
/// daemon's nodes get.
#[derive(Clone)]
pub struct Claude {
    pub executable: PathBuf,
    pub environment: BTreeMap<String, String>,
    pub user_home: PathBuf,
    pub path: String,
    pub username: String,
    pub timeout: Option<Duration>,
    /// The edge the daemon reaches Claude through: the same that starts its hosts.
    pub hosts: Arc<dyn AgentHost>,
}

impl Claude {
    pub(crate) fn of(domain: &dyn Runtime) -> Option<Self> {
        let (backend, _) = domain.sdk()?;
        let backend = backend.for_provider(Provider::Claude, domain.home()).ok()?;
        let path = backend.native_environment.get("PATH").cloned().unwrap_or_default();
        let executable = if backend.installed_native { alondra_host::user::executable(&path, "claude")? } else { backend.native.clone() };
        let user_home = Self::user_home(domain);
        Some(Claude { executable, environment: backend.native_environment.clone(), user_home, path, username: alondra_host::user::effective_username()?, timeout: (!domain.live().unbounded_claude_status.load(std::sync::atomic::Ordering::Relaxed)).then_some(claude_account::STATUS_TIMEOUT), hosts: domain.ports().port::<dyn AgentHost>()? })
    }

    /// The profile the default account runs with: the one the daemon was set up with.
    pub(crate) fn default_profile(&self) -> Option<PathBuf> {
        claude_account::configured_profile(&|key: &str| self.environment.get(key).cloned())
    }

    /// The HOME the nodes' Claude runs in, whose `~/.claude` the default account is.
    pub(crate) fn user_home(domain: &dyn Runtime) -> PathBuf {
        alondra_engine_kernel_api::accounts_file::claude_user_home(domain)
    }

    fn status(&self, folder: Option<&Path>) -> Result<claude_account::AuthStatus, String> {
        let command = claude_account::status_command(&self.executable, &self.environment, &self.user_home, &self.path, &self.username, folder);
        let run = ProbeRun { command, input: Vec::new(), timeout: self.timeout };
        let output = self.hosts.run(run).map_err(|error| format!("could not run Claude Code: {error}"))?;
        claude_account::read_status(output.success, &output.stdout)
    }

    fn logout(&self, folder: &Path) -> Result<(), String> {
        let command = claude_account::logout_command(&self.executable, &self.environment, &self.user_home, &self.path, &self.username, folder);
        let output = self.hosts.run(ProbeRun { command, input: Vec::new(), timeout: self.timeout }).map_err(|error| format!("could not run Claude Code: {error}"))?;
        if output.success { Ok(()) } else { Err("claude auth logout did not succeed".to_owned()) }
    }
}

#[derive(Clone)]
pub(crate) struct Codex {
    accounts: Arc<dyn Accounts>,
    hosts: Arc<dyn AgentHost>,
    executable: PathBuf,
    environment: BTreeMap<String, String>,
    user_home: PathBuf,
    path: String,
    username: String,
}

impl Codex {
    pub(crate) fn profile(&self, home: &Path, key: &AccountKey) -> PathBuf {
        let profile = alondra_core::accounts::provider_folder(home, key)
            .or_else(|| self.environment.get("CODEX_HOME").filter(|value| !value.is_empty()).map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from(".codex"));
        self.user_home.join(profile)
    }
    pub(crate) fn of(domain: &dyn Runtime) -> Option<Self> {
        let (backend, _) = domain.sdk()?;
        let backend = backend.for_provider(Provider::Codex, domain.home()).ok()?;
        let path = backend.native_environment.get("PATH").cloned().unwrap_or_default();
        let executable = if backend.installed_native { alondra_host::user::executable(&path, "codex")? } else { backend.native.clone() };
        let user_home = backend.native_environment.get("HOME").map(PathBuf::from).unwrap_or_else(|| Claude::user_home(domain));
        Some(Self { accounts: domain.ports().port::<dyn Accounts>()?, hosts: domain.ports().port::<dyn AgentHost>()?, executable, environment: backend.native_environment.clone(), user_home, path, username: alondra_host::user::effective_username()? })
    }

    pub(crate) fn command(&self, profile: Option<&Path>) -> alondra_foundation::outside::Command {
        alondra_core::codex_account::command(&self.executable, &self.environment, &self.user_home, &self.path, &self.username, profile)
    }

    fn probe(&self, home: &Path, key: &AccountKey, now: alondra_core::Millis) -> Result<alondra_core::codex_account::ProbeReport, String> {
        self.probe_matching(home, key, now, |_| true)
    }

    fn probe_matching(&self, home: &Path, key: &AccountKey, now: alondra_core::Millis, accept: impl FnOnce(&alondra_core::codex_account::ProbeReport) -> bool) -> Result<alondra_core::codex_account::ProbeReport, String> {
        if alondra_core::program_updates::being_replaced(home, Provider::Codex) {
            return Err("Codex is being updated: its account is read when the update ends".into());
        }
        let folder = alondra_core::accounts::provider_folder(home, key);
        self.accounts.probe_codex(self.command(folder.as_deref()), key.clone(), now, Box::new(accept))
    }
}

/// What a change must name so it never undoes another one it did not see.
fn version(config: &AccountsConfig) -> String {
    alondra_core::accounts::config_version(config)
}

/// Every account in the user's order with what `claude auth status` says of it now. A disabled
/// account is not checked.
pub(crate) fn observe(home: &Path, claude: Option<&Claude>, config: &AccountsConfig) -> Vec<AccountStatus> {
    config
        .accounts(Provider::Claude)
        .into_iter()
        .map(|account| {
            let configured_plan = match &account.billing {
                AccountBilling::Subscription { plan, .. } => plan.clone(),
                AccountBilling::PayPerUse => None,
            };
            let mut status = AccountStatus { antigravity: None,
                provider: Provider::Claude, id: account.id.clone(), name: account.name.clone(), state: AccountState::Disabled,
                native_identity: None, email: None, plan: configured_plan.clone(), billing: account.billing.clone(), sign_ins: 0, profile: None,
            };
            if !account.enabled {
                return status;
            }
            let folder = alondra_core::accounts::folder(home, &account.id);
            let seen = match (claude, &folder) {
                (_, Some(folder)) if !folder.is_dir() => Ok(claude_account::AuthStatus::default()),
                (Some(claude), _) => claude.status(claude_account::profile(home, &account.id, claude.default_profile().as_deref()).as_deref()),
                (None, _) => Err("no Claude Code to ask".to_owned()),
            };
            match seen {
                Ok(seen) if seen.logged_in => {
                    status.state = AccountState::SignedIn;
                    status.email = seen.email;
                    if seen.pay_per_use { status.billing = AccountBilling::PayPerUse; status.plan = None; }
                    else { status.plan = configured_plan.or(seen.subscription); }
                }
                Ok(_) => status.state = AccountState::SignedOut,
                Err(why) => {
                    log!("could not check the sign-in of account {}: {why}", account.id);
                    status.state = AccountState::Unavailable;
                }
            }
            status
        })
        .collect()
}

/// The account a new launch, batch or scheduled run starts on, as the user's distribution picks it
/// from what the domain knows at `now`. When none can work, the Mac waits until the soonest one can
/// again, or until one has a session when none has: every launch, batch and schedule holds until
/// then, as for a usage limit. One that can work ends a wait for a session.
pub fn choose_for_launch(domain: &dyn Runtime, home: &Path, now: alondra_core::Millis) -> Option<AccountId> {
    let policy = config(home).map(|config| config.distribution.policy).unwrap_or_default();
    let read = domain.read();
    let state = read.state();
    let day = alondra_daemon_engine_model::local_day(now);
    let chosen = alondra_core::usage::choose_account(policy, Provider::Claude, &state.accounts, &state.account_usage, state.account_reserve, now, &day);
    drop(read);
    match chosen {
        Some(_) => crate::usage_pause::session_is_back(domain),
        None => crate::usage_probe::hold(domain, now),
    }
    chosen
}

/// The signed-out account the distribution gives new Claude work to: the work waits for its sign-in
/// instead of starting on the account `choose_for_launch` picked among the signed-in ones.
pub(crate) fn waits_for_sign_in(domain: &dyn Runtime, home: &Path, now: alondra_core::Millis) -> Option<alondra_domain_model::DomainError> {
    let config = config(home).ok()?;
    let read = domain.read();
    let state = read.state();
    let mut eligible = alondra_core::usage::distribution_keys(&state.account_order, &state.accounts, &state.account_usage, now);
    eligible.retain(|key| key.provider == Provider::Claude && config.accounts(key.provider).iter().any(|account| account.id == key.account && account.enabled));
    let ranked = alondra_core::usage::ranked_for_launch(state.account_policy, &eligible, &state.accounts, &state.account_usage, state.account_reserve, now, &alondra_daemon_engine_model::local_day(now));
    let first = ranked.first()?;
    let status = state.accounts.iter().find(|status| status.provider == first.provider && status.id == first.account)?;
    (status.state == AccountState::SignedOut).then(|| signed_out(first, Some(status)))
}

pub(crate) fn selection_evidence(domain: &dyn Runtime, account: &AccountKey, now: alondra_core::Millis) -> String {
    let read = domain.read();
    let state = read.state();
    alondra_core::usage::choice_line(account, &state.accounts, &state.account_usage, state.account_reserve, now, &alondra_daemon_engine_model::local_day(now))
}

/// Full provider provenance and timestamps stay in the daemon log.
pub fn log_choice(domain: &dyn Runtime, what: &str, account: &AccountKey, now: alondra_core::Millis) {
    let line = selection_evidence(domain, account, now);
    log!("{what}: {line}");
}

pub fn select_for_launch(domain: &dyn Runtime, home: &Path, intent: &alondra_core::model_selection::TaskSelection, now: alondra_core::Millis)
    -> Result<alondra_core::model_selection::SelectionDecision, alondra_domain_model::DomainError>
{
    select_for_node(domain, home, intent, None, None, now)
}

pub fn select_for_active_model(domain: &dyn Runtime, task_id: &alondra_domain_model::TaskId,
    intent: &alondra_core::model_selection::TaskSelection) -> Result<alondra_core::model_selection::SelectionDecision, alondra_domain_model::DomainError>
{
    use alondra_domain_model::DomainError;
    let read=domain.read(); let state=read.state();
    let task=state.tasks.get(task_id).ok_or_else(||DomainError::new("not_found","Task missing"))?;
    let account=task.account_key();
    if task.over() { return Err(DomainError::new("invalid_input","An ended node cannot change its model")); }
    let mut decision=alondra_core::model_selection::resolve_selection(intent,&state.model_profiles,&state.model_catalogs,std::slice::from_ref(&account))
        .map_err(|reasons|DomainError::new("model_unavailable",format!("Choose an advertised model for the node's current account: {}",reasons.join("; "))))?;
    decision.selection.reasoning_effort=task.selection.as_ref().and_then(|selection|selection.effective.as_ref()).and_then(|effective|effective.reasoning_effort.clone());
    let catalog=state.model_catalogs.iter().find(|catalog|catalog.account==account).ok_or_else(||DomainError::new("model_unavailable","Refresh the current account's model catalog"))?;
    catalog.validate(&decision.selection).map_err(|reason|DomainError::new("model_unavailable",reason))?;
    if decision.account!=account || decision.selection.model.provider!=task.provider { return Err(DomainError::new("invalid_input","A running node keeps its original provider and account")); }
    Ok(decision)
}

pub fn select_for_launch_with_tools(domain: &dyn Runtime, home: &Path, intent: &alondra_core::model_selection::TaskSelection,
    denied_tools: &[String], now: alondra_core::Millis) -> Result<alondra_core::model_selection::SelectionDecision, alondra_domain_model::DomainError>
{
    select_for_node_with_tools(domain, home, intent, None, None, denied_tools, now)
}

pub fn select_for_node(domain: &dyn Runtime, home: &Path, intent: &alondra_core::model_selection::TaskSelection,
    preferred_account: Option<&AccountKey>, provider: Option<Provider>, now: alondra_core::Millis) -> Result<alondra_core::model_selection::SelectionDecision, alondra_domain_model::DomainError>
{
    select_for_node_with_tools(domain, home, intent, preferred_account, provider, &[], now)
}

pub fn begin_initial_check(domain: &dyn Runtime) {
    domain.live().initial_account_check_pending.store(true, std::sync::atomic::Ordering::Release);
}

/// The check after startup is done: a scenario has no account to probe, so it says so itself.
pub fn finish_initial_check(domain: &dyn Runtime) {
    domain.live().initial_account_check_pending.store(false, std::sync::atomic::Ordering::Release);
}

pub fn require_initial_check(domain: &dyn Runtime) -> Result<(), alondra_domain_model::DomainError> {
    if domain.live().initial_account_check_pending.load(std::sync::atomic::Ordering::Acquire) {
        return Err(alondra_domain_model::DomainError::new("account_check_in_progress", "Accounts are being checked after startup. New nodes will wait for current authentication and billing information."));
    }
    Ok(())
}

pub(crate) fn select_for_node_with_tools(domain: &dyn Runtime, home: &Path, intent: &alondra_core::model_selection::TaskSelection,
    preferred_account: Option<&AccountKey>, provider: Option<Provider>, denied_tools: &[String], now: alondra_core::Millis) -> Result<alondra_core::model_selection::SelectionDecision, alondra_domain_model::DomainError>
{
    use alondra_domain_model::DomainError;
    require_initial_check(domain)?;
    let config = config(home).map_err(|why| DomainError::new("settings_unavailable", why))?;
    let orchestrator = intent.profile == alondra_core::model_selection::ModelProfile::Orchestrator;
    let read = domain.read();
    let state = read.state();
    if let Some(pinned) = &intent.account
        && intent.paid_account_grant.as_ref() != Some(pinned)
        && state.accounts.iter().any(|account| account.provider == pinned.provider && account.id == pinned.account && account.billing == AccountBilling::PayPerUse)
    { return Err(DomainError::new("paid_authorization_required", "Select this pay-per-use account again in the task or schedule form to authorize billable usage; a legacy or model-selected pin does not grant permission")); }
    let status = |key: &AccountKey| state.accounts.iter().find(|status| status.provider == key.provider && status.id == key.account);
    if let Some(preferred) = preferred_account
        && status(preferred).is_some_and(|status| status.state == AccountState::SignedOut)
    { return Err(signed_out(preferred, status(preferred))); }
    let mut eligible = alondra_core::usage::distribution_keys(&state.account_order, &state.accounts, &state.account_usage, now);
    if let Some(pinned) = &intent.account {
        let configured = config.accounts(pinned.provider).iter().any(|account| account.id == pinned.account && account.enabled);
        let explicit_paid = intent.paid_account_grant.as_ref() == Some(pinned) && state.accounts.iter().any(|account| account.provider == pinned.provider && account.id == pinned.account && account.state == AccountState::SignedIn && account.billing == AccountBilling::PayPerUse);
        if configured && explicit_paid && !eligible.contains(pinned) { eligible.push(pinned.clone()); }
    }
    let effective_denied = !denied_tools.is_empty() || intent.native_tool_denials.as_ref().is_some_and(|tools| !tools.is_empty());
    eligible.retain(|key| (!orchestrator || key.provider.runs_orchestrator()) && config.accounts(key.provider).iter().any(|account| account.id == key.account && account.enabled)
        && provider.is_none_or(|provider| key.provider == provider) && (!effective_denied || !key.provider.lacks_tool_denials()));
    // Automatic work goes to another provider while one waits for its update.
    let updating = alondra_core::program_updates::held_providers(home);
    if eligible.iter().any(|key| !updating.contains(&key.provider)) { eligible.retain(|key| !updating.contains(&key.provider)); }
    let mut eligible = alondra_core::usage::ranked_for_launch(state.account_policy, &eligible, &state.accounts, &state.account_usage, state.account_reserve, now, &alondra_daemon_engine_model::local_day(now));
    if let Some(preferred) = preferred_account
        && let Some(at) = eligible.iter().position(|key| key == preferred) { let first = eligible.remove(at); eligible.insert(0, first); }
    if eligible.is_empty() { return Err(DomainError::new("account_unavailable", "No enabled compatible account is signed in with available quota; open Accounts to connect or refresh it")); }
    if let Some(first) = eligible.first()
        && let Some(back) = status(first).filter(|status| status.state == AccountState::SignedIn && status.sign_ins > 0)
        && !state.model_catalogs.iter().any(|catalog| catalog.account == *first)
    {
        domain.live().account_check.notify_one();
        return Err(DomainError::new("account_check_in_progress",
            format!("The account {} was signed in again and this work falls on it: it starts there once its models are read", back.name)));
    }
    let decision = loop {
        let decision = alondra_core::model_selection::resolve_selection(intent, &state.model_profiles, &state.model_catalogs, &eligible)
            .map_err(|reasons| DomainError::new("model_unavailable", reasons.join("; ")))?;
        if !state.model_pool(&decision.account, &decision.selection).is_some_and(|pool| pool.spent(now)) { break decision; }
        eligible.retain(|key| *key != decision.account);
        if eligible.is_empty() { return Err(DomainError::new("account_unavailable", format!("The quota of {} ran out on the accounts that could take this work; it starts once one has room", decision.selection.model.model))); }
    };
    match status(&decision.account) {
        Some(chosen) if chosen.state == AccountState::SignedOut => Err(signed_out(&decision.account, Some(chosen))),
        _ => Ok(decision),
    }
}

/// The refusal of a start whose account is signed out: it waits for that account's sign-in.
fn signed_out(account: &AccountKey, status: Option<&AccountStatus>) -> alondra_domain_model::DomainError {
    let name = status.map_or_else(|| account.wire_id(), |status| status.name.clone());
    alondra_domain_model::DomainError::new("account_signed_out",
        format!("The account {name} is signed out and this work falls on it: it starts there once the account is signed in again"))
}

/// Claude answered while no account had a session: the accounts are checked now, not at the next
/// round, so the wait ends as soon as the check sees the session.
pub fn answered(domain: &dyn Runtime) {
    if domain.live().usage_pause.waits_for_session() {
        domain.live().account_check.notify_one();
    }
}

pub use alondra_engine_ports::orchestrator::AccountWait;

/// The generation of the credential new executions on `account` run with: one more each time it
/// was signed in again after its sign-in expired.
pub(crate) fn generation(state: &alondra_domain_model::DomainState, account: &AccountId) -> u64 {
    generation_provider(state, &AccountKey::new(Provider::Claude, account.clone()))
}

pub use crate::domain_store::generation_provider;

/// What the domain keeps of the accounts but a check never sees: the generations of their credentials.
fn unchecked(accounts: &[AccountStatus]) -> Vec<AccountStatus> {
    accounts.iter().cloned().map(|status| AccountStatus { sign_ins: 0, ..status }).collect()
}

pub(crate) struct ProbeFence {
    state: Arc<alondra_domain_model::DomainState>,
    options: Option<String>,
}

pub(crate) fn probe_fence(domain: &dyn Runtime, home: &Path) -> Result<(ProbeFence, alondra_core::options::OptionsFile), String> {
    let options = crate::domain_store::provider_settings::read_options(home)?;
    let file = match options.as_deref() {
        Some(text) => alondra_core::options::OptionsFile::parse(text)?,
        None => alondra_core::options::OptionsFile::fresh(),
    };
    Ok((ProbeFence { state: Arc::clone(domain.read().state()), options }, file))
}

pub(crate) fn publish_probe(domain: &dyn Runtime, home: &Path, fence: ProbeFence, commands: Vec<Command>) -> Result<(), String> {
    publish_probe_with(domain, home, fence, commands, |_| Ok(()))
}

fn publish_probe_with<T>(domain: &dyn Runtime, home: &Path, fence: ProbeFence, commands: Vec<Command>, finish: impl FnOnce(&mut dyn crate::domain_store::OwnerJournal) -> Result<T, crate::domain_store::StoreError>) -> Result<T, String> {
    commit_probe(domain, home, fence, commands, finish).map_err(|why| why.to_string())
}

pub(crate) fn publish_current_probe(domain: &dyn Runtime, home: &Path, fence: ProbeFence, commands: Vec<Command>) -> Result<(), crate::domain_store::StoreError> {
    commit_probe(domain, home, fence, commands, |_| Ok(()))
}

fn commit_probe<T>(domain: &dyn Runtime, home: &Path, fence: ProbeFence, commands: Vec<Command>, finish: impl FnOnce(&mut dyn crate::domain_store::OwnerJournal) -> Result<T, crate::domain_store::StoreError>) -> Result<T, crate::domain_store::StoreError> {
    use crate::domain_store::{Attached, StoreError};
    use alondra_domain_model::DomainError;
    let scope = alondra_store::AuthorityScope::new(fence.state.data_epoch.clone()).map_err(StoreError::from)?;
    domain.own(scope, |transaction| {
        let current = transaction.domain_state();
        if current.data_epoch != fence.state.data_epoch
            || current.account_config_version != fence.state.account_config_version
            || current.model_profiles_version != fence.state.model_profiles_version
            || current.accounts != fence.state.accounts
            || crate::domain_store::provider_settings::read_options(home).map_err(|why| StoreError::Domain(DomainError::new("stale_probe", why)))? != fence.options
        {
            return Err(DomainError::new("stale_probe", "The account or settings changed while native metadata was being read; refresh the account again").into());
        }
        for command in commands {
            let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: fence.state.data_epoch.clone(),
                command_id: format!("provider-probe-{}", alondra_foundation::random_hex(16)).into(), expected_revision: 0, command };
            let stale = match &envelope.command {
                Command::RecordAccountUsage { provider, account, at, .. } => transaction.domain_state().account_usage.iter()
                    .filter(|usage| usage.provider == *provider && usage.account == *account).filter_map(|usage| usage.measured_at()).any(|measured| measured > *at),
                Command::RecordModelCatalog { catalog } => transaction.domain_state().model_catalogs.iter()
                    .any(|known| known.account == catalog.account && known.measured_at > catalog.measured_at),
                _ => false,
            };
            if stale {
                return Err(DomainError::new("stale_probe", "Newer metadata for this account was already recorded; refresh again").into());
            }
            transaction.stage_command(&Actor::System, &envelope, Attached::None)?;
        }
        finish(transaction)
    }).map(|(value, _)| value)
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct NativeAuthAccount {
    auth_method: String,
    email: Option<String>,
    workspace_id: Option<String>,
}

impl NativeAuthAccount {
    fn load(accounts: &dyn Accounts, directory: &Path) -> Result<Self, String> {
        let bytes = accounts.native_session_identity(directory)?;
        serde_json::from_slice(&bytes).map_err(|_| "The native session account identity is invalid".into())
    }

    fn matches(&self, report: &alondra_core::codex_account::ProbeReport) -> bool {
        self.auth_method == "chatgpt" && report.auth_method.as_deref() == Some("chatgpt")
            && self.workspace_id.as_deref().zip(report.workspace_id.as_deref()).is_some_and(|(before, after)| !before.is_empty() && before == after)
            && self.email.as_deref().zip(report.email.as_deref()).is_some_and(|(before, after)| !before.trim().is_empty() && before.trim().eq_ignore_ascii_case(after.trim()))
    }
}

/// Refreshes only the account of this existing native session, including when disabled for new work.
pub fn probe_current_codex(domain: &dyn Runtime, task_id: &alondra_domain_model::TaskId, hold: Option<alondra_domain_model::ProviderHold>) -> Result<bool, String> {
    use alondra_domain_model::{ProviderHold, DomainError};
    use crate::domain_store::{Attached, StoreError};
    if hold == Some(ProviderHold::SignedOut) { return Err("Only the user's answer checks a signed-out native session".into()); }
    let (fence, file) = probe_fence(domain, domain.home())?;
    let task = fence.state.tasks.get(task_id).filter(|task| !task.over() && task.provider == Provider::Codex && task.selection.is_some())
        .ok_or("The current Codex task is no longer active")?.clone();
    let key = task.account_key();
    let configured = file.accounts.accounts(Provider::Codex).into_iter().find(|account| account.id == key.account)
        .ok_or("This existing task's account is no longer configured")?;
    let stamp = fence.state.lifecycle_of(task_id).map_err(|why| why.to_string())?.execution().cloned().ok_or("This task has no existing native execution")?;
    let (backend, _) = domain.sdk().ok_or("The native SDK host is unavailable")?;
    let backend = backend.for_provider(Provider::Codex, domain.home()).map_err(|why| why.to_string())?;
    let directory = backend.state_root.join(stamp.instance().as_str());
    let expected = alondra_daemon_engine_model::NativeAccountIdentity::load(&directory).map_err(|why| why.to_string())?
        .ok_or("This task has no original native account identity")?;
    let native = NativeAuthAccount::load(&*domain.ports().accounts(), &directory)?;
    let original = fence.state.accounts.iter().find(|account| account.provider == key.provider && account.id == key.account)
        .ok_or("This task's original account metadata is unavailable")?;
    if expected.change(original).is_some() { return Err("This account's known identity or original billing policy changed; its existing session will remain paused".into()); }
    let now = alondra_core::now_millis();
    let report = Codex::of(domain).ok_or("Codex is unavailable on this Mac")?.probe_matching(domain.home(), &key, now, |report|
        report.signed_in && report.supported_authentication() && native.matches(report))?;
    let mut observed = original.clone();
    observed.email.clone_from(&report.email);
    observed.native_identity = report.native_identity();
    observed.plan.clone_from(&report.plan);
    observed.billing = if report.pay_per_use { AccountBilling::PayPerUse } else { configured.billing };
    observed.state = if !configured.enabled { AccountState::Disabled }
        else if !report.signed_in { AccountState::SignedOut }
        else if report.supported_authentication() { AccountState::SignedIn } else { AccountState::Unavailable };
    let selected = task.selection.as_ref().expect("typed selection checked");
    let paid_authorized = selected.account.as_ref() == Some(&key) && selected.paid_account_grant.as_ref() == Some(&key);
    let refusal = if !report.signed_in { Some("Sign in to this task's original Codex account before continuing".to_owned()) }
        else if !report.supported_authentication() { Some("This native authentication method is unsupported; the existing task remains paused".to_owned()) }
        else if !native.matches(&report) { Some("The current native account does not prove the original managed account and workspace; the existing task remains paused".to_owned()) }
        else if report.ordinary_usage_allowed() != Some(true) { Some("The native backend has not confirmed ordinary included usage is available; this existing task remains paused".to_owned()) }
        else if expected.change(&observed).is_some() { Some("This account's known identity or original billing policy changed; the existing task remains paused".to_owned()) }
        else if matches!(observed.billing, AccountBilling::PayPerUse) && !paid_authorized { Some("This task has no original authorization for this paid account".to_owned()) }
        else { None };
    let mut statuses = unchecked(&fence.state.accounts);
    *statuses.iter_mut().find(|account| account.provider == key.provider && account.id == key.account).expect("original account checked") = observed;
    let mut commands = vec![Command::RecordAccounts { accounts: statuses, reserve: fence.state.account_reserve }];
    if refusal.is_none() {
        let reading = report.usage_reading()?;
        if report.catalog_error.is_none() { commands.push(Command::RecordModelCatalog { catalog: report.catalog }); }
        if let Some(reading) = reading {
            commands.push(Command::RecordAccountUsage { provider: key.provider, account: key.account.clone(), reading, at: now, day: alondra_daemon_engine_model::local_day(now) });
        }
    }
    publish_probe_with(domain, domain.home(), fence, commands, |transaction| {
        let current = transaction.state().tasks.get(task_id).ok_or_else(|| DomainError::new("stale_probe", "The task no longer exists"))?;
        if current.over() || current.account_key() != key || current.selection != task.selection
            || transaction.state().lifecycle_of(task_id).map_err(StoreError::Domain)?.execution() != Some(&stamp)
            || NativeAuthAccount::load(&*domain.ports().accounts(), &directory).map_err(|why| StoreError::Domain(DomainError::new("stale_probe", why)))? != native {
            return Err(DomainError::new("stale_probe", "The existing native session changed during its metadata check").into());
        }
        let binding = transaction.execution_binding(&stamp)?;
        if Provider::from_driver(binding.driver()) != Some(Provider::Codex) || alondra_daemon_engine_model::account_of(binding.credential()) != key.account {
            return Err(DomainError::new("stale_probe", "The task's native account binding changed").into());
        }
        if let Some(why) = refusal { return Ok(Err(why)); }
        transaction.require_native_identity(&binding, Some(&expected))?;
        if !crate::provider_access::native_capacity_for_existing(transaction.state(), &key, now) { return Ok(Ok(false)); }
        let Some(hold) = hold else { return Ok(Ok(true)); };
        let candidate = transaction.state().claude_held().into_iter().filter(|held| held.provider == key.provider && held.hold == hold && held.account == key.account)
            .min_by_key(|held| transaction.state().interactions.get(&held.card).map(|card| card.order));
        if candidate.as_ref().is_none_or(|candidate| candidate.task != *task_id) { return Ok(Ok(false)); }
        let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: transaction.state().data_epoch.clone(),
            command_id: format!("current-codex-probe-{}", alondra_foundation::random_hex(16)).into(), expected_revision: 0,
            command: Command::ProbeClaudeAccess { provider: key.provider, hold, account: Some(key.account.clone()), pool: None } };
        transaction.stage_command(&Actor::System, &envelope, Attached::None)?;
        Ok(Ok(true))
    })?
}

/// Records how new work is spread, and whether nodes move between accounts, when the domain
/// holds another way.
pub fn record_distribution(domain: &dyn Runtime, policy: Policy, move_when_exhausted: bool) {
    let state = domain.read();
    if state.state().account_policy == policy && state.state().account_moves == move_when_exhausted {
        return;
    }
    let envelope = CommandEnvelope {
        protocol_version: PROTOCOL_VERSION,
        data_epoch: state.state().data_epoch.clone(),
        command_id: format!("account-policy-{}", alondra_foundation::random_hex(16)).into(),
        expected_revision: 0,
        command: Command::RecordDistribution { policy, move_when_exhausted },
    };
    drop(state);
    if let Err(error) = domain.execute_as_system(envelope) {
        log!("could not record how work is spread over the accounts: {error}");
    }
}

pub fn refresh_models(domain: &dyn Runtime, home: &Path, key: &AccountKey) -> Result<(), String> {
    refresh_models_current(domain, home, key).map_err(|why| why.to_string())
}

fn refresh_models_current(domain: &dyn Runtime, home: &Path, key: &AccountKey) -> Result<(), crate::domain_store::StoreError> {
    let version = (key.provider == Provider::Claude).then(|| crate::model_reads::claude_version(domain, home)).flatten();
    let (fence, catalog) = read_models(domain, home, key).map_err(|why| crate::domain_store::StoreError::Storage(anyhow::anyhow!(why)))?;
    publish_current_probe(domain, home, fence, vec![Command::RecordModelCatalog { catalog }])?;
    if let Some(version) = version {
        crate::model_reads::record(home, &key.account, &version);
    }
    Ok(())
}

fn read_models(domain: &dyn Runtime, home: &Path, key: &AccountKey) -> Result<(ProbeFence, alondra_core::model_selection::AccountModelCatalog), String> {
    let (fence, file) = probe_fence(domain, home)?;
    if !file.accounts.accounts(key.provider).iter().any(|account| account.id == key.account && account.enabled) {
        return Err("The account is not connected and enabled".into());
    }
    if alondra_core::program_updates::being_replaced(home, key.provider) {
        return Err(format!("{} is being updated: its models are read when the update ends", key.provider.display_name()));
    }
    let catalog = match key.provider {
        Provider::Codex => {
            let report = Codex::of(domain).ok_or("Codex is not available on this Mac")?.probe(home, key, alondra_core::now_millis())?;
            if !report.signed_in { return Err("Sign in to this Codex account before refreshing its models".into()); }
            if let Some(why) = report.catalog_error { return Err(format!("Native model metadata is unavailable: {why}")); }
            report.catalog
        }
        Provider::Antigravity => crate::antigravity_accounts::read_models(domain, home, &file.accounts, key)?,
        Provider::Claude => {
            let (backend, _) = domain.sdk().ok_or("The Claude SDK host is not available on this Mac")?;
            let hosts = domain.ports().port::<dyn AgentHost>().ok_or("The Claude SDK host is not available on this Mac")?;
            crate::usage_probe::models(&*hosts, backend, home, key)?
        }
    };
    if catalog.models.is_empty() { return Err("This account did not advertise any models".into()); }
    Ok((fence, catalog))
}

/// Checks every account's sign-in now, Antigravity's too, as when the user asks for it.
pub fn check_now(domain: &dyn Runtime, home: &Path) {
    crate::antigravity_accounts::forget_checks(home);
    check(domain, home);
}

/// Checks every account's sign-in and records what it saw.
pub fn check(domain: &dyn Runtime, home: &Path) {
    if check_current(domain, home) == alondra_engine_ports::native_probe::Outcome::Stale {
        domain.live().account_check.notify_one();
    }
}

pub fn check_current(domain: &dyn Runtime, home: &Path) -> alondra_engine_ports::native_probe::Outcome {
    if let Err(why) = migrate_legacy_settings(domain, home) { log!("Provider settings migration needs repair: {why}"); return alondra_engine_ports::native_probe::Outcome::Finished; }
    match probe_fence(domain, home) {
        Ok((fence, file)) => {
            let known = fence.state.accounts.clone();
            let prior_generations: Vec<_> = fence.state.accounts.iter().map(|account| (AccountKey::new(account.provider, account.id.clone()), account.sign_ins)).collect();
            let mut commands = vec![];
            let profiles_version = alondra_core::model_selection::profiles_version(&file.model_profiles);
            if domain.read().state().model_profiles_version != profiles_version {
                commands.push(Command::RecordModelProfiles { profiles: file.model_profiles, version: profiles_version });
            }
            if alondra_domain_model::TrialState::configured_trial(domain.read().state().implementer_trial.as_ref()) != file.implementer_trial.as_ref() {
                commands.push(Command::RecordImplementerTrial { trial: file.implementer_trial });
            }
            let config = file.accounts;
            commands.push(Command::RecordDistribution { policy: config.distribution.policy, move_when_exhausted: config.distribution.move_when_exhausted });
            // A program being overwritten is not started: its accounts stay as they were seen.
            let replaced: Vec<Provider> = Provider::ALL.into_iter().filter(|provider| alondra_core::program_updates::being_replaced(home, *provider)).collect();
            let being_replaced = |provider: Provider| replaced.contains(&provider);
            let kept = |provider: Provider| { let held = being_replaced(provider); known.iter().filter(move |status| held && status.provider == provider).cloned() };
            let claude = config.is_connected(Provider::Claude).then(|| Claude::of(domain)).flatten();
            let mut statuses = if replaced.contains(&Provider::Claude) { kept(Provider::Claude).collect() }
                else { observe(home, claude.as_ref(), &config) };
            let codex = config.is_connected(Provider::Codex).then(|| Codex::of(domain)).flatten();
            let now = alondra_core::now_millis();
            let mut reports = vec![];
            statuses.extend(kept(Provider::Codex));
            for account in config.accounts(Provider::Codex).into_iter().filter(|_| !replaced.contains(&Provider::Codex)) {
                let key = AccountKey::new(Provider::Codex, account.id.clone());
                let mut status = AccountStatus { antigravity: None, provider: Provider::Codex, id: account.id.clone(), name: account.name,
                    state: AccountState::Disabled, native_identity: None, email: None, plan: None, billing: account.billing, sign_ins: 0, profile: None };
                if account.enabled {
                    let folder = alondra_core::accounts::provider_folder(home, &key);
                    let result = if folder.as_ref().is_some_and(|folder| !folder.is_dir()) { Ok(None) }
                        else { codex.as_ref().ok_or_else(|| "Codex is not installed or its account probe is unavailable".to_owned()).and_then(|codex| codex.probe(home, &key, now)).map(Some) };
                    match result {
                        Ok(Some(report)) => {
                            status.state = if report.signed_in && !report.supported_authentication() { AccountState::Unavailable }
                                else if report.signed_in { AccountState::SignedIn } else { AccountState::SignedOut };
                            status.native_identity = report.native_identity();
                            status.email.clone_from(&report.email);
                            status.plan.clone_from(&report.plan);
                            if report.pay_per_use { status.billing = AccountBilling::PayPerUse; }
                            reports.push(report);
                        }
                        Ok(None) => status.state = AccountState::SignedOut,
                        Err(why) => { status.state = AccountState::Unavailable; log!("Codex account {} could not be checked: {why}", key.account); }
                    }
                }
                statuses.push(status);
            }
            let initial = domain.live().initial_account_check_pending.load(std::sync::atomic::Ordering::Acquire);
            let (antigravity, antigravity_found, antigravity_checked) = if replaced.contains(&Provider::Antigravity) {
                (kept(Provider::Antigravity).collect(), vec![], vec![])
            } else {
                crate::antigravity_accounts::observe(domain, home, &config, &known, now, !initial)
            };
            statuses.extend(antigravity);
            let order: Vec<_> = config.ordered_accounts().into_iter().map(|(key, _)| key).collect();
            statuses.sort_by_key(|status| order.iter().position(|key| key.provider == status.provider && key.account == status.id));
            let user_home = Claude::user_home(domain);
            for status in &mut statuses { status.profile = alondra_core::accounts::shown_profile(home, &user_home, &AccountKey::new(status.provider, status.id.clone())); }
            let ended_waits = crate::sign_in_records::ended_waits(domain, home, &fence.state, &statuses);
            commands.push(Command::RecordAccounts { accounts: statuses, reserve: Share::of(config.distribution.reserve) });
            commands.extend(ended_waits);
            commands.push(Command::RecordAccountConfiguration { order, version: version(&config) });
            for report in reports {
                if !report.signed_in { continue; }
                let key = report.catalog.account.clone();
                if report.ordinary_usage_allowed().is_none() { log!("Codex account {} did not say whether ordinary usage is allowed; previous quota evidence is retained", key.account); }
                let reading = report.usage_reading();
                if let Some(why) = report.catalog_error { log!("Codex model metadata could not be refreshed: {why}"); }
                else { commands.push(Command::RecordModelCatalog { catalog: report.catalog }); }
                match reading {
                    Ok(Some(reading)) => commands.push(Command::RecordAccountUsage { provider: key.provider, account: key.account, reading, at: now, day: alondra_daemon_engine_model::local_day(now) }),
                    Ok(None) => {}
                    Err(why) => log!("Codex quota could not be read: {why}"),
                }
            }
            commands.extend(antigravity_found);
            if let Err(why) = publish_current_probe(domain, home, fence, commands) {
                log!("Discarded native account metadata: {why}");
                return alondra_engine_ports::native_probe::Outcome::of(&why);
            }
            crate::antigravity_accounts::remember(home, antigravity_checked);
            correct_crossed_sessions(domain, &known);
            if domain.live().initial_account_check_pending.swap(false, std::sync::atomic::Ordering::AcqRel) {
                crate::usage_probe::follow(domain, alondra_core::now_millis());
                domain.gate().poke();
                if config.is_connected(Provider::Antigravity) { domain.live().account_check.notify_one(); }
            }
            let claude_signed_in = domain.read().state().accounts.iter().any(|account| account.provider == Provider::Claude && account.state == AccountState::SignedIn);
            let version = claude_signed_in.then(|| crate::model_reads::claude_version(domain, home)).flatten();
            let read_with = crate::model_reads::read_with(home);
            let refresh: Vec<_> = domain.read().state().accounts.iter().filter(|account| account.provider == Provider::Claude && account.state == AccountState::SignedIn)
                .filter(|account| {
                    let key = AccountKey::new(account.provider, account.id.clone());
                    prior_generations.iter().find(|(prior, _)| prior == &key).is_none_or(|(_, generation)| *generation != account.sign_ins)
                        || !domain.read().state().model_catalogs.iter().any(|catalog| catalog.account == key)
                        || version.as_ref().is_some_and(|version| read_with.get(&account.id) != Some(version))
                }).map(|account| AccountKey::new(account.provider, account.id.clone())).collect();
            for key in refresh {
                if let Err(why) = refresh_models_current(domain, home, &key) {
                    log!("The connected Claude account's models are not ready: {why}");
                    if alondra_engine_ports::native_probe::Outcome::of(&why) == alondra_engine_ports::native_probe::Outcome::Stale {
                        return alondra_engine_ports::native_probe::Outcome::Stale;
                    }
                }
            }
        }
        Err(why) => log!("accounts not checked: {why}"),
    }
    alondra_engine_ports::native_probe::Outcome::Finished
}

/// Claude accounts `before` showed with another's email and `now` show with their own: their
/// profile answered for the other one, which keeps that email. Each with the email it wore.
fn uncrossed(before: &[AccountStatus], now: &[AccountStatus]) -> Vec<(AccountKey, String)> {
    let email = |status: &AccountStatus| status.email.as_deref().map(str::trim).filter(|email| !email.is_empty()).map(str::to_lowercase);
    let current = |account: &AccountStatus| now.iter().find(|status| status.provider == account.provider && status.id == account.id).and_then(email);
    let claude: Vec<_> = before.iter().filter(|account| account.provider == Provider::Claude).collect();
    claude.iter().filter_map(|account| {
        let worn = email(account)?;
        let owner = claude.iter().any(|other| other.id != account.id && email(other).as_ref() == Some(&worn) && current(other).as_ref() == Some(&worn));
        (owner && current(account).is_some_and(|own| own != worn)).then(|| (AccountKey::new(account.provider, account.id.clone()), worn))
    }).collect()
}

/// While an account answered with another's profile, its sessions recorded that other identity:
/// they ran on it. Their conversations are shared, so they go on, under the account's own identity.
pub fn correct_crossed_sessions(domain: &dyn Runtime, before: &[AccountStatus]) {
    let state = domain.read().state().clone();
    let crossed = uncrossed(before, &state.accounts);
    if crossed.is_empty() { return; }
    let Some(root) = domain.sdk().and_then(|(backend, _)| backend.for_provider(Provider::Claude, domain.home()).ok()).map(|backend| backend.state_root) else { return };
    for (key, worn) in crossed {
        let Some(status) = state.accounts.iter().find(|status| status.provider == key.provider && status.id == key.account) else { continue };
        log!("account {} no longer answers with the identity of another account: its sessions take its own", key.account);
        for task in state.tasks.values().filter(|task| !task.over() && task.provider == key.provider && task.account_key() == key) {
            let Some(stamp) = state.lifecycle_of(&task.id).ok().and_then(|lifecycle| lifecycle.execution().cloned()) else { continue };
            match alondra_daemon_engine_model::NativeAccountIdentity::correct_email(&root.join(stamp.instance().as_str()), &worn, status) {
                Ok(true) => log!("the session of {} now records the identity of account {}", task.id, key.account),
                Ok(false) => {}
                Err(why) => log!("could not correct the identity the session of {} recorded: {why}", task.id),
            }
        }
    }
}

/// Two Claude accounts with one email: one of them answered with the other's profile, and the
/// sessions of the account it really is would be refused. They are checked before any is taken over.
pub fn check_if_crossed(domain: &dyn Runtime) {
    let crossed = {
        let read = domain.read();
        let emails: Vec<_> = read.state().accounts.iter().filter(|account| account.provider == Provider::Claude)
            .filter_map(|account| account.email.as_deref()).map(|email| email.trim().to_lowercase()).filter(|email| !email.is_empty()).collect();
        emails.iter().enumerate().any(|(index, email)| emails[..index].contains(email))
    };
    if crossed { check(domain, domain.home()); }
}

/// Claude never names its native default model, so the orchestrator starts with opus until the
/// user picks another. True when the profile was missing.
fn seed_claude_orchestrator(profiles: &mut alondra_core::model_selection::ModelProfiles) -> bool {
    use alondra_core::model_selection::{ModelCandidate, ModelProfile, RoleModelPolicy};
    let claude = profiles.entry(Provider::Claude).or_default();
    if claude.contains_key(&ModelProfile::Orchestrator) { return false; }
    claude.insert(ModelProfile::Orchestrator, RoleModelPolicy::OrderedCandidates { candidates: vec![ModelCandidate { model: "opus".into(), reasoning_effort: None }] });
    true
}

pub(crate) fn migrate_legacy_settings(domain: &dyn Runtime, home: &Path) -> Result<(), String> {
    let _writing = crate::settings_file::WRITER.lock_or_recover("the settings writer");
    recover_settings(domain, home)?;
    let Some(previous) = crate::domain_store::provider_settings::read_options(home)? else { return Ok(()) };
    let mut file = alondra_core::options::OptionsFile::parse(&previous)?;
    if file.accounts.connected.is_some() { return Ok(()) }
    file.accounts.migrate_legacy();
    seed_claude_orchestrator(&mut file.model_profiles);
    let target = alondra_core::accounts::with_accounts(&previous, &file.accounts)?;
    let target = alondra_core::options::with_model_profiles(&target, &file.model_profiles)?;
    let read = domain.read();
    let statuses = file.accounts.ordered_accounts().into_iter().map(|(key, account)| {
        read.state().accounts.iter().find(|old| old.provider == key.provider && old.id == key.account).cloned()
            .unwrap_or(AccountStatus { antigravity: None, provider: key.provider, id: key.account, name: account.name, state: if account.enabled { AccountState::Unchecked } else { AccountState::Disabled },
                native_identity: None, email: None, plan: None, billing: account.billing, sign_ins: 0, profile: None })
    }).collect();
    let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: read.state().data_epoch.clone(), command_id: format!("provider-settings-migration-{}", alondra_foundation::random_hex(16)).into(),
        expected_revision: 0, command: Command::RecordAccounts { accounts: statuses, reserve: alondra_core::usage::Share::of(file.accounts.distribution.reserve) } };
    drop(read);
    let recorded = vec![Command::RecordAccountConfiguration { order: file.accounts.ordered_accounts().into_iter().map(|(key, _)| key).collect(), version: version(&file.accounts) },
        Command::RecordDistribution { policy: file.accounts.distribution.policy, move_when_exhausted: file.accounts.distribution.move_when_exhausted },
        Command::RecordModelProfiles { profiles: file.model_profiles.clone(), version: alondra_core::model_selection::profiles_version(&file.model_profiles) }];
    crate::settings_projection::apply(domain, home, &Actor::System, envelope, Some(previous), target, recorded).map_err(|why| why.to_string())
}

/// Sets (`secret`) or clears the key of the named Antigravity account `key`: written to its folder
/// through the accounts port, then only that its credential changed is committed as `actor`. When
/// the domain does not commit it, the folder gets back the key it had, so no key is used that the
/// domain never recorded. The next check sees the account with it. The key is in no error, log line
/// or reply. A key is cleared whatever the account's access, so one an account kept before its
/// access changed can still go. Callers hold the account settings, as every change to them does.
pub fn set_credential_authorized(domain: &dyn Runtime, home: &Path, actor: &Actor, key: &AccountKey, secret: Option<alondra_core::antigravity_account::Secret>,
    authorize: impl Fn() -> anyhow::Result<()>) -> Result<(), ChangeRefused>
{
    use alondra_domain_model::DomainError;
    let refuse = |code: &str, message: &str| ChangeRefused::Domain(DomainError::new(code, message));
    if key.provider != Provider::Antigravity { return Err(refuse("invalid_input", "Only an Antigravity account keeps a key of Alondra's")); }
    if key.account.is_default() { return Err(refuse("invalid_input", "The default account is agy's own sign-in: add a named account for a key")); }
    let config = config(home).map_err(|why| ChangeRefused::Store(Refused::Invalid(why)))?;
    if !config.accounts(Provider::Antigravity).iter().any(|account| account.id == key.account) { return Err(refuse("not_found", "The account is no longer listed")); }
    if secret.is_some() && !config.antigravity_settings(&key.account).access.takes_key() { return Err(refuse("invalid_input", "This account signs in with Google and keeps no key")); }
    if let Some(problem) = secret.as_ref().and_then(|secret| alondra_core::antigravity_account::key_problem(secret.expose())) { return Err(refuse("invalid_input", problem)); }
    let read = domain.read();
    let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: read.state().data_epoch.clone(),
        command_id: format!("account-credential-{}", alondra_foundation::random_hex(16)).into(), expected_revision: 0,
        command: Command::RecordAccountCredential { account: key.clone(), set: secret.is_some() } };
    if !read.state().accounts.iter().any(|status| status.provider == key.provider && status.id == key.account && status.antigravity.is_some()) {
        return Err(refuse("not_found", "The account is no longer listed"));
    }
    drop(read);
    authorize().map_err(|_| refuse("forbidden", "device approval was revoked"))?;
    let accounts = domain.ports().accounts();
    let user_home = crate::antigravity_accounts::Antigravity::of(domain).map_or_else(|| Claude::user_home(domain), |agy| agy.user_home);
    accounts.prepare_antigravity(home, key, &crate::antigravity_accounts::Antigravity::shared(&user_home)).map_err(|why| ChangeRefused::Store(Refused::Folder(why)))?;
    let previous = accounts.antigravity_key(home, key);
    accounts.set_antigravity_key(home, key, secret.as_ref()).map_err(|why| ChangeRefused::Store(Refused::Folder(why)))?;
    drop(secret);
    crate::antigravity_accounts::forget(home, key);
    let committed = domain.execute(actor, &envelope, None, || Ok(())).map_err(|why| match why {
        crate::domain_store::StoreError::Domain(why) => ChangeRefused::Domain(why),
        why => ChangeRefused::Store(Refused::Folder(why.to_string())),
    });
    if committed.is_err() {
        let restored = match &previous {
            Ok(previous) => accounts.set_antigravity_key(home, key, previous.as_ref()),
            Err(_) => accounts.set_antigravity_key(home, key, None),
        };
        if let Err(why) = restored { log!("Account {} kept a key its change did not record, and putting the old one back failed: {why}", key.wire_id()); }
        crate::antigravity_accounts::forget(home, key);
    }
    committed.map(|_| ())
}

/// Why a change from Settings was not made.
#[derive(Debug)]
pub enum ChangeRefused {
    /// The change's own rules refuse it.
    Domain(alondra_domain_model::DomainError),
    Store(Refused),
}

/// Makes a change the user asked for from Settings: judged by the guard of its command, written
/// to `options.toml`, recorded in the domain, and the accounts checked again.
pub fn change(domain: &dyn Runtime, home: &Path, actor: &Actor, change: &AccountChange) -> Result<(), ChangeRefused> {
    change_for_provider(domain, home, actor, Provider::Claude, change)
}

pub fn change_for_provider(domain: &dyn Runtime, home: &Path, actor: &Actor, provider: Provider, change: &AccountChange) -> Result<(), ChangeRefused> {
    change_for_provider_authorized(domain, home, actor, provider, change, || Ok(()))
}

pub fn change_for_provider_authorized(domain: &dyn Runtime, home: &Path, actor: &Actor, provider: Provider, change: &AccountChange,
    authorize: impl Fn() -> anyhow::Result<()>) -> Result<(), ChangeRefused>
{
    let current = config(home).map_err(|why| ChangeRefused::Store(Refused::Invalid(why)))?;
    let state = domain.read();
    state.state().guard(actor, &CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: state.state().data_epoch.clone(),
        command_id: "account-change-preflight".into(), expected_revision: state.state().revision, command: Command::ChangeAccounts { provider, change: change.clone() } }).map_err(ChangeRefused::Domain)?;
    drop(state);
    let next = current.changed(provider, change).map_err(|why| ChangeRefused::Store(Refused::Invalid(why)))?;
    replace_configuration_authorized(domain, home, actor, &version(&current), &next, authorize)?;
    if reads_a_sign_in(change) { check(domain, home); } else { domain.live().account_check.notify_one(); }
    Ok(())
}

/// Whether the answer to `change` waits for the accounts to be checked: only a change that brings
/// an account in or back on needs what the checks read. Turning one off, moving, renaming or
/// weighting an account is already recorded when the settings are, and the next check, which
/// the daemon runs on its own at once, tells the rest: the probes can take half a minute, and the
/// screen that asked would wait all that time for nothing.
fn reads_a_sign_in(change: &AccountChange) -> bool {
    matches!(change, AccountChange::Enable { .. } | AccountChange::Add { .. } | AccountChange::Connect)
}

/// Connects `provider` with the session the user signed in to on this Mac with the provider's own
/// tool: only the settings change, then every account is checked. Alondra never signs in.
pub fn connect(domain: &dyn Runtime, home: &Path, actor: &Actor, provider: Provider, authorize: impl Fn() -> anyhow::Result<()>) -> Result<(), ChangeRefused> {
    let current = config(home).map_err(|why| ChangeRefused::Store(Refused::Invalid(why)))?;
    if domain.read().state().account_config_version != version(&current) { check(domain, home); }
    change_for_provider_authorized(domain, home, actor, provider, &AccountChange::Connect, authorize)
}

pub(crate) fn replace_configuration_authorized(domain: &dyn Runtime, home: &Path, actor: &Actor, seen: &str, proposed: &AccountsConfig,
    authorize: impl Fn() -> anyhow::Result<()>) -> Result<(), ChangeRefused>
{
    let _writing = crate::settings_file::WRITER.lock_or_recover("the settings writer");
    recover_settings(domain, home).map_err(|why| ChangeRefused::Store(Refused::Folder(why)))?;
    let previous = crate::domain_store::provider_settings::read_options(home).map_err(|why| ChangeRefused::Store(Refused::Folder(why)))?;
    let file = previous.as_deref().map(alondra_core::options::OptionsFile::parse).transpose().map_err(|why| ChangeRefused::Store(Refused::Invalid(why)))?.unwrap_or_else(alondra_core::options::OptionsFile::fresh);
    let current = file.accounts;
    if version(&current) != seen { return Err(ChangeRefused::Store(Refused::Stale)); }
    let mut next = proposed.clone();
    if next.connected.is_none() && current.connected.is_some() && !current.is_connected(Provider::Claude) && next.claude != current.claude {
        if current.connected_providers().is_empty() && !next.claude.is_empty() { next.connected = Some(vec![Provider::Claude]); }
        else { return Err(ChangeRefused::Store(Refused::Invalid("Update this client before connecting another provider; its legacy configuration cannot change connected providers".into()))); }
    }
    next.preserve_connected_from(&current);
    next.check().map_err(|why| ChangeRefused::Store(Refused::Invalid(why)))?;
    let mut target = alondra_core::accounts::with_accounts(previous.as_deref().unwrap_or_default(), &next).map_err(|why| ChangeRefused::Store(Refused::Invalid(why)))?;
    let mut recorded = vec![];
    let mut profiles = file.model_profiles;
    if !current.is_connected(Provider::Claude) && next.is_connected(Provider::Claude) && seed_claude_orchestrator(&mut profiles) {
        target = alondra_core::options::with_model_profiles(&target, &profiles).map_err(|why| ChangeRefused::Store(Refused::Invalid(why)))?;
        recorded.push(Command::RecordModelProfiles { version: alondra_core::model_selection::profiles_version(&profiles), profiles });
    }
    let state = domain.read();
    let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: state.state().data_epoch.clone(),
        command_id: format!("account-configuration-{}", alondra_foundation::random_hex(16)).into(), expected_revision: 0,
        command: Command::ReplaceAccountConfiguration { accounts: next.to_toml(), expected_config_version: seen.into() } };
    drop(state);
    let claude = (current.is_connected(Provider::Claude) || next.is_connected(Provider::Claude)).then(|| Claude::of(domain)).flatten();
    let codex = (current.is_connected(Provider::Codex) || next.is_connected(Provider::Codex)).then(|| Codex::of(domain)).flatten();
    let user_home = claude.as_ref().map(|claude| claude.user_home.clone()).or_else(|| codex.as_ref().map(|codex| codex.user_home.clone())).unwrap_or_else(|| home.join("unavailable-native-home"));
    let refused = std::cell::RefCell::new(None);
    let removed = std::cell::RefCell::new(Leftovers::default());
    let result = crate::settings_projection::apply_authorized(domain, home, actor, envelope, previous, target, recorded, authorize, |state| {
        match prepare_account_changes(&*domain.ports().accounts(), home, &user_home, claude.as_ref(), codex.as_ref(), &current, &next, &working_keys(state)) {
            Ok(keys) => { *removed.borrow_mut() = keys; Ok(()) }
            Err(why) => { let message = format!("{why:?}"); *refused.borrow_mut() = Some(why); Err(crate::domain_store::StoreError::Storage(anyhow::anyhow!(message))) }
        }
    });
    if let Some(refused) = refused.into_inner() { return Err(ChangeRefused::Store(refused)); }
    match result {
        Ok(()) => { cleanup_account_folders(&*domain.ports().accounts(), home, &removed.into_inner()); Ok(()) }
        Err(crate::domain_store::StoreError::Domain(why)) => Err(ChangeRefused::Domain(why)),
        Err(crate::domain_store::StoreError::Storage(why)) => Err(ChangeRefused::Store(Refused::Folder(format!("{why:#}")))),
    }
}

pub(crate) fn set_order(domain: &dyn Runtime, home: &Path, actor: &Actor, order: &[AccountKey], expected_config_version: &str) -> Result<(), ChangeRefused> {
    set_order_authorized(domain, home, actor, order, expected_config_version, || Ok(()))
}

pub fn set_order_authorized(domain: &dyn Runtime, home: &Path, actor: &Actor, order: &[AccountKey], expected_config_version: &str, authorize: impl Fn() -> anyhow::Result<()>) -> Result<(), ChangeRefused> {
    let _writing = crate::settings_file::WRITER.lock_or_recover("the settings writer");
    recover_settings(domain, home).map_err(|why| ChangeRefused::Store(Refused::Folder(why)))?;
    let previous = crate::domain_store::provider_settings::read_options(home).map_err(|why| ChangeRefused::Store(Refused::Folder(why)))?;
    let file = previous.as_deref().map(alondra_core::options::OptionsFile::parse).transpose().map_err(|why| ChangeRefused::Store(Refused::Invalid(why)))?.unwrap_or_else(alondra_core::options::OptionsFile::fresh);
    let current = file.accounts;
    if version(&current) != expected_config_version { return Err(ChangeRefused::Store(Refused::Stale)); }
    let mut next = current.clone();
    next.set_order(order.to_vec()).map_err(|why| ChangeRefused::Store(Refused::Invalid(why)))?;
    let target = alondra_core::accounts::with_accounts(previous.as_deref().unwrap_or_default(), &next).map_err(|why| ChangeRefused::Store(Refused::Invalid(why)))?;
    let command = Command::SetAccountOrder { order: order.to_vec(), expected_config_version: expected_config_version.into() };
    apply_settings_authorized(domain, home, actor, command, previous, target, vec![Command::RecordAccountConfiguration { order: order.to_vec(), version: version(&next) }], authorize)
}

pub(crate) fn set_model_profile(domain: &dyn Runtime, home: &Path, actor: &Actor, provider: Provider, profile: alondra_core::model_selection::ModelProfile,
    policy: &alondra_core::model_selection::RoleModelPolicy, expected_config_version: &str) -> Result<(), ChangeRefused>
{
    set_model_profile_authorized(domain, home, actor, provider, profile, policy, expected_config_version, || Ok(()))
}

#[allow(clippy::too_many_arguments)]
pub fn set_model_profile_authorized(domain: &dyn Runtime, home: &Path, actor: &Actor, provider: Provider, profile: alondra_core::model_selection::ModelProfile,
    policy: &alondra_core::model_selection::RoleModelPolicy, expected_config_version: &str, authorize: impl Fn() -> anyhow::Result<()>) -> Result<(), ChangeRefused>
{
    let _writing = crate::settings_file::WRITER.lock_or_recover("the settings writer");
    recover_settings(domain, home).map_err(|why| ChangeRefused::Store(Refused::Folder(why)))?;
    let previous = crate::domain_store::provider_settings::read_options(home).map_err(|why| ChangeRefused::Store(Refused::Folder(why)))?;
    let mut file = previous.as_deref().map(alondra_core::options::OptionsFile::parse).transpose().map_err(|why| ChangeRefused::Store(Refused::Invalid(why)))?.unwrap_or_else(alondra_core::options::OptionsFile::fresh);
    if alondra_core::model_selection::profiles_version(&file.model_profiles) != expected_config_version { return Err(ChangeRefused::Store(Refused::Stale)); }
    file.model_profiles.entry(provider).or_default().insert(profile, policy.clone());
    let target = alondra_core::options::with_model_profiles(previous.as_deref().unwrap_or_default(), &file.model_profiles).map_err(|why| ChangeRefused::Store(Refused::Invalid(why)))?;
    let command = Command::SetModelProfile { provider, profile, policy: policy.clone(), expected_config_version: expected_config_version.into() };
    apply_settings_authorized(domain, home, actor, command, previous, target, vec![], authorize)
}

#[allow(clippy::too_many_arguments)]
fn apply_settings_authorized(domain: &dyn Runtime, home: &Path, actor: &Actor, command: Command, previous: Option<String>, target: String, recorded: Vec<Command>, authorize: impl Fn() -> anyhow::Result<()>) -> Result<(), ChangeRefused> {
    let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: domain.read().state().data_epoch.clone(),
        command_id: format!("provider-settings-{}", alondra_foundation::random_hex(16)).into(), expected_revision: 0, command };
    crate::settings_projection::apply_authorized(domain, home, actor, envelope, previous, target, recorded, authorize, |_| Ok(())).map_err(|why| match why {
        crate::domain_store::StoreError::Domain(why) => ChangeRefused::Domain(why),
        why => ChangeRefused::Store(Refused::Folder(why.to_string())),
    })
}

pub(crate) fn recover_settings(domain: &dyn Runtime, home: &Path) -> Result<(), String> {
    crate::settings_projection::recover(domain, home).map_err(|why| format!("Could not reconcile the settings change: {why:#}"))
}

/// Checks the accounts when the daemon starts, then every ten minutes, and at once when Claude
/// answered or refused a sign-in while no account had a session.
pub async fn run(domain: Arc<dyn Runtime>, home: PathBuf) {
    loop {
        alondra_engine_ports::native_probe::retry(|| {
            let (checking, at) = (domain.clone(), home.clone());
            async move {
                alondra_core::clock::spawn_blocking(move || check_current(&*checking, &at)).await.unwrap_or_else(|_| {
                    log!("the accounts check stopped");
                    alondra_engine_ports::native_probe::Outcome::Finished
                })
            }
        }).await;
        tokio::select! {
            () = clock::sleep(CHECK_EVERY) => {}
            () = domain.live().account_check.notified() => {}
        }
    }
}

/// Ends what older daemons left of a Codex device sign-in: Alondra no longer signs in, so an
/// unfinished one is recorded as failed, and a credential it was publishing, or its staging
/// folder, is removed. The provider's own session stays as it is.
pub fn end_abandoned_sign_ins(domain: &dyn Runtime) {
    let logins = domain.read().state().account_logins.clone();
    let codex = (!logins.is_empty()).then(|| Codex::of(domain)).flatten();
    for login in logins {
        if let Some(codex) = &codex { codex.accounts.recover_codex_sign_in(&codex.profile(domain.home(), &login.account), &login.attempt); }
        if !login.phase.active() { continue; }
        let ended = alondra_domain_model::AccountLogin { phase: alondra_domain_model::AccountLoginPhase::Failed, challenge: None,
            error: Some("Sign-in was interrupted; the previous session was preserved".into()), ..login };
        let read = domain.read();
        let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: read.state().data_epoch.clone(),
            command_id: format!("account-login-{}", alondra_foundation::random_hex(16)).into(), expected_revision: read.state().revision, command: Command::RecordAccountLogin { login: ended } };
        drop(read);
        if let Err(why) = domain.execute_as_system(envelope) { log!("could not close an unfinished Codex sign-in: {why}"); }
    }
    domain.ports().accounts().clear_sign_in_staging(&domain.home().join("account-sign-ins"));
}

/// What the user is told about moving a node to another account when its own reaches its limit.
pub(crate) fn move_risk(lang: Lang) -> &'static str {
    match lang {
        Lang::Es => "Anthropic no dice si cambiar de cuenta al llegar al límite está permitido.",
        Lang::En => "Anthropic doesn't say whether switching accounts when one reaches its limit is allowed.",
    }
}

pub fn read(domain: &dyn Runtime, home: &Path, lang: Lang) -> Reply {
    let config = match config(home) {
        Ok(config) => config,
        Err(why) => return Reply { status: StatusCode::INTERNAL_SERVER_ERROR, body: json!({"error": "file", "message": why}) },
    };
    let seen = domain.read().state().accounts.clone();
    let user_home = Claude::user_home(domain);
    let accounts: Vec<_> = config
        .ordered_accounts()
        .into_iter()
        .map(|(key, account)| {
            let status = seen.iter().find(|s| s.provider == key.provider && s.id == account.id);
            let state = match status {
                Some(status) if account.enabled && status.state == AccountState::Disabled => AccountState::Unchecked,
                Some(status) => status.state,
                None if account.enabled => AccountState::Unchecked,
                None => AccountState::Disabled,
            };
            json!({
                "provider": key.provider, "id": account.id, "name": account.name, "enabled": account.enabled,
                "default": account.id.is_default(), "billing": account.billing, "state": state,
                "email": status.and_then(|s| s.email.clone()), "plan": status.and_then(|s| s.plan.clone()),
                "profile": alondra_core::accounts::shown_profile(home, &user_home, &key),
                "antigravity": status.and_then(|s| s.antigravity.clone()),
            })
        })
        .collect();
    let moving = json!({"on": config.distribution.move_when_exhausted, "risk": move_risk(lang)});
    let read = domain.read();
    Reply { status: StatusCode::OK, body: json!({"version": version(&config), "config": config, "accounts": accounts, "move_when_exhausted": moving, "supported_providers": Provider::ALL, "data_epoch": read.state().data_epoch, "revision": read.state().revision}) }
}

pub fn for_client(mut reply: Reply, provider_accounts: bool) -> Reply {
    if provider_accounts || reply.status != StatusCode::OK { return reply; }
    if let Some(config) = reply.body.get_mut("config").and_then(serde_json::Value::as_object_mut) {
        config.remove("connected");
        config.remove("codex");
        config.remove("antigravity");
        if let Some(distribution) = config.get_mut("distribution").and_then(serde_json::Value::as_object_mut) { distribution.remove("order"); }
    }
    if let Some(rows) = reply.body.get_mut("accounts").and_then(serde_json::Value::as_array_mut) {
        rows.retain(|row| row["provider"] == "claude");
    }
    if let Some(object) = reply.body.as_object_mut() { object.remove("supported_providers"); }
    reply
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    version: String,
    accounts: AccountsConfig,
}

/// Replaces the `[accounts]` section with the one a client sent, if it saw the current one. A new
/// account links the `~/.claude` of the HOME the nodes' Claude runs in.
pub fn write(domain: &dyn Runtime, home: &Path, body: &serde_json::Value, lang: Lang) -> Reply {
    write_authorized(domain, home, &Actor::User { user_id: "local-user".into() }, body, lang, || Ok(()))
}

pub(crate) fn write_authorized(domain: &dyn Runtime, home: &Path, actor: &Actor, body: &serde_json::Value, lang: Lang, authorize: impl Fn() -> anyhow::Result<()>) -> Reply {
    let change = match serde_json::from_value::<Change>(body.clone()) {
        Ok(change) => change,
        Err(e) => return Refused::Invalid(e.to_string()).reply(lang),
    };
    let original = match config(home) { Ok(config) => config, Err(why) => return Refused::Invalid(why).reply(lang) };
    if version(&original) != change.version { return Refused::Stale.reply(lang); }
    check(domain, home);
    let current = match config(home) { Ok(config) => config, Err(why) => return Refused::Invalid(why).reply(lang) };
    let mut expected_migration = original.clone(); if original.connected.is_none() { expected_migration.migrate_legacy(); }
    if current != original && current != expected_migration { return Refused::Stale.reply(lang); }
    if let Err(refused) = replace_configuration_authorized(domain, home, actor, &version(&current), &change.accounts, authorize) {
        return match refused {
            ChangeRefused::Store(refused) => refused.reply(lang),
            ChangeRefused::Domain(error) => Reply { status: StatusCode::CONFLICT, body: json!({"error": error.code, "message": error.message}) },
        };
    }
    check(domain, home);
    read(domain, home, lang)
}

/// The accounts the open tasks' executions run on.
fn working_keys(state: &alondra_domain_model::DomainState) -> Vec<AccountKey> {
    state.tasks.values().filter(|task| !task.over()).map(|task| task.account_key()).collect()
}

#[derive(Debug, PartialEq)]
pub enum Refused {
    Invalid(String),
    Stale,
    /// Open tasks still run on the account, by its name.
    InUse(String),
    Folder(String),
    SignOut(String),
}

impl Refused {
    pub fn message(self, lang: Lang) -> String {
        self.reply(lang).body["message"].as_str().unwrap_or_default().to_owned()
    }

    fn reply(self, lang: Lang) -> Reply {
        let es = lang == Lang::Es;
        let (status, code, message) = match self {
            Refused::Invalid(why) => (StatusCode::UNPROCESSABLE_ENTITY, "invalid_input", why),
            Refused::Stale => (StatusCode::CONFLICT, "stale", if es {
                "Las cuentas cambiaron mientras tanto: vuelve a intentarlo.".to_owned()
            } else {
                "The accounts changed in the meantime: try again.".to_owned()
            }),
            Refused::InUse(name) => (StatusCode::CONFLICT, "account_in_use", if es {
                format!("Aún hay tareas abiertas que trabajan con {name}: quítala cuando terminen.")
            } else {
                format!("Open tasks still run on {name}: remove it once they are done.")
            }),
            Refused::Folder(why) => (StatusCode::INTERNAL_SERVER_ERROR, "cannot_create", if es {
                format!("No se pudo preparar la cuenta: {why}")
            } else {
                format!("Couldn't prepare the account: {why}")
            }),
            Refused::SignOut(why) => (StatusCode::UNPROCESSABLE_ENTITY, "sign_out_failed", if es {
                format!("No se pudo cerrar la sesión de la cuenta, así que sigue: {why}")
            } else {
                format!("Couldn't sign the account out, so it stays: {why}")
            }),
        };
        Reply { status, body: json!({"error": code, "message": message}) }
    }
}

/// Writes `next` over the section `seen` names: prepares the folder of each account it adds,
/// signs out each one it takes away and deletes its folder once the file no longer names it. An
/// account open tasks still run on (`working`) is not taken away.
pub fn store(accounts: &dyn Accounts, home: &Path, user_home: &Path, claude: Option<&Claude>, seen: &str, next: &AccountsConfig, working: &[AccountId]) -> Result<(), Refused> {
    let working: Vec<_> = working.iter().cloned().map(|account| AccountKey::new(Provider::Claude, account)).collect();
    store_provider(accounts, home, user_home, claude, None, seen, next, &working)
}

/// What a change leaves to do once `options.toml` holds it: the folders of the accounts it took
/// away, and the keys of the Antigravity accounts whose access changed: a Gemini API key and an
/// Agent Platform key are not the same key, and a Google sign-in takes none.
#[derive(Default)]
struct Leftovers { removed: Vec<AccountKey>, keyless: Vec<AccountKey> }

fn prepare_account_changes(accounts: &dyn Accounts, home: &Path, user_home: &Path, claude: Option<&Claude>, codex: Option<&Codex>, current: &AccountsConfig, next: &AccountsConfig, working: &[AccountKey]) -> Result<Leftovers, Refused> {
    let ids = |config: &AccountsConfig| -> Vec<AccountKey> { Provider::ALL.into_iter().flat_map(|provider| config.listed(provider).into_owned().into_iter().filter(|account| !account.id.is_default()).map(move |account| AccountKey::new(provider, account.id))).collect() };
    let (before, after) = (ids(&current), ids(&next));
    let shared = claude_account::config_folder(claude.and_then(Claude::default_profile).as_deref(), user_home);
    for id in after.iter().filter(|id| !before.contains(id)) {
        match id.provider {
            Provider::Claude => { accounts.prepare_claude(home, &id.account, &shared).map_err(|e| Refused::Folder(e.to_string()))?; }
            Provider::Codex => { accounts.prepare_codex(home, id).map_err(Refused::Folder)?; }
            Provider::Antigravity => {
                accounts.remove_antigravity(home, id).map_err(|e| Refused::Folder(e.to_string()))?;
                accounts.prepare_antigravity(home, id, &crate::antigravity_accounts::Antigravity::shared(user_home)).map_err(Refused::Folder)?;
            }
        }
    }
    let keyless = after.iter().filter(|id| id.provider == Provider::Antigravity && before.contains(id) && {
        let (was, will) = (current.antigravity_settings(&id.account).access, next.antigravity_settings(&id.account).access);
        was.takes_key() && was != will
    }).cloned().collect();
    let removed: Vec<AccountKey> = before.iter().filter(|id| !after.contains(id)).cloned().collect();
    if let Some(busy) = removed.iter().find(|id| working.contains(*id)) {
        let name = current.find(busy.provider, busy.account.as_str()).map_or_else(|| busy.wire_id(), |account| account.name);
        return Err(Refused::InUse(name));
    }
    for id in &removed {
        match id.provider {
            Provider::Claude => sign_out(home, claude, &id.account)?,
            Provider::Codex => sign_out_codex(home, codex, id)?,
            Provider::Antigravity => {}
        }
    }
    Ok(Leftovers { removed, keyless })
}

fn cleanup_account_folders(accounts: &dyn Accounts, home: &Path, leftovers: &Leftovers) {
    for id in &leftovers.keyless {
        if let Err(why) = accounts.set_antigravity_key(home, id, None) { log!("Account {} no longer takes a key, but its key file needs cleanup: {why}", id.wire_id()); }
    }
    for id in &leftovers.removed {
        let deleted = match id.provider {
            Provider::Claude => accounts.remove_claude(home, &id.account),
            Provider::Codex => accounts.remove_codex(home, id),
            Provider::Antigravity => accounts.remove_antigravity(home, id),
        };
        if let Err(why) = deleted { log!("Account {} is no longer registered, but its private folder needs cleanup: {why}", id.wire_id()); }
    }
}

fn store_provider(accounts: &dyn Accounts, home: &Path, user_home: &Path, claude: Option<&Claude>, codex: Option<&Codex>, seen: &str, next: &AccountsConfig, working: &[AccountKey]) -> Result<(), Refused> {
    let current = config(home).map_err(Refused::Invalid)?;
    if version(&current) != seen {
        return Err(Refused::Stale);
    }
    let mut next = next.clone();
    next.preserve_connected_from(&current);
    next.check().map_err(Refused::Invalid)?;
    if !next.any_enabled_globally() {
        return Err(Refused::Invalid("At least one account stays on".into()));
    }
    let leftovers = prepare_account_changes(accounts, home, user_home, claude, codex, &current, &next, working)?;
    let file = alondra_core::options::path_in(home);
    let original = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(Refused::Folder(format!("{}: {e}", file.display()))),
    };
    let text = alondra_core::accounts::with_accounts(&original, &next).map_err(Refused::Invalid)?;
    crate::settings_file::replace(&file, text.as_bytes()).map_err(|e| Refused::Folder(format!("{}: {e}", file.display())))?;
    cleanup_account_folders(accounts, home, &leftovers);
    Ok(())
}

fn sign_out_codex(home: &Path, codex: Option<&Codex>, key: &AccountKey) -> Result<(), Refused> {
    let Some(folder) = alondra_core::accounts::provider_folder(home, key).filter(|folder| folder.is_dir()) else { return Ok(()) };
    if !folder.join("auth.json").is_file() { return Ok(()); }
    let codex = codex.ok_or_else(|| Refused::SignOut("Codex is not available on this Mac".into()))?;
    let mut command = codex.command(Some(&folder));
    command.arg("logout");
    let output = codex.hosts.run(ProbeRun { command, input: Vec::new(), timeout: None }).map_err(|why| Refused::SignOut(why.to_string()))?;
    if !output.success { return Err(Refused::SignOut("Codex could not sign out the selected account".into())); }
    Ok(())
}

/// Ends the sign-in of an account about to be removed. One never signed in needs nothing.
fn sign_out(home: &Path, claude: Option<&Claude>, id: &AccountId) -> Result<(), Refused> {
    let Some(folder) = alondra_core::accounts::folder(home, id).filter(|folder| folder.is_dir()) else { return Ok(()) };
    let claude = claude.ok_or_else(|| Refused::SignOut("Claude Code is not available on this Mac".into()))?;
    let seen = claude.status(Some(&folder)).map_err(Refused::SignOut)?;
    if seen.logged_in {
        claude.logout(&folder).map_err(Refused::SignOut)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "accounts_fixtures.rs"]
pub mod fixtures;
#[cfg(test)]
#[path = "accounts_tests.rs"]
mod tests;
