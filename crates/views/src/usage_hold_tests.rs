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
    [Lang::Es, Lang::En].map(|lang| crate::card::provider_hold_text(&state.interactions[&card], state, lang).expect("a hold's card").1)
}

// spec: usage-hold/held-state/state-without-reset [unit]
// spec: usage-hold/held-state/state-names-the-provider [unit]
#[test]
fn a_hold_with_no_reset_time_says_it_goes_on_when_the_account_has_room() {
    assert_eq!(states(&one(Provider::Claude, None), true),
        ["Límite de Claude · sigue cuando la cuenta tenga margen", "Claude limit · goes on when the account has room"]);
    assert_eq!(states(&one(Provider::Codex, None), true),
        ["Límite de Codex · sigue cuando la cuenta tenga margen", "Codex limit · goes on when the account has room"]);
}

// spec: usage-hold/held-state/state-names-the-account [unit]
// spec: usage-hold/held-state/state-names-the-account-of-another-provider [unit]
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

/// Task t-1 on "gemini-4" of the only Antigravity account, held by its used-up quota. With `pool`,
/// the account's last reading names the pool of that model.
fn held_group(resets_at: Option<u64>, pool: bool) -> DomainState {
    use alondra_core::model_selection::{ModelKey, ModelProfile, ModelSelection, TaskSelection};
    use alondra_core::usage::{AccountUsage, Share, UsageWindow, WindowKind, WindowReading};
    let mut state = one(Provider::Antigravity, resets_at);
    let mut selection = TaskSelection::automatic(ModelProfile::General);
    selection.effective = Some(ModelSelection { model: ModelKey { provider: Provider::Antigravity, model: "gemini-4".into() }, reasoning_effort: Some("high".into()), catalog_revision: "fixture".into() });
    state.tasks.get_mut(&"t-1".into()).unwrap().selection = Some(selection);
    let reading = WindowReading { kind: WindowKind::Other(format!("{}requests:gemini-4", alondra_core::antigravity_account::WINDOW_PREFIX)),
        used: Share::FULL, resets_at: None, exhausted: true, models: if pool { vec!["gemini-4-high".into()] } else { vec![] } };
    state.account_usage.push(AccountUsage { provider: Provider::Antigravity, account: AccountId::default_account(), plan: None, day_start: None, windows: vec![UsageWindow { reading, measured_at: 1 }] });
    state
}

// spec: antigravity-usage/usage/used-up-quota-holds-the-group [unit]
// spec: antigravity-usage/usage/used-up-quota-without-a-reset-waits-for-a-reading [unit]
// spec: antigravity-usage/usage/model-no-pool-names [unit]
#[test]
fn a_used_up_antigravity_quota_names_the_group_that_ran_out_when_a_reading_does() {
    assert_eq!(states(&held_group(Some(NOON), true), true), ["Límite de Antigravity (gemini-4) hasta las 12:00", "Antigravity (gemini-4) limit until 12:00"]);
    assert_eq!(states(&held_group(None, true), true),
        ["Límite de Antigravity (gemini-4) · sigue cuando la cuenta tenga margen", "Antigravity (gemini-4) limit · goes on when the account has room"]);
    assert_eq!(states(&held_group(None, false), true),
        ["Límite de Antigravity · sigue cuando la cuenta tenga margen", "Antigravity limit · goes on when the account has room"]);
}

// spec: usage-hold/held-state/state-with-reset-ahead [unit]
// spec: usage-hold/held-state/state-after-reset-passed [unit]
#[test]
fn a_reset_time_shows_only_while_it_is_ahead() {
    let before = (i64::try_from(NOON).unwrap() - 3600) * 1000;
    for (reset, millis) in [(NOON, i64::try_from(NOON).unwrap() * 1000), (NOON + 7200, (i64::try_from(NOON).unwrap() + 7200) * 1000)] {
        let held = one(Provider::Codex, Some(reset));
        let shown: Vec<_> = held.usage_resets_by_task(before).into_values().collect();
        assert_eq!(shown, [millis], "the time the screen shows is the hold's own reset time");
    }
    assert_eq!(states(&one(Provider::Codex, Some(NOON)), true), ["Límite de Codex hasta las 12:00", "Codex limit until 12:00"]);
    assert_eq!(states(&one(Provider::Claude, None), false)[0], "Límite de Claude · sigue cuando la cuenta tenga margen");
    assert_eq!(states(&one(Provider::Claude, Some(NOON)), false)[0], "Límite de Claude · sigue cuando la cuenta tenga margen");
}

// spec: usage-hold/held-state/card-says-what-it-waits-for [unit]
// spec: usage-hold/held-state/card-names-the-provider [unit]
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

// spec: usage-hold/no-account-has-room/header-no-usage-left [unit]
// spec: usage-hold/no-account-has-room/queued-task-no-usage-left [unit]
#[test]
fn with_signed_in_accounts_out_of_usage_the_header_and_the_queue_say_what_lets_work_go_on() {
    for refused_launch in [false, true] {
        assert_eq!(waiting(true, refused_launch, Lang::Es),
            ("Sin margen de uso · sigue cuando una cuenta tenga margen".into(), "Sin margen de uso · arranca cuando una cuenta tenga margen".into()));
        assert_eq!(waiting(true, refused_launch, Lang::En),
            ("No usage left · goes on when an account has room".into(), "No usage left · starts once an account has room".into()));
    }
}

// spec: usage-hold/no-account-has-room/no-signed-in-account-keeps-check-accounts [unit]
#[test]
fn with_no_signed_in_account_the_header_says_to_check_accounts() {
    assert_eq!(waiting(false, false, Lang::Es).0, "No hay ninguna cuenta de proveedor disponible · revisa Cuentas");
    assert_eq!(waiting(false, false, Lang::En).0, "No provider account is available · check Accounts");
}

/// The card of the hold `hold` puts on t-1 of `provider`'s account `on`, copied until `tasks` cards wait on the same hold.
fn hold_card(provider: Provider, accounts: Vec<AccountStatus>, on: &str, hold: ProviderHold, failure: SdkApiFailure, tasks: usize, lang: Lang) -> (String, String) {
    let mut state = sdk_task();
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.provider = provider;
    task.account = Some(AccountId::parse(on).unwrap());
    state.accounts = accounts;
    state.hold_on_claude(&"t-1".into(), hold, &failure, &mut vec![], &mut alondra_domain_model::Lifecycles::new()).unwrap();
    let id = state.claude_held()[0].card.clone();
    let card = state.interactions[&id].clone();
    for extra in 1..tasks {
        state.interactions.insert(format!("{}-copy-{extra}", id.0).into(), card.clone());
    }
    crate::card::provider_hold_text(&card, &state, lang).expect("a hold's card")
}

fn failing(detail: Option<&str>, said: Option<&str>) -> SdkApiFailure {
    SdkApiFailure { error: "server_error".into(), status: Some(529), detail: detail.map(Into::into), said: said.map(Into::into), ..Default::default() }
}

fn alone(provider: Provider) -> Vec<AccountStatus> {
    vec![account(provider, "default", "Personal")]
}

// spec: usage-hold/hold-card/sign-in-card [unit]
#[test]
fn a_card_for_a_signed_out_provider_names_the_provider() {
    for (provider, name) in [(Provider::Claude, "Claude"), (Provider::Codex, "Codex"), (Provider::Antigravity, "Antigravity")] {
        let card = |lang| hold_card(provider, alone(provider), "default", ProviderHold::SignedOut, failing(None, None), 1, lang).0;
        assert_eq!(card(Lang::Es), format!("Inicia sesión en {name} fuera de Alondra"));
        assert_eq!(card(Lang::En), format!("Sign in to {name} outside Alondra"));
    }
}

/// One account of the provider that is not its default one, as a Mac that signed in only with a named account has.
fn alone_named(provider: Provider) -> Vec<AccountStatus> {
    vec![account(provider, "work", "Trabajo")]
}

// spec: usage-hold/hold-card/sign-in-card [unit]
#[test]
fn with_a_single_account_the_sign_in_card_names_none_even_when_it_is_not_the_default_one() {
    let card = |lang| hold_card(Provider::Codex, alone_named(Provider::Codex), "work", ProviderHold::SignedOut, failing(None, None), 1, lang).0;
    assert_eq!(card(Lang::Es), "Inicia sesión en Codex fuera de Alondra");
    assert_eq!(card(Lang::En), "Sign in to Codex outside Alondra");
}

// spec: usage-hold/hold-card/sign-in-card-of-an-account [unit]
#[test]
fn with_several_accounts_the_sign_in_card_names_the_one_signed_out() {
    for (provider, name) in [(Provider::Claude, "Claude"), (Provider::Codex, "Codex")] {
        let accounts = vec![account(provider, "default", "Personal"), account(provider, "work", "Trabajo")];
        let card = |on: &str, lang| hold_card(provider, accounts.clone(), on, ProviderHold::SignedOut, failing(None, None), 1, lang).0;
        assert_eq!(card("work", Lang::Es), format!("Inicia sesión en la cuenta de {name} Trabajo en el Mac"));
        assert_eq!(card("work", Lang::En), format!("Sign in to the {name} account Trabajo on the Mac"));
        assert_eq!(card("default", Lang::En), format!("Sign in to the {name} account Personal on the Mac"), "the default account is named too when there are several");
    }
}

// spec: usage-hold/hold-card/outage-card [unit]
#[test]
fn a_card_for_a_failing_service_counts_the_tasks_that_wait() {
    for (provider, name) in [(Provider::Claude, "Claude"), (Provider::Codex, "Codex")] {
        let card = |tasks, lang| hold_card(provider, alone(provider), "default", ProviderHold::Outage, failing(None, None), tasks, lang).0;
        assert_eq!(card(1, Lang::Es), format!("La API de {name} falla: una tarea espera"));
        assert_eq!(card(3, Lang::Es), format!("La API de {name} falla: esperan 3 tareas"));
        assert_eq!(card(1, Lang::En), format!("{name}'s API is failing: a task waits"));
        assert_eq!(card(3, Lang::En), format!("{name}'s API is failing: 3 tasks wait"));
    }
}

// spec: usage-hold/hold-card/outage-cannot-reach [unit]
#[test]
fn a_card_for_a_provider_this_mac_cannot_reach_says_so() {
    for (provider, name) in [(Provider::Claude, "Claude"), (Provider::Codex, "Codex")] {
        let card = |lang| hold_card(provider, alone(provider), "default", ProviderHold::Outage, failing(Some("connection_failed"), None), 1, lang);
        assert_eq!(card(Lang::Es).0, format!("Este Mac no llega a la API de {name}: una tarea espera"));
        assert_eq!(card(Lang::En).0, format!("This Mac cannot reach {name}'s API: a task waits"));
        assert!(card(Lang::En).1.contains("Check this Mac's internet connection and DNS."), "{}", card(Lang::En).1);
    }
}

// spec: usage-hold/hold-card/outage-quotes-the-provider [unit]
#[test]
fn a_failing_services_card_quotes_what_the_provider_said() {
    for (provider, name) in [(Provider::Claude, "Claude"), (Provider::Codex, "Codex")] {
        let why = hold_card(provider, alone(provider), "default", ProviderHold::Outage, failing(None, Some("overloaded")), 1, Lang::En).1;
        assert!(why.starts_with(&format!("{name} says: “overloaded”.")), "{why}");
    }
}

// spec: usage-hold/hold-card/usage-card [unit]
#[test]
fn a_card_for_a_usage_limit_names_the_provider_and_with_several_accounts_the_account() {
    let limit = || failing(None, None);
    let need = |provider, accounts, on, tasks, lang| hold_card(provider, accounts, on, ProviderHold::Usage, limit(), tasks, lang).0;
    assert_eq!(need(Provider::Claude, alone(Provider::Claude), "default", 1, Lang::Es), "Se agotó el límite de uso de Claude: una tarea espera");
    assert_eq!(need(Provider::Claude, alone(Provider::Claude), "default", 1, Lang::En), "Claude's usage limit is reached: a task waits");
    assert_eq!(need(Provider::Codex, alone(Provider::Codex), "default", 2, Lang::Es), "Se agotó el límite de uso de Codex: esperan 2 tareas");
    assert_eq!(need(Provider::Codex, alone(Provider::Codex), "default", 2, Lang::En), "Codex's usage limit is reached: 2 tasks wait");
    let two = vec![account(Provider::Codex, "default", "Personal"), account(Provider::Codex, "work", "Trabajo")];
    assert_eq!(need(Provider::Codex, two.clone(), "work", 1, Lang::Es), "La cuenta de Codex Trabajo agotó su límite: una tarea espera");
    assert_eq!(need(Provider::Codex, two.clone(), "work", 1, Lang::En), "The Codex account Trabajo reached its limit: a task waits");
    assert_eq!(need(Provider::Codex, two, "default", 1, Lang::En), "The Codex account Personal reached its limit: a task waits", "several accounts name the default one too");
    assert_eq!(need(Provider::Codex, alone_named(Provider::Codex), "work", 2, Lang::En), "Codex's usage limit is reached: 2 tasks wait", "a single account is never named");
}

// spec: antigravity-nodes/nodes/blocked-tools-hold-the-task-and-the-account [unit]
// spec: antigravity-nodes/nodes/blocked-tools-card-options [unit]
#[test]
fn the_card_of_an_account_without_alondras_tools_says_it_and_offers_to_try_again_or_move_in_each_language() {
    use alondra_core::antigravity_account::{Access, Settings};
    let mut state = sdk_task();
    let google = |id: &str, name: &str| AccountStatus { antigravity: Some(alondra_core::accounts::AntigravityStatus::of(&Settings::of(Access::Google), false)), ..account(Provider::Antigravity, id, name) };
    let generation = state.lifecycle_of(&"t-1".into()).unwrap().generation();
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.provider = Provider::Antigravity;
    task.account = Some(AccountId::default_account());
    task.final_presentation = None;
    state.accounts = vec![google("default", "Work"), google("home", "Home")];
    state.await_tools(&"t-1".into(), generation);
    state.revision = state.revision.max(state.tasks[&"t-1".into()].revision);
    let turn = state.lifecycle_of(&"t-1".into()).unwrap().turn().expect("its turn runs").to_owned();
    execute(&mut state, alondra_domain_model::Actor::System, alondra_domain_model::Command::RecordTurnBoundary { task_id: "t-1".into(), generation, turn: turn.as_str().to_owned(), failure: None, failed: None });
    let id = state.interactions.values().find(|card| card.system_card == Some(alondra_domain_model::SystemCard::ToolsBlocked)).expect("the task stops on its card").id.clone();
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        let read = |lang| {
            let view = render(&state, &LiveSnapshot::default(), client, lang, &format!("card:{id}"), "");
            let card = card_of(&view);
            let labels: Vec<String> = card.actions.iter().chain(&card.more).map(|action| action.label.trim_start_matches("★ ").to_owned()).collect();
            (card.title.clone(), card.why.clone().unwrap_or_default(), labels)
        };
        let (title, why, labels) = read(Lang::Es);
        assert_eq!(title, "Esta cuenta de Antigravity no deja a los nodos usar las herramientas de Alondra", "{client:?}");
        assert!(why.contains("«Work»"), "{client:?}: {why}");
        assert_eq!(labels[..2], ["Reintentar", "Pasar a «Home»"], "{client:?}");
        let (title, why, labels) = read(Lang::En);
        assert_eq!(title, "This Antigravity account does not let nodes use Alondra's tools", "{client:?}");
        assert!(why.contains("“Work”"), "{client:?}: {why}");
        assert_eq!(labels[..2], ["Try again", "Move to “Home”"], "{client:?}");
    }
    for (lang, said) in [(Lang::En, "Does not let nodes use Alondra's tools"), (Lang::Es, "No deja a los nodos usar las herramientas de Alondra")] {
        let shown = serde_json::to_string(&render(&state, &LiveSnapshot::default(), Client::Tui, lang, "accounts", "")).unwrap();
        assert!(shown.contains(said), "{shown}");
    }
}

/// Signing in again changes nothing for an account with its own key, so its card never asks for it.
// spec: antigravity-keys/signed-out/a-key-refused-during-a-turn-holds-the-task [unit]
#[test]
fn the_card_of_a_key_google_refused_asks_for_another_key_and_never_to_sign_in_in_terminal() {
    use alondra_core::antigravity_account::{Access, Settings};
    let mut antigravity = alondra_core::accounts::AntigravityStatus::of(&Settings::of(Access::ApiKey), true);
    antigravity.key_refused = true;
    let studio = AccountStatus { antigravity: Some(antigravity), state: AccountState::SignedOut, billing: AccountBilling::PayPerUse, ..account(Provider::Antigravity, "studio", "Studio") };
    let why = |accounts: Vec<AccountStatus>, tasks, lang| hold_card(Provider::Antigravity, accounts, "studio", ProviderHold::SignedOut, failing(None, None), tasks, lang).1;
    for accounts in [vec![studio.clone()], vec![studio.clone(), account(Provider::Antigravity, "home", "Home")]] {
        assert_eq!(why(accounts.clone(), 1, Lang::En), "Google refused the key of Studio and a task waits. Set its key in the account's settings, or run alondra accounts set-key antigravity/studio on the Mac, then press I signed in.");
        assert_eq!(why(accounts, 2, Lang::Es), "Google rechazó la clave de Studio y esperan 2 tareas. Pon su clave en los ajustes de la cuenta, o ejecuta alondra accounts set-key antigravity/studio en el Mac; luego pulsa Ya he iniciado sesión.");
    }
}

// spec: antigravity-keys/signed-out/a-key-refused-during-a-turn-holds-the-task [unit]
#[test]
fn accounts_asks_for_another_key_when_google_refused_the_one_an_account_has() {
    use alondra_core::antigravity_account::{Access, Settings};
    let mut state = sdk_task();
    let mut antigravity = alondra_core::accounts::AntigravityStatus::of(&Settings::of(Access::ApiKey), true);
    antigravity.key_refused = true;
    state.accounts = vec![AccountStatus { antigravity: Some(antigravity), state: AccountState::SignedOut, billing: AccountBilling::PayPerUse, ..account(Provider::Antigravity, "studio", "Studio") }];
    for (lang, said) in [(Lang::En, "Google refused this account's key: save another one"), (Lang::Es, "Google rechazó la clave de esta cuenta: guarda otra")] {
        let shown = serde_json::to_string(&render(&state, &LiveSnapshot::default(), Client::Tui, lang, "accounts", "")).unwrap();
        assert!(shown.contains(said), "{shown}");
    }
}
