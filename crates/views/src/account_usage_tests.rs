//! The views suite of the component `account-usage`: why a task could not use the provider it asked for, the quota line of every account, and what
//! the component reaches.
use super::*;
use alondra_core::accounts::{AccountBilling, AccountId, AccountState, AccountStatus, Provider};
use alondra_core::model_selection::{ModelKey, ModelProfile, ModelSelection, TaskSelection};
use alondra_core::usage::{AccountUsage, Share, UsageWindow, WindowKind, WindowReading};

const NOW: i64 = 1_790_192_202_000;
const DAY: i64 = 24 * 60 * 60 * 1000;
const CODEX_COULD_NOT: &str = "Codex cannot serve this Sonnet-level task: No enabled compatible account is signed in with available quota; open Accounts to connect or refresh it. Requested model on the first compatible account";
const CLAUDE_COULD_NOT: &str = "No Claude account has margin for this opus-level task: No enabled compatible account has available quota. Requested model on the first compatible account";

fn account(provider: Provider, id: &str, name: &str, state: AccountState, billing: AccountBilling) -> AccountStatus {
    AccountStatus { antigravity: None, provider, id: AccountId::parse(id).unwrap(), name: name.into(), state, native_identity: None,
        email: None, plan: None, billing, sign_ins: 0, profile: None }
}

fn accounts_of(provider: Provider, id: &str, state: AccountState) -> AccountStatus {
    account(provider, id, id, state, AccountBilling::default())
}

/// A week of `id` at `used` on `provider`, that resets in two days, a minute past so the wait reads two days.
fn week(provider: Provider, id: &str, used: f64, resets: bool) -> AccountUsage {
    AccountUsage { provider, account: AccountId::parse(id).unwrap(), plan: None, day_start: None,
        windows: vec![UsageWindow { measured_at: NOW, reading: WindowReading { kind: WindowKind::Weekly, used: Share::of(used),
            resets_at: resets.then_some(NOW + 2 * DAY + 60_000), exhausted: used >= 1.0 } }] }
}

fn task_reading(view: &View, label: &str) -> Option<String> {
    view.sections.iter().flat_map(|section| &section.items).find_map(|item| match item {
        Item::Facts(facts) => facts.items.iter().find(|fact| fact.label == label).map(|fact| fact.value.clone()),
        _ => None,
    })
}

/// What a task that runs on Claude 2 holds in its selection about the provider that could not take it.
struct Stored {
    recorded: Option<Provider>,
    explanation: &'static str,
}

fn reading(stored: &Stored, accounts: Vec<AccountStatus>, readings: Vec<AccountUsage>, lang: Lang, running_on: Provider) -> Option<String> {
    let (mut state, mut live) = advertised_model_controls_fixture();
    live.observed_at = Some(NOW);
    let task = state.tasks.find_mut(|_, task| !task.state.terminal()).unwrap();
    let id = task.id.clone();
    task.provider = running_on;
    task.account = Some(AccountId::parse(if running_on == Provider::Claude { "claude-2" } else { "codex-1" }).unwrap());
    let mut selection = TaskSelection::automatic(ModelProfile::Implementation);
    selection.effective = Some(ModelSelection { model: ModelKey { provider: running_on, model: "native-large".into() },
        reasoning_effort: None, catalog_revision: "catalog-one".into() });
    selection.reason = Some(stored.explanation.into());
    selection.unavailable_provider = stored.recorded;
    task.selection = Some(selection);
    let (first, second) = if running_on == Provider::Claude { ("claude-2", "Claude 2") } else { ("codex-1", "Codex 1") };
    state.accounts = vec![account(running_on, "default", "Default", AccountState::SignedIn, AccountBilling::default()),
        account(running_on, first, second, AccountState::SignedIn, AccountBilling::default())];
    state.accounts.extend(accounts);
    state.account_usage = readings;
    let view = render(&state, &live, Client::Tui, lang, &format!("task:{id}"), "");
    task_reading(&view, if lang == Lang::Es { "Motivo" } else { "Reason" })
}

fn reason(provider: Provider, accounts: Vec<AccountStatus>, readings: Vec<AccountUsage>, lang: Lang) -> String {
    let running_on = if provider == Provider::Claude { Provider::Codex } else { Provider::Claude };
    let stored = Stored { recorded: Some(provider), explanation: "Requested model on the first compatible account" };
    reading(&stored, accounts, readings, lang, running_on).expect("an unavailable provider is explained")
}

fn running_on(provider: Provider) -> &'static str {
    if provider == Provider::Claude { "Codex 1" } else { "Claude 2" }
}

// spec: account-usage/unavailable-provider/says-the-accounts-state [unit]
#[test]
fn the_tasks_reason_uses_the_state_of_the_accounts_of_the_provider_that_could_not_take_it() {
    for (provider, accounts, readings, spanish, english) in [
        (Provider::Codex, vec![accounts_of(Provider::Codex, "default", AccountState::Disabled)], vec![], "Codex desactivado", "Codex is disabled"),
        (Provider::Codex, vec![accounts_of(Provider::Codex, "default", AccountState::SignedOut), accounts_of(Provider::Codex, "work", AccountState::Disabled)], vec![], "Codex sin sesión", "Codex is signed out"),
        (Provider::Codex, vec![accounts_of(Provider::Codex, "default", AccountState::SignedIn)], vec![week(Provider::Codex, "default", 1.0, true)], "Codex sin margen, vuelve en 2 d", "Codex has no room, back in 2 d"),
        (Provider::Codex, vec![accounts_of(Provider::Codex, "default", AccountState::SignedIn)], vec![week(Provider::Codex, "default", 1.0, false)], "Codex sin margen", "Codex has no room"),
        (Provider::Codex, vec![account(Provider::Codex, "default", "default", AccountState::SignedIn, AccountBilling::PayPerUse)], vec![], "Codex de pago por uso", "Codex is paid per use"),
        (Provider::Claude, vec![accounts_of(Provider::Claude, "default", AccountState::SignedOut)], vec![], "Claude sin sesión", "Claude is signed out"),
        (Provider::Claude, vec![accounts_of(Provider::Claude, "default", AccountState::SignedIn)], vec![week(Provider::Claude, "default", 1.0, true)], "Claude sin margen, vuelve en 2 d", "Claude has no room, back in 2 d"),
        (Provider::Antigravity, vec![accounts_of(Provider::Antigravity, "default", AccountState::Disabled)], vec![], "Antigravity desactivado", "Antigravity is disabled"),
    ] {
        let on = running_on(provider);
        assert_eq!(reason(provider, accounts.clone(), readings.clone(), Lang::Es), format!("{spanish}: va en {on}"));
        assert_eq!(reason(provider, accounts, readings, Lang::En), format!("{english}: running on {on}"));
    }
}

// spec: account-usage/unavailable-provider/disabled-never-comes-back [unit]
#[test]
fn a_disabled_provider_promises_no_return() {
    for (provider, name) in [(Provider::Codex, "Codex"), (Provider::Claude, "Claude"), (Provider::Antigravity, "Antigravity")] {
        let at_its_limit = week(provider, "default", 1.0, true);
        let said = reason(provider, vec![accounts_of(provider, "default", AccountState::Disabled)], vec![at_its_limit.clone()], Lang::Es);
        assert_eq!(said, format!("{name} desactivado: va en {}", running_on(provider)));
        let enabled = reason(provider, vec![accounts_of(provider, "default", AccountState::SignedIn)], vec![at_its_limit], Lang::Es);
        assert_eq!(enabled, format!("{name} sin margen, vuelve en 2 d: va en {}", running_on(provider)), "the same window does promise a return once enabled");
    }
}

// spec: account-usage/unavailable-provider/can-work-again [unit]
#[test]
fn once_the_provider_can_work_again_the_reason_speaks_of_the_start() {
    for (provider, name) in [(Provider::Codex, "Codex"), (Provider::Claude, "Claude")] {
        let accounts = || vec![accounts_of(provider, "default", AccountState::SignedIn)];
        assert_eq!(reason(provider, accounts(), vec![], Lang::Es), format!("{name} no estaba disponible para esta tarea: va en {}", running_on(provider)));
        assert_eq!(reason(provider, accounts(), vec![], Lang::En), format!("{name} was not available for this task: running on {}", running_on(provider)));
        let one_can_work = vec![accounts_of(provider, "default", AccountState::Disabled), accounts_of(provider, "work", AccountState::SignedIn)];
        assert_eq!(reason(provider, one_can_work, vec![], Lang::Es), format!("{name} no estaba disponible para esta tarea: va en {}", running_on(provider)),
            "one account that can work is enough");
    }
}

// spec: account-usage/unavailable-provider/provider-is-read-from-the-record [unit]
#[test]
fn the_provider_named_is_the_one_recorded_whatever_the_sentence_beside_it_says() {
    let stored = Stored { recorded: Some(Provider::Antigravity), explanation: "Requested model on the first compatible account" };
    let said = reading(&stored, vec![accounts_of(Provider::Antigravity, "default", AccountState::Disabled)], vec![], Lang::Es, Provider::Claude);
    assert_eq!(said.as_deref(), Some("Antigravity desactivado: va en Claude 2"));
}

// spec: account-usage/unavailable-provider/no-record-no-reason [unit]
#[test]
fn a_task_with_no_recorded_provider_keeps_no_reason_line_however_its_explanation_reads() {
    let accounts = || vec![accounts_of(Provider::Codex, "default", AccountState::Disabled)];
    let none = Stored { recorded: None, explanation: "Codex cannot serve this task" };
    for lang in [Lang::Es, Lang::En] {
        assert_eq!(reading(&none, accounts(), vec![], lang, Provider::Claude), None, "{lang:?}");
    }
    let recorded = Stored { recorded: Some(Provider::Codex), explanation: "Codex cannot serve this task" };
    assert_eq!(reading(&recorded, accounts(), vec![], Lang::Es, Provider::Claude).as_deref(), Some("Codex desactivado: va en Claude 2"),
        "the same task with the provider recorded does say why, so the missing line is not an empty implementation");
}

// spec: account-usage/unavailable-provider/older-sentences-still-read [unit]
#[test]
fn a_task_stored_before_the_provider_was_recorded_still_says_why() {
    for (provider, stored) in [(Provider::Codex, CODEX_COULD_NOT), (Provider::Claude, CLAUDE_COULD_NOT)] {
        let stored = Stored { recorded: None, explanation: stored };
        let said = reading(&stored, vec![accounts_of(provider, "default", AccountState::Disabled)], vec![], Lang::Es, if provider == Provider::Claude { Provider::Codex } else { Provider::Claude });
        assert_eq!(said, Some(format!("{} desactivado: va en {}", crate::accounts::provider_name(provider), running_on(provider))));
    }
}

fn accounts_screen(state: &DomainState, live: &LiveSnapshot, lang: Lang) -> View {
    render(state, live, Client::Tui, lang, "accounts", "")
}

fn quota_line_of(view: &View, name: &str) -> String {
    let row = view.sections.iter().flat_map(|section| &section.items).find_map(|item| match item {
        Item::Row(row) if row.title == name => Some(row),
        _ => None,
    }).expect("the account is listed");
    row.subtitle.clone().expect("it has a subtitle").lines().last().expect("its quota line").to_owned()
}

fn quota_state(provider: Provider, windows: Vec<(WindowKind, f64, Option<i64>)>, measured_ago: i64) -> (DomainState, LiveSnapshot) {
    let (mut state, mut live) = advertised_model_controls_fixture();
    live.observed_at = Some(NOW);
    state.tasks.clear();
    state.accounts = vec![account(provider, "default", "Principal", AccountState::SignedIn, AccountBilling::default())];
    state.account_usage = if windows.is_empty() { vec![] } else {
        vec![AccountUsage { provider, account: AccountId::default_account(), plan: None, day_start: None,
            windows: windows.into_iter().map(|(kind, used, resets_at)| UsageWindow { measured_at: NOW - measured_ago,
                reading: WindowReading { kind, used: Share::of(used), resets_at, exhausted: false } }).collect() }]
    };
    (state, live)
}

// spec: account-usage/quota-line/never-measured [unit]
#[test]
fn an_account_never_measured_says_its_quota_is_unknown() {
    for provider in Provider::ALL {
        let (state, live) = quota_state(provider, vec![], 0);
        assert_eq!(quota_line_of(&accounts_screen(&state, &live, Lang::Es), "Principal"), "Cuota desconocida");
        assert_eq!(quota_line_of(&accounts_screen(&state, &live, Lang::En), "Principal"), "Quota unknown");
        let request = render(&state, &live, Client::Tui, Lang::Es, "new_request", "");
        let form = request.sections.iter().flat_map(|section| &section.items).find_map(|item| if let Item::Form(form) = item { Some(form) } else { None }).unwrap();
        let FieldKind::Choice { items } = &form.fields.iter().find(|field| field.id == "account").unwrap().kind else { panic!("account picker") };
        let about = items.iter().find(|item| item.id == format!("{}/default", provider.as_str())).and_then(|item| item.description.as_deref()).unwrap_or_default();
        assert_eq!(about, "Cuota desconocida", "{provider:?}");
    }
}

// spec: account-usage/quota-line/measured-windows [unit]
#[test]
fn a_measured_account_says_each_window_when_it_resets_and_nothing_else() {
    for (provider, session, spanish, english) in [
        (Provider::Claude, WindowKind::Session, "5 h 40 % · semana 20 % · reinicia en 2 h 00 min", "5 h 40 % · week 20 % · resets in 2 h 00 min"),
        (Provider::Codex, WindowKind::Session, "Sesión 40 % · semana 20 % · reinicia en 2 h 00 min", "Session 40 % · week 20 % · resets in 2 h 00 min"),
    ] {
        let (state, live) = quota_state(provider, vec![(session, 0.4, None), (WindowKind::Weekly, 0.2, Some(NOW + 2 * 60 * 60 * 1000))], 60_000);
        assert_eq!(quota_line_of(&accounts_screen(&state, &live, Lang::Es), "Principal"), spanish, "{provider:?}");
        assert_eq!(quota_line_of(&accounts_screen(&state, &live, Lang::En), "Principal"), english, "{provider:?}");
    }
}

// spec: account-usage/quota-line/old-reading-says-its-age [unit]
#[test]
fn a_reading_older_than_five_minutes_says_how_old_it_is() {
    for provider in [Provider::Claude, Provider::Codex] {
        let (state, live) = quota_state(provider, vec![(WindowKind::Weekly, 0.2, None)], 12 * 60_000);
        assert!(quota_line_of(&accounts_screen(&state, &live, Lang::Es), "Principal").contains("lectura de hace 12 min"), "{provider:?}");
    }
}

const BOUNDARY: &str = include_str!("../../../specs/account-usage/boundary.toml");

// spec: account-usage/boundary/depends-on-no-component [unit]
#[test]
fn the_account_usage_readouts_depend_on_no_other_component() {
    let listed: Vec<&str> = BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, ["[]"]);
}
