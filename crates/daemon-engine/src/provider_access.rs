//! When to probe a provider for the tasks it holds through the Agent SDK. While its API fails, one
//! held task goes on now and then. A task an account's usage limit holds goes on only on an event:
//! the reset time its provider gave passes, or a reading of that account measured after the latest
//! refusal shows room. Of the tasks one account holds, the oldest goes on first; its answer lets
//! the rest go on, and a refusal holds them again. A sign-in is probed by the user's answer to its
//! card, never here.
use alondra_core::clock;
use alondra_engine_ports::Runtime;
use alondra_core::accounts::{AccountId, AccountKey, AccountState, AccountBilling, Provider};
use alondra_core::usage::{AccountUsage, Share};
use alondra_domain_model::{
    Command, CommandEnvelope, DomainState, InteractionId, Millis, OUTAGE_PROBE, PROTOCOL_VERSION, ProviderHeld, ProviderHold,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

/// A wait the schedule probes: the API, or one account's usage limit.
type Wait = (Provider, ProviderHold, Option<AccountId>);

/// What a look at the holds needs of the committed state.
pub(crate) struct Facts<'a> {
    pub held: &'a [ProviderHeld],
    pub state: &'a DomainState,
    /// When each usage hold's card was raised: the refusal it waits on.
    pub refused: &'a BTreeMap<InteractionId, Millis>,
}

#[derive(Default)]
pub(crate) struct Schedule {
    /// Since when each wait on an API has gone without a probe.
    outage: BTreeMap<Wait, Millis>,
    /// When each usage wait last sent a task on: only what came after counts again.
    sent: BTreeMap<Wait, Millis>,
}

impl Schedule {
    /// The waits to probe at `now`, and when to look next, if a time says so. A wait no task is held
    /// on any more is forgotten.
    pub(crate) fn due(&mut self, facts: &Facts<'_>, now: Millis) -> (Vec<Wait>, Option<Millis>) {
        let mut waits: BTreeMap<Wait, Vec<&ProviderHeld>> = BTreeMap::new();
        for held in facts.held.iter().filter(|held| held.hold != ProviderHold::SignedOut) {
            waits.entry(held.waits_for()).or_default().push(held);
        }
        self.outage.retain(|wait, _| waits.contains_key(wait));
        self.sent.retain(|wait, _| waits.contains_key(wait));
        let probing = facts.state.probing();
        let mut due = vec![];
        let mut next: Option<Millis> = None;
        let mut look = |at: Millis| next = Some(next.map_or(at, |next: Millis| next.min(at)));
        for (wait, waiting) in waits {
            if wait.1 == ProviderHold::Usage {
                let reset = self.usage_due(&wait, &waiting, facts, &probing, now);
                match reset {
                    UsageDue::Now => {
                        self.sent.insert(wait.clone(), now);
                        due.push(wait);
                    }
                    UsageDue::At(at) => look(at),
                    UsageDue::OnAnEvent => {}
                }
                continue;
            }
            let at = *self.outage.entry(wait.clone()).or_insert(now) + OUTAGE_PROBE;
            if at <= now {
                self.outage.insert(wait.clone(), now);
                due.push(wait);
                look(now + OUTAGE_PROBE);
            } else {
                look(at);
            }
        }
        (due, next)
    }

    fn usage_due(&self, wait: &Wait, waiting: &[&ProviderHeld], facts: &Facts<'_>, probing: &BTreeSet<Wait>, now: Millis) -> UsageDue {
        let Some(account) = wait.2.clone() else { return UsageDue::OnAnEvent };
        let refused = waiting.iter().filter_map(|held| facts.refused.get(&held.card)).copied().max();
        let Some(refused) = refused else { return UsageDue::OnAnEvent };
        let sent = self.sent.get(wait).copied();
        if sent.is_some_and(|sent| sent > refused) && probing.contains(wait) {
            return UsageDue::OnAnEvent;
        }
        let reset = waiting.iter().filter_map(|held| held.resets_at)
            .filter_map(|seconds| Millis::try_from(seconds).ok()?.checked_mul(1000))
            .filter(|reset| *reset > refused && sent.is_none_or(|sent| sent < *reset))
            .max();
        if reset.is_some_and(|reset| reset <= now) {
            return UsageDue::Now;
        }
        let after = sent.map_or(refused, |sent| sent.max(refused));
        if has_room(facts.state, &AccountKey::new(wait.0, account), after, now) {
            return UsageDue::Now;
        }
        reset.map_or(UsageDue::OnAnEvent, UsageDue::At)
    }

    /// A probe that sent no task on counts only what comes after it ended.
    pub(crate) fn unanswered(&mut self, wait: &Wait, at: Millis) {
        if let Some(sent) = self.sent.get_mut(wait) {
            *sent = (*sent).max(at);
        }
    }
}

enum UsageDue {
    Now,
    At(Millis),
    OnAnEvent,
}

/// Whether a reading of `key` measured after `after` shows its meter has room at `now`.
fn has_room(state: &DomainState, key: &AccountKey, after: Millis, now: Millis) -> bool {
    let Some(usage) = state.account_usage.iter().find(|usage| usage.provider == key.provider && usage.account == key.account) else { return false };
    if usage.plan_exhausted(now) {
        return false;
    }
    if key.provider == Provider::Codex {
        return native_capacity_for_existing(state, key, after.saturating_add(1));
    }
    meter_shows_room(usage, after, now)
}

/// Every Claude session and week measured after `after` has room, whatever it says of its reset;
/// of Antigravity, whose groups of models run out apart, one of the groups.
fn meter_shows_room(usage: &AccountUsage, after: Millis, now: Millis) -> bool {
    use alondra_core::usage::WindowKind;
    let fresh = usage.windows.iter().filter(|window| window.measured_at > after).map(|window| &window.reading);
    let open = |reading: &alondra_core::usage::WindowReading| !reading.exhausted && reading.used < Share::FULL;
    if usage.provider == Provider::Antigravity {
        return fresh.filter(|reading| reading.kind.antigravity_pool().is_some())
            .any(|reading| open(reading) && reading.resets_at.is_none_or(|reset| reset > now));
    }
    let mut plan = fresh.filter(|reading| matches!(reading.kind, WindowKind::Session | WindowKind::Weekly)).peekable();
    plan.peek().is_some() && plan.all(open)
}

/// When each usage hold's card was raised, from the commit that raised it.
fn refusals(domain: &dyn Runtime, state: &DomainState, held: &[ProviderHeld]) -> BTreeMap<InteractionId, Millis> {
    let orders: Vec<(&InteractionId, u64)> = held.iter()
        .filter(|held| held.hold == ProviderHold::Usage)
        .filter_map(|held| Some((&held.card, state.interactions.get(&held.card)?.order)))
        .collect();
    let revisions: Vec<_> = orders.iter().map(|(_, order)| *order).collect();
    match domain.live_read().revision_times(&revisions) {
        Ok(times) => orders.into_iter().filter_map(|(card, order)| Some((card.clone(), *times.get(&order)?))).collect(),
        Err(why) => {
            log!("could not read when the usage limits refused their tasks: {why}");
            BTreeMap::new()
        }
    }
}

pub async fn run(domain: Arc<dyn Runtime>) {
    let mut changes = domain.subscribe();
    let mut schedule = Schedule::default();
    loop {
        let now = alondra_core::now_millis();
        let read = domain.read();
        let held = read.state().claude_held();
        let refused = refusals(&*domain, read.state(), &held);
        let (due, next) = schedule.due(&Facts { held: &held, state: read.state(), refused: &refused }, now);
        drop(read);
        for wait in due {
            let (provider, hold, account) = wait.clone();
            let sent = if provider == Provider::Claude { probe(&*domain, hold, account) }
            else {
                let domain=domain.clone();
                alondra_core::clock::spawn_blocking(move || probe_for(&*domain,provider,hold,account)).await.unwrap_or_else(|_| { log!("the provider metadata probe stopped"); false })
            };
            if !sent {
                schedule.unanswered(&wait, alondra_core::now_millis());
            }
        }
        match next {
            Some(at) => tokio::select! {
                _ = changes.changed() => {}
                _ = clock::sleep(Duration::from_millis(u64::try_from(at - now).unwrap_or(0))) => {}
            },
            None => {
                if changes.changed().await.is_err() {
                    return;
                }
            }
        }
    }
}

pub fn probe(domain: &dyn Runtime, hold: ProviderHold, account: Option<AccountId>) -> bool {
    probe_for(domain,Provider::Claude,hold,account)
}

pub(crate) fn native_capacity_ready(state: &alondra_domain_model::DomainState, key: &AccountKey, since: Millis) -> bool {
    if !state.accounts.iter().any(|account| account.provider==key.provider && account.id==key.account && account.state==AccountState::SignedIn && !matches!(account.billing,AccountBilling::PayPerUse)) { return false; }
    if !alondra_core::usage::eligible_account_keys(std::slice::from_ref(key),&state.accounts,&state.account_usage,since).contains(key) { return false; }
    native_capacity_for_existing(state, key, since)
}

/// Window evidence only: the current-task probe supplies native identity and original billing authority.
pub(crate) fn native_capacity_for_existing(state: &alondra_domain_model::DomainState, key: &AccountKey, since: Millis) -> bool {
    if key.provider != Provider::Codex { return false; }
    let Some(usage) = state.account_usage.iter().find(|usage| usage.provider == key.provider && usage.account == key.account) else { return false; };
    if usage.plan_exhausted_until(since).is_some() { return false; }
    let fresh: Vec<_> = usage.windows.iter().filter(|window| window.measured_at >= since && !window.reading.kind.is_native_limit_marker()).map(|window| window.reading.clone()).collect();
    alondra_core::usage::clears_native_limit(&fresh, since)
}

pub(crate) fn probe_for(domain: &dyn Runtime, provider: Provider, hold: ProviderHold, account: Option<AccountId>) -> bool {
    if provider == Provider::Codex {
        let read = domain.read();
        let candidate = read.state().claude_held().into_iter()
            .filter(|held| held.provider == provider && held.hold == hold && account.as_ref().is_none_or(|account| held.account == *account))
            .min_by_key(|held| read.state().interactions.get(&held.card).map(|card| card.order));
        let Some(candidate) = candidate else { return false; };
        drop(read);
        return match crate::accounts::probe_current_codex(domain, &candidate.task, Some(hold)) {
            Ok(true) => { log!("continuing {} on its existing Codex account after its native metadata probe", candidate.task); true }
            Ok(false) => false,
            Err(why) => { log!("the current Codex task's metadata probe could not recover it: {why}"); false }
        };
    }
    let state = domain.read();
    let named = account.as_ref().map_or_else(String::new, |account| format!("-{account}"));
    let envelope = CommandEnvelope {
        protocol_version: PROTOCOL_VERSION,
        data_epoch: state.state().data_epoch.clone(),
        command_id: format!("probe-{provider:?}-{hold:?}{named}-{}", state.state().revision).to_lowercase().as_str().into(),
        expected_revision: state.state().revision,
        command: Command::ProbeClaudeAccess { provider, hold, account: account.clone() },
    };
    match domain.execute_as_system(envelope) {
        Ok(_) => { log!("continuing one task held on {provider:?} after its metadata probe ({hold:?}{named})"); true }
        Err(error) => { log!("could not probe {provider:?} ({hold:?}{named}): {error}"); false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_probe_requires_fresh_positive_native_capacity_not_only_a_sign_in() {
        use alondra_core::accounts::AccountStatus;
        use alondra_core::usage::{AccountUsage,UsageWindow,WindowReading,WindowKind,Share};
        let key=AccountKey::native(Provider::Codex); let mut state=alondra_domain_model::DomainState::new("epoch");
        state.accounts.push(AccountStatus { antigravity: None,provider:key.provider,id:key.account.clone(),name:"Personal".into(),state:AccountState::SignedIn,email:None,plan:None,billing:AccountBilling::default(),sign_ins: 0, profile: None,native_identity:None});
        assert!(!native_capacity_ready(&state,&key,100));
        let window=|name:&str|UsageWindow {measured_at:100,reading:WindowReading {kind:WindowKind::Other(format!("codex:account:{name}:300")),used:Share::NONE,resets_at:Some(200),exhausted:false}};
        state.account_usage.push(AccountUsage {provider:key.provider,account:key.account.clone(),plan:None,day_start:None,windows:vec![window("primary")]});
        assert!(native_capacity_ready(&state,&key,100),"a plan that reports only one window proves capacity with it");
        state.account_usage[0].windows.push(UsageWindow {reading:WindowReading {exhausted:true,..window("secondary").reading},..window("secondary")});
        assert!(!native_capacity_ready(&state,&key,100),"one exhausted account-wide window holds the account");
        state.account_usage[0].windows[1]=window("secondary");
        assert!(native_capacity_ready(&state,&key,100)); assert!(!native_capacity_ready(&state,&key,101),"old capacity is not a new metadata proof");
        state.account_usage[0].windows.push(UsageWindow {measured_at:100,reading:WindowReading {kind:WindowKind::Other("codex:account:limit".into()),used:Share::NONE,resets_at:None,exhausted:true}});
        assert!(!native_capacity_ready(&state,&key,100),"an unknown-reset limit remains authoritative until recovery cleared it");
    }

    #[test]
    fn existing_capacity_evidence_does_not_invent_new_work_or_paid_authority() {
        use alondra_core::accounts::AccountStatus;
        use alondra_core::usage::{AccountUsage, Share, UsageWindow, WindowKind, WindowReading};
        let key = AccountKey::native(Provider::Codex);
        let mut state = alondra_domain_model::DomainState::new("epoch");
        state.accounts.push(AccountStatus { antigravity: None, provider: key.provider, id: key.account.clone(), name: "Personal".into(),
            state: AccountState::Disabled, email: Some("same@example.invalid".into()), plan: None, billing: AccountBilling::default(), sign_ins: 0, profile: None, native_identity: None });
        let window = |name: &str| UsageWindow { measured_at: 100, reading: WindowReading { kind: WindowKind::Other(format!("codex:account:{name}:300")),
            used: Share::NONE, resets_at: Some(200), exhausted: false } };
        state.account_usage.push(AccountUsage { provider: key.provider, account: key.account.clone(), windows: vec![window("primary"), window("secondary")], plan: None, day_start: None });
        assert!(native_capacity_for_existing(&state, &key, 100), "capacity is separate from the disabled new-work policy");
        assert!(!native_capacity_ready(&state, &key, 100), "metadata alone never enables new work");
        state.accounts[0].billing = AccountBilling::PayPerUse;
        assert!(native_capacity_for_existing(&state, &key, 100), "this is capacity evidence, never a paid grant");
        assert!(!native_capacity_ready(&state, &key, 100));
        assert!(!native_capacity_for_existing(&state, &key, 101), "the existing task still needs a fresh probe");
    }
}

#[cfg(test)]
#[path = "usage_hold_tests.rs"]
mod usage_hold_tests;

/// A task its account's usage limit keeps from going on, as the choice of another account sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitingTask {
    pub account: AccountKey,
    /// When the limit of `account` resets, when the provider said or its meter does.
    pub resets_at: Option<Millis>,
    /// When the prompt cache of its conversation expires: its last request plus how long the
    /// provider keeps the cache.
    pub cache_expires_at: Option<Millis>,
    /// The user pinned the task to its account.
    pub pinned_account: bool,
    /// The model the user pinned the task to, which the other account has to offer.
    pub pinned_model: Option<alondra_core::model_selection::ModelKey>,
}

/// Whether waiting for the reset keeps the task's prompt cache: it outlives the wait only when both
/// times are known and the cache expires after the reset.
pub fn waiting_keeps_the_cache(task: &WaitingTask) -> bool {
    matches!((task.cache_expires_at, task.resets_at), (Some(expires), Some(reset)) if expires > reset)
}

/// The account of the same provider a waiting task goes on with in its own conversation, if any:
/// one that has room, offers its pinned model and reads the conversations of the task's account,
/// as the user's distribution between accounts chooses among them. None while the task is pinned
/// to its account or waiting keeps its cache.
pub fn account_to_go_on(state: &DomainState, policy: alondra_core::accounts::Policy, task: &WaitingTask, shares_conversations: &dyn Fn(&AccountId) -> bool, now: Millis) -> Option<AccountId> {
    if task.pinned_account || waiting_keeps_the_cache(task) {
        return None;
    }
    let provider = task.account.provider;
    let offers = |account: &AccountId| task.pinned_model.as_ref().is_none_or(|model| state.model_catalogs.iter()
        .find(|catalog| catalog.account == AccountKey::new(provider, account.clone()))
        .is_some_and(|catalog| catalog.models.iter().any(|offered| offered.model == model.model)));
    let others: Vec<_> = state.accounts.iter()
        .filter(|account| account.provider == provider && account.id != task.account.account)
        .filter(|account| offers(&account.id) && shares_conversations(&account.id))
        .cloned().collect();
    if others.is_empty() {
        return None;
    }
    let day = alondra_daemon_engine_model::local_day(now);
    alondra_core::usage::choose_account(policy, provider, &others, &state.account_usage, state.account_reserve, now, &day)
}

/// When the usage limit that holds `held` resets: what its provider said, else when its meter says
/// the window it ran out of comes back.
pub fn held_resets_at(state: &DomainState, held: &ProviderHeld, now: Millis) -> Option<Millis> {
    held.resets_at.and_then(|seconds| Millis::try_from(seconds).ok()?.checked_mul(1000)).filter(|at| *at > now)
        .or_else(|| limit_resets_at(state, &AccountKey::new(held.provider, held.account.clone()), now))
}

/// When the usage limit `account` ran out of comes back, as its meter says.
pub fn limit_resets_at(state: &DomainState, account: &AccountKey, now: Millis) -> Option<Millis> {
    state.account_usage.iter().find(|usage| usage.provider == account.provider && usage.account == account.account).and_then(|usage| usage.exhausted_until(now))
}
