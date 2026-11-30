//! The views suite of the component `account-usage`: why a task could not use Codex, and what the
//! component reaches.
use super::*;
use alondra_core::accounts::{AccountBilling, AccountId, AccountState, AccountStatus, Provider};
use alondra_core::model_selection::{ModelKey, ModelProfile, ModelSelection, TaskSelection};
use alondra_core::usage::{AccountUsage, Share, UsageWindow, WindowKind, WindowReading};

const NOW: i64 = 1_790_192_202_000;
const DAY: i64 = 24 * 60 * 60 * 1000;
const COULD_NOT: &str = "Codex cannot serve this Sonnet-level task: No enabled compatible account is signed in with available quota; open Accounts to connect or refresh it. Requested model on the first compatible account";

fn account(provider: Provider, id: &str, name: &str, state: AccountState, billing: AccountBilling) -> AccountStatus {
    AccountStatus { antigravity: None, provider, id: AccountId::parse(id).unwrap(), name: name.into(), state, native_identity: None,
        email: None, plan: None, billing, sign_ins: 0, profile: None }
}

fn codex(id: &str, state: AccountState) -> AccountStatus {
    account(Provider::Codex, id, id, state, AccountBilling::default())
}

/// A week of `id` at `used`, that resets in two days, a minute past so the wait reads two days.
fn week(id: &str, used: f64, resets: bool) -> AccountUsage {
    AccountUsage { provider: Provider::Codex, account: AccountId::parse(id).unwrap(), plan: None, day_start: None,
        windows: vec![UsageWindow { measured_at: NOW, reading: WindowReading { kind: WindowKind::Weekly, used: Share::of(used),
            resets_at: resets.then_some(NOW + 2 * DAY + 60_000), exhausted: used >= 1.0 } }] }
}

fn task_reading(view: &View, label: &str) -> Option<String> {
    view.sections.iter().flat_map(|section| &section.items).find_map(|item| match item {
        Item::Facts(facts) => facts.items.iter().find(|fact| fact.label == label).map(|fact| fact.value.clone()),
        _ => None,
    })
}

fn reason(codex_accounts: Vec<AccountStatus>, readings: Vec<AccountUsage>, lang: Lang) -> String {
    let (mut state, mut live) = advertised_model_controls_fixture();
    live.observed_at = Some(NOW);
    let task = state.tasks.values_mut().find(|task| !task.state.terminal()).unwrap();
    let id = task.id.clone();
    task.provider = Provider::Claude;
    task.account = Some(AccountId::parse("claude-2").unwrap());
    let mut selection = TaskSelection::automatic(ModelProfile::Implementation);
    selection.effective = Some(ModelSelection { model: ModelKey { provider: Provider::Claude, model: "native-large".into() },
        reasoning_effort: None, catalog_revision: "catalog-one".into() });
    selection.reason = Some(COULD_NOT.into());
    task.selection = Some(selection);
    state.accounts = vec![account(Provider::Claude, "default", "Default", AccountState::SignedIn, AccountBilling::default()),
        account(Provider::Claude, "claude-2", "Claude 2", AccountState::SignedIn, AccountBilling::default())];
    state.accounts.extend(codex_accounts);
    state.account_usage = readings;
    let view = render(&state, &live, Client::Tui, lang, &format!("task:{id}"), "");
    task_reading(&view, if lang == Lang::Es { "Motivo" } else { "Reason" }).expect("an unavailable provider is explained")
}

// spec: account-usage.unavailable-provider/says-the-accounts-state
#[test]
fn the_tasks_reason_uses_the_state_of_the_codex_accounts() {
    let disabled = || codex("default", AccountState::Disabled);
    let signed_in = || codex("default", AccountState::SignedIn);
    let per_use = || account(Provider::Codex, "default", "default", AccountState::SignedIn, AccountBilling::PayPerUse);
    for (accounts, readings, spanish, english) in [
        (vec![disabled()], vec![], "Codex desactivado", "Codex is disabled"),
        (vec![codex("default", AccountState::SignedOut), codex("work", AccountState::Disabled)], vec![], "Codex sin sesión", "Codex is signed out"),
        (vec![signed_in()], vec![week("default", 1.0, true)], "Codex sin margen, vuelve en 2 d", "Codex has no room, back in 2 d"),
        (vec![signed_in()], vec![week("default", 1.0, false)], "Codex sin margen", "Codex has no room"),
        (vec![per_use()], vec![], "Codex de pago por uso", "Codex is paid per use"),
    ] {
        assert_eq!(reason(accounts.clone(), readings.clone(), Lang::Es), format!("{spanish}: va en Claude 2"));
        assert_eq!(reason(accounts, readings, Lang::En), format!("{english}: running on Claude 2"));
    }
}

// spec: account-usage.unavailable-provider/disabled-never-comes-back
#[test]
fn a_disabled_provider_promises_no_return() {
    let said = reason(vec![codex("default", AccountState::Disabled)], vec![week("default", 0.4, true)], Lang::Es);
    assert_eq!(said, "Codex desactivado: va en Claude 2");
}

// spec: account-usage.unavailable-provider/can-work-again
#[test]
fn once_codex_can_work_again_the_reason_speaks_of_the_start() {
    let accounts = || vec![codex("default", AccountState::SignedIn)];
    assert_eq!(reason(accounts(), vec![], Lang::Es), "Codex no estaba disponible para esta tarea: va en Claude 2");
    assert_eq!(reason(accounts(), vec![], Lang::En), "Codex was not available for this task: running on Claude 2");
}

const BOUNDARY: &str = include_str!("../../../specs/account-usage/boundary.toml");

// spec: account-usage.boundary/depends-on-no-component
#[test]
fn the_account_usage_readouts_depend_on_no_other_component() {
    let listed: Vec<&str> = BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, ["[]"]);
}
