use super::*;

/// Signing in again changes nothing for an account with its own key, so its card never asks for it.
// spec: antigravity-keys/signed-out/a-key-refused-during-a-turn-holds-the-task
// spec: antigravity-keys/signed-out/the-card-says-how-to-sign-in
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

// spec: antigravity-keys/signed-out/a-key-refused-during-a-turn-holds-the-task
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
