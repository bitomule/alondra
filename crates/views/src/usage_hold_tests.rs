//! The views suite of the component `usage-hold`: what the state and the card of a held task say.
use super::*;
use alondra_core::accounts::{AccountBilling, AccountId, AccountState, AccountStatus, Provider};
use alondra_domain_model::{ProviderHold, SdkApiFailure};

const NOON: u64 = 1_796_036_400;

fn account(provider: Provider, id: &str, name: &str) -> AccountStatus {
    AccountStatus { antigravity: None, provider, id: AccountId::parse(id).unwrap(), name: name.into(), state: AccountState::SignedIn,
        native_identity: None, email: None, plan: None, billing: AccountBilling::default(), sign_ins: 0, profile: None }
}

/// Task t-1 on `provider`'s account `on`, held by its usage limit.
fn held(provider: Provider, accounts: Vec<AccountStatus>, on: &str, resets_at: Option<u64>) -> DomainState {
    let mut state = sdk_task();
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.provider = provider;
    task.account = Some(AccountId::parse(on).unwrap());
    state.accounts = accounts;
    let failure = SdkApiFailure { error: "rate_limit".into(), status: Some(429), resets_at, ..Default::default() };
    state.hold_on_claude(&"t-1".into(), ProviderHold::Usage, &failure, &mut vec![], &mut alondra_domain_model::Lifecycles::new()).unwrap();
    state
}

fn one(provider: Provider, resets_at: Option<u64>) -> DomainState {
    held(provider, vec![account(provider, "default", "Personal")], "default", resets_at)
}

fn states(state: &DomainState, now_before_reset: bool) -> [String; 2] {
    let mut live = LiveSnapshot::default();
    let now = if now_before_reset { (i64::try_from(NOON).unwrap() - 3600) * 1000 } else { (i64::try_from(NOON).unwrap() + 60) * 1000 };
    for task in state.usage_resets_by_task(now).into_keys() {
        live.task_usage_until.insert(task.0, "2026-11-30T12:00:00.000+01:00".into());
    }
    let waiting = alondra_domain::LiveState::WaitingCapacity(alondra_domain::Capacity::Usage);
    [Lang::Es, Lang::En].map(|lang| {
        let list = render_in(state, &live, Client::Tui, lang, "tasks", "", Some(&waiting));
        let row = rows_with_parents(&list).into_iter().map(|(_, row)| row).find(|row| row.id == "t-1").expect("t-1 is listed");
        row.subtitle.expect("its state")
    })
}

fn explanations(state: &DomainState) -> [String; 2] {
    let card = state.claude_held()[0].card.clone();
    [Lang::Es, Lang::En].map(|lang| crate::card::claude_hold_text(&state.interactions[&card], state, lang).expect("a hold's card").1)
}

// spec: usage-hold.held-state/state-without-reset
// spec: usage-hold.held-state/state-names-the-provider
#[test]
fn a_hold_with_no_reset_time_says_it_goes_on_when_the_account_has_room() {
    assert_eq!(states(&one(Provider::Claude, None), true),
        ["Límite de Claude · sigue cuando la cuenta tenga margen", "Claude limit · goes on when the account has room"]);
    assert_eq!(states(&one(Provider::Codex, None), true),
        ["Límite de Codex · sigue cuando la cuenta tenga margen", "Codex limit · goes on when the account has room"]);
}

// spec: usage-hold.held-state/state-names-the-account
// spec: usage-hold.held-state/state-names-the-account-of-another-provider
#[test]
fn with_several_accounts_of_the_provider_the_state_names_the_held_one() {
    let claude = held(Provider::Claude, vec![account(Provider::Claude, "default", "Personal"), account(Provider::Claude, "work", "Trabajo")], "work", None);
    assert_eq!(states(&claude, true),
        ["Límite de Claude (Trabajo) · sigue cuando la cuenta tenga margen", "Claude (Trabajo) limit · goes on when the account has room"]);
    let antigravity = held(Provider::Antigravity, vec![account(Provider::Antigravity, "default", "Personal"),
        account(Provider::Antigravity, "home", "Casa"), account(Provider::Claude, "default", "Personal")], "home", None);
    assert_eq!(states(&antigravity, true),
        ["Límite de Antigravity (Casa) · sigue cuando la cuenta tenga margen", "Antigravity (Casa) limit · goes on when the account has room"]);
}

// spec: usage-hold.held-state/state-with-reset-ahead
// spec: usage-hold.held-state/state-after-reset-passed
#[test]
fn a_reset_time_shows_only_while_it_is_ahead() {
    assert_eq!(states(&one(Provider::Codex, Some(NOON)), true), ["Límite de Codex hasta las 12:00", "Codex limit until 12:00"]);
    assert_eq!(states(&one(Provider::Claude, None), false)[0], "Límite de Claude · sigue cuando la cuenta tenga margen");
    assert_eq!(states(&one(Provider::Claude, Some(NOON)), false)[0], "Límite de Claude · sigue cuando la cuenta tenga margen");
}

// spec: usage-hold.held-state/card-says-what-it-waits-for
// spec: usage-hold.held-state/card-names-the-provider
#[test]
fn the_card_of_the_hold_says_what_it_waits_for_and_names_the_provider() {
    for (provider, name) in [(Provider::Claude, "Claude"), (Provider::Codex, "Codex")] {
        assert_eq!(explanations(&one(provider, None)), [
            format!("Las tareas que van por {name} esperan a que se reinicie el límite o a que el medidor de uso diga que la cuenta vuelve a tener margen. Entonces Alondra prueba una; cuando {name} responda, siguen todas."),
            format!("The tasks that run through {name} wait until the limit resets or the usage meter shows the account has room again. Alondra tries one then; when {name} answers, every waiting task goes on."),
        ]);
    }
}

/// The header and the line of a queued task that has not started, while no account can work.
fn waiting(waits_for_room: bool, refused_launch: bool, lang: Lang) -> (String, String) {
    let mut state = fixture();
    state.interactions.clear();
    state.tasks.get_mut(&"t-1".into()).unwrap().state = TaskState::NotStarted;
    let mut live = LiveSnapshot { waits_for_session: true, waits_for_room, ..LiveSnapshot::default() };
    if refused_launch {
        live.launch_refusals.insert("t-1".into(), LiveLaunchRefusal { reason: "usage_exhausted".into(), detail: None });
    } else {
        live.start_waits.insert("t-1".into(), LiveStartWait::Room);
    }
    let header = render(&state, &live, Client::Ios, lang, "tasks", "").status.session_wait.expect("the header says why").text;
    (header, active_row(&state, &live, Client::Mac, lang, "t-1").1.subtitle.expect("its state"))
}

// spec: usage-hold.no-account-has-room/header-no-usage-left
// spec: usage-hold.no-account-has-room/queued-task-no-usage-left
#[test]
fn with_signed_in_accounts_out_of_usage_the_header_and_the_queue_say_what_lets_work_go_on() {
    for refused_launch in [false, true] {
        assert_eq!(waiting(true, refused_launch, Lang::Es),
            ("Sin margen de uso · sigue cuando una cuenta tenga margen".into(), "Sin margen de uso · arranca cuando una cuenta tenga margen".into()));
        assert_eq!(waiting(true, refused_launch, Lang::En),
            ("No usage left · goes on when an account has room".into(), "No usage left · starts once an account has room".into()));
    }
}

// spec: usage-hold.no-account-has-room/no-signed-in-account-keeps-check-accounts
#[test]
fn with_no_signed_in_account_the_header_says_to_check_accounts() {
    assert_eq!(waiting(false, false, Lang::Es).0, "No hay ninguna cuenta de proveedor disponible · revisa Cuentas");
    assert_eq!(waiting(false, false, Lang::En).0, "No provider account is available · check Accounts");
}
