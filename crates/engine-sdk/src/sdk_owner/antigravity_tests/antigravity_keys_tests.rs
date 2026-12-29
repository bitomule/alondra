use super::*;

/// Google refuses the account's key during a turn: the task waits on the sign-in card, and once
/// another key is saved and the user presses «I signed in», a new agy gets that key.
// spec: antigravity-keys/signed-out/a-key-refused-during-a-turn-holds-the-task [unit]
// spec: antigravity-keys/signed-out/new-key-lets-the-task-go-on [unit]
#[test]
fn a_task_whose_key_google_refused_goes_on_in_a_new_agy_with_the_next_key() {
    // assumption: agy logs a session's steps in the table `steps` of `conversations/<session>.db`, with status 3, the prompt's input as `step_type` 14 and Google's errors as `step_type` 17 whose payload holds the error's text, `*` and its `google.rpc.ErrorInfo` as JSON.
    // assumption: agy says what Google refuses as the turn's text and logs it, as a used-up quota, with the HTTP code and status of Google's error and the `google.rpc.ErrorInfo` with its reason, when it has one.
    const NEXT: &str = "AIza-fixture-key-google-takes";
    let slice = Slice::new();
    let studio = AccountId::parse("studio").unwrap();
    let account = AccountKey::new(Provider::Antigravity, studio.clone());
    let script = serde_json::json!([[{"refused": {"code": 401, "status": "UNAUTHENTICATED", "unless_expected": true}}, {"message": "Notes written"}, {"end": "end_turn"}]]);
    let record = configured_behaving(&slice, &studio, Access::ApiKey, script, &[("ALONDRA_FAKE_AGY_LOG", "1"), ("ALONDRA_FAKE_AGY_EXPECTED_KEY", NEXT)]);
    let mut driver = launch(&slice, &studio);
    let held = |slice: &Slice| slice.domain.state().unwrap().claude_held().into_iter().map(|held| held.hold).collect::<Vec<_>>();
    drive_until(&slice, &mut driver, &record, |slice, _| !held(slice).is_empty());
    assert_eq!(held(&slice), [alondra_domain_model::ProviderHold::SignedOut]);
    assert_eq!(account_state(&slice.domain, &studio), alondra_core::accounts::AccountState::SignedOut);
    let secret = alondra_core::antigravity_account::Secret::new(NEXT.into());
    alondra_daemon_engine::accounts::set_credential_authorized(&*slice.domain, &slice._home, &user(), &account, Some(secret), || Ok(())).unwrap();
    let state = slice.domain.state().unwrap();
    let mut accounts = state.accounts.clone();
    for status in &mut accounts { status.state = alondra_core::accounts::AccountState::SignedIn; }
    slice.run(&system(), "the-new-key-checks", Command::RecordAccounts { accounts, reserve: state.account_reserve });
    let card = slice.domain.state().unwrap().claude_held()[0].card.clone();
    crate::sdk_owner::fixtures::answer(&slice.domain, &card, alondra_domain_model::SIGNED_IN);
    drive_until(&slice, &mut driver, &record, |_, driver| driver.host_to_replace());
    let mut next = driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap();
    drive_until(&slice, &mut next, &record, |slice, _| turn_ended(&slice.domain, 2));
    let starts = recorded(&record, "starts.jsonl");
    assert_eq!(starts.iter().map(|start| start["geminiKeyMatches"].as_bool()).collect::<Vec<_>>(), [Some(false), Some(true)], "the new agy got the new key");
    assert!(held(&slice).is_empty());
    assert_eq!(account_state(&slice.domain, &studio), alondra_core::accounts::AccountState::SignedIn);
    next.stop().unwrap();
    assert_assumed(&record, "a_task_whose_key_google_refused_goes_on_in_a_new_agy_with_the_next_key");
}
