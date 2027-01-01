//! What Claude Code and Codex write in an account's folder when its session works. A task an
//! expired sign-in holds goes on once its account's program wrote there after the task's card was
//! raised: the user signed in, and has nothing to press.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use alondra_core::accounts::{AccountKey, AccountState, AccountStatus, Provider};
use alondra_core::file_changes::FileChanges;
use alondra_core::{Millis, claude_account, codex_account};
use alondra_domain_model::{Command, DomainState, InteractionId, ProviderHeld, Revision};
use alondra_engine_ports::Runtime;

use crate::accounts::{Claude, Codex};
use crate::live::LiveOf as _;
// implements: usage-hold/signed-out-account-keeps-its-work

/// The sign-ins `state` waits for, by account: the card of each task and the revision that raised it.
/// A task whose spending the user granted runs on a credential of its own, which the account's
/// folder says nothing of.
fn awaited(state: &DomainState) -> BTreeMap<AccountKey, Vec<(InteractionId, Revision)>> {
    let mut awaited: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for ProviderHeld { provider, account, card, task, .. } in state.sign_in_holds() {
        let granted = state.tasks.get(&task).and_then(|task| task.selection.as_ref()).is_some_and(|selection| selection.paid_account_grant.is_some());
        let Some(order) = state.interactions.get(&card).map(|card| card.order) else { continue };
        if !granted { awaited.entry(AccountKey::new(provider, account)).or_default().push((card, order)); }
    }
    awaited
}

/// The file the program of `account` writes in when its session works; none for a provider that
/// keeps no such record.
fn record_of(domain: &dyn Runtime, home: &Path, account: &AccountKey) -> Option<PathBuf> {
    match account.provider {
        Provider::Claude => {
            let claude = Claude::of(domain)?;
            Some(claude_account::settings_file(claude_account::profile(home, &account.account, claude.default_profile().as_deref()).as_deref(), &claude.user_home))
        }
        Provider::Codex => Some(Codex::of(domain)?.profile(home, account).join("auth.json")),
        Provider::Antigravity => None,
    }
}

fn worked_at(account: &AccountKey, record: &Path) -> Option<Millis> {
    let bytes = std::fs::read(record).ok()?;
    match account.provider {
        Provider::Claude => claude_account::session_worked_at(&bytes),
        Provider::Codex => alondra_engine_ports::watcher::parse_rfc3339_millis(&codex_account::session_worked_at(&bytes)?),
        Provider::Antigravity => None,
    }
}

/// For each account of `seen` its program says is signed in, the waits that began before its
/// session last worked.
pub(crate) fn ended_waits(domain: &dyn Runtime, home: &Path, state: &DomainState, seen: &[AccountStatus]) -> Vec<Command> {
    let signed_in = |key: &AccountKey| seen.iter().any(|status| status.provider == key.provider && status.id == key.account && status.state == AccountState::SignedIn);
    awaited(state).into_iter().filter(|(account, _)| signed_in(account)).filter_map(|(account, waits)| {
        let worked = worked_at(&account, &record_of(domain, home, &account)?)?;
        let raised = match domain.own_read().revision_times(&waits.iter().map(|(_, order)| *order).collect::<Vec<_>>()) {
            Ok(raised) => raised,
            Err(why) => {
                log!("could not read when the tasks of account {} stopped for its sign-in: {why}", account.account);
                return None;
            }
        };
        let cards: Vec<_> = waits.into_iter().filter(|(_, order)| raised.get(order).is_some_and(|raised| *raised < worked)).map(|(card, _)| card).collect();
        (!cards.is_empty()).then(|| {
            log!("account {} works again: {} tasks that waited for its sign-in go on", account.account, cards.len());
            Command::RecordSessionWorked { account, cards }
        })
    }).collect()
}

/// Follows the record of each account a task waits for, and only while one does: a session that
/// worked asks for a check of the accounts, which ends the waits.
pub async fn follow(domain: Arc<dyn Runtime>, home: PathBuf) {
    let mut changes = domain.subscribe();
    let mut known: BTreeMap<AccountKey, Millis> = BTreeMap::new();
    loop {
        changes.mark_unchanged();
        let accounts: Vec<AccountKey> = awaited(domain.read().state()).into_keys().collect();
        let records: BTreeMap<AccountKey, PathBuf> = accounts.into_iter().filter_map(|account| Some((account.clone(), record_of(&*domain, &home, &account)?))).collect();
        known.retain(|account, _| records.contains_key(account));
        let mut watched = if records.is_empty() { None } else {
            FileChanges::of(&records.values().cloned().collect::<Vec<_>>()).inspect_err(|why| log!("could not follow the sign-in of an account: {why}")).ok()
        };
        for (account, record) in &records {
            let Some(worked) = worked_at(account, record) else { continue };
            if known.insert(account.clone(), worked) != Some(worked) { domain.live().account_check.notify_one(); }
        }
        loop {
            let changed = async { match &watched { Some(watched) => watched.changed().await, None => std::future::pending().await } };
            tokio::select! {
                seen = changes.changed() => {
                    if seen.is_err() { return; }
                    if !awaited(domain.read().state()).into_keys().eq(records.keys().cloned()) { break; }
                }
                seen = changed => {
                    let Err(why) = seen else { break };
                    log!("could not follow the sign-in of an account: {why}");
                    watched = None;
                }
            }
        }
    }
}
