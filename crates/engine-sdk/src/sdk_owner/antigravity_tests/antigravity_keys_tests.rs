use super::*;

/// Google refuses the account's key during a turn: the task waits on the sign-in card, and once
/// another key is saved and the user presses «I signed in», a new agy gets that key.
// spec: antigravity-keys/signed-out/a-key-refused-during-a-turn-holds-the-task [unit]
// spec: antigravity-keys/signed-out/new-key-lets-the-task-go-on [unit]
#[test]
fn a_task_whose_key_google_refused_goes_on_in_a_new_agy_with_the_next_key() {
    const NEXT: &str = "AIza-fixture-key-google-takes";
    let slice = Slice::new(&studio(), Access::ApiKey);
    let account = AccountKey::new(Provider::Antigravity, studio());
    slice.model.set_turns(Turns::KeyRefusedUnless(NEXT));
    let mut driver = slice.launch(&studio());
    let held = |slice: &Slice| slice.domain.state().unwrap().claude_held().into_iter().map(|held| held.hold).collect::<Vec<_>>();
    slice.drive_until(&mut driver, |slice, _| !held(slice).is_empty());
    assert_eq!(held(&slice), [alondra_domain_model::ProviderHold::SignedOut]);
    assert_eq!(account_state(&slice.domain, &studio()), alondra_core::accounts::AccountState::SignedOut);
    let secret = alondra_core::antigravity_account::Secret::new(NEXT.into());
    alondra_daemon_engine::accounts::set_credential_authorized(&*slice.domain, &slice.home, &user(), &account, Some(secret), || Ok(())).unwrap();
    let state = slice.domain.state().unwrap();
    let mut accounts = state.accounts.clone();
    for status in &mut accounts { status.state = alondra_core::accounts::AccountState::SignedIn; }
    slice.run(&system(), "the-new-key-checks", Command::RecordAccounts { accounts, reserve: state.account_reserve });
    let card = slice.domain.state().unwrap().claude_held()[0].card.clone();
    crate::sdk_owner::fixtures::answer(&slice.domain, &card, alondra_domain_model::SIGNED_IN);
    slice.drive_until(&mut driver, |_, driver| driver.host_to_replace());
    let mut next = driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap();
    slice.drive_until(&mut next, |slice, _| turn_ended(&slice.domain, 2));
    let keys: Vec<Value> = slice.model.starts().iter().map(|start| start["gemini_key_sha256"].clone()).collect();
    assert_eq!(keys, [key_digest(KEY), key_digest(NEXT)], "the new agy got the new key");
    assert!(held(&slice).is_empty());
    assert_eq!(account_state(&slice.domain, &studio()), alondra_core::accounts::AccountState::SignedIn);
    next.stop().unwrap();
}
