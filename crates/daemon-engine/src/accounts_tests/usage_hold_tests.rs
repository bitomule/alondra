use super::*;

// spec: usage-hold/signed-out-account-keeps-its-work/new-work-waits-for-the-signed-out-account
#[test]
fn new_work_the_distribution_gives_to_a_signed_out_account_waits_for_its_sign_in() {
    let f = fixture(); let domain = personal_and_work(&f);
    left(&domain, &personal(), 0.46); left(&domain, &work_key(), 0.28);
    assert_eq!(select_for_launch(&domain, &f.home, &new_task(), SIGN_OUT_NOW).unwrap().account, personal(), "the distribution prefers Personal");
    sign_in_of_personal(&domain, AccountState::SignedOut);
    let refused = select_for_launch(&domain, &f.home, &new_task(), SIGN_OUT_NOW).unwrap_err();
    assert_eq!(refused.code, "account_signed_out");
    assert!(refused.message.contains("Personal"), "{}", refused.message);
    record_account_command(&domain, Command::RecordAccounts { accounts: vec![claude_status(&personal(), "Personal", AccountState::SignedIn),
        claude_status(&work_key(), "Work", AccountState::SignedIn)], reserve: alondra_core::usage::default_reserve() });
    let models_unread = select_for_launch(&domain, &f.home, &new_task(), SIGN_OUT_NOW).unwrap_err();
    assert_eq!(models_unread.code, "account_check_in_progress", "signed in again with its models not read yet, the work still waits for Personal");
    assert!(models_unread.message.contains("Personal"), "{}", models_unread.message);
    offers_the_fixture_model(&domain, personal());
    assert_eq!(select_for_launch(&domain, &f.home, &new_task(), SIGN_OUT_NOW).unwrap().account, personal());
}

// spec: usage-hold/signed-out-account-keeps-its-work/new-work-goes-where-the-distribution-sends-it
#[test]
fn new_work_the_distribution_gives_to_another_account_starts_there() {
    let f = fixture(); let domain = personal_and_work(&f);
    left(&domain, &personal(), 0.20); left(&domain, &work_key(), 0.70);
    sign_in_of_personal(&domain, AccountState::SignedOut);
    assert_eq!(select_for_launch(&domain, &f.home, &new_task(), SIGN_OUT_NOW).unwrap().account, work_key());
}

// spec: usage-hold/signed-out-account-keeps-its-work/task-with-a-conversation-waits
#[test]
fn a_task_whose_conversation_runs_on_a_signed_out_account_waits_for_it() {
    let f = fixture(); let domain = personal_and_work(&f);
    left(&domain, &personal(), 0.20); left(&domain, &work_key(), 0.70);
    sign_in_of_personal(&domain, AccountState::SignedOut);
    let refused = select_for_node(&domain, &f.home, &new_task(), Some(&personal()), None, SIGN_OUT_NOW).unwrap_err();
    assert_eq!(refused.code, "account_signed_out");
    assert!(refused.message.contains("Personal"), "{}", refused.message);
}

// spec: usage-hold/signed-out-account-keeps-its-work/orchestrator-waits-for-its-account
#[test]
fn the_orchestrator_waits_for_the_sign_in_of_the_account_its_conversation_runs_on() {
    let f = fixture(); let domain = personal_and_work(&f);
    let orchestrator = alondra_core::model_selection::TaskSelection::automatic(alondra_core::model_selection::ModelProfile::Orchestrator);
    left(&domain, &personal(), 0.20); left(&domain, &work_key(), 0.70);
    sign_in_of_personal(&domain, AccountState::SignedOut);
    let refused = <crate::wiring::Engine as alondra_engine_ports::orchestrator::OrchestratorEngine>::select_account(
        &crate::wiring::Engine, &domain, &f.home, &orchestrator, Some(&personal()), SIGN_OUT_NOW).unwrap_err();
    assert_eq!(refused.code, "account_signed_out");
    assert!(refused.message.contains("Personal"), "{}", refused.message);
    sign_in_of_personal(&domain, AccountState::SignedIn);
    let chosen = <crate::wiring::Engine as alondra_engine_ports::orchestrator::OrchestratorEngine>::select_account(
        &crate::wiring::Engine, &domain, &f.home, &orchestrator, Some(&personal()), SIGN_OUT_NOW).unwrap();
    assert_eq!(chosen.account, personal());
}

// spec: usage-hold/signed-out-account-keeps-its-work/never-measured-account-holds-no-work
#[test]
fn a_signed_out_account_never_measured_holds_no_work() {
    let f = fixture(); let domain = personal_and_work(&f);
    left(&domain, &work_key(), 0.28);
    sign_in_of_personal(&domain, AccountState::SignedOut);
    assert_eq!(select_for_launch(&domain, &f.home, &new_task(), SIGN_OUT_NOW).unwrap().account, work_key());
    record_account_command(&domain, Command::RecordDistribution { policy: Policy::Chain, move_when_exhausted: false });
    assert_eq!(select_for_launch(&domain, &f.home, &new_task(), SIGN_OUT_NOW).unwrap().account, work_key(), "Personal comes first in the user's order");
}

// spec: usage-hold/signed-out-account-keeps-its-work/used-up-account-holds-no-work
#[test]
fn a_signed_out_account_whose_week_is_used_up_holds_no_work() {
    let f = fixture(); let domain = personal_and_work(&f);
    week_used_up(&domain, &personal()); left(&domain, &work_key(), 0.28);
    sign_in_of_personal(&domain, AccountState::SignedOut);
    assert_eq!(select_for_launch(&domain, &f.home, &new_task(), SIGN_OUT_NOW).unwrap().account, work_key());
    record_account_command(&domain, Command::RecordDistribution { policy: Policy::Chain, move_when_exhausted: false });
    assert_eq!(select_for_launch(&domain, &f.home, &new_task(), SIGN_OUT_NOW).unwrap().account, work_key(), "Personal comes first in the user's order");
}

// spec: usage-hold/signed-out-account-keeps-its-work/a-signed-out-account-whose-last-reading-shows-its-session-used-up-holds-no-work
#[test]
fn a_signed_out_account_whose_session_is_used_up_holds_no_work() {
    let f = fixture(); let domain = personal_and_work(&f);
    left(&domain, &personal(), 0.0); left(&domain, &work_key(), 0.28);
    sign_in_of_personal(&domain, AccountState::SignedOut);
    record_account_command(&domain, Command::RecordDistribution { policy: Policy::Chain, move_when_exhausted: false });
    assert_eq!(select_for_launch(&domain, &f.home, &new_task(), SIGN_OUT_NOW).unwrap().account, work_key(), "Personal comes first in the user's order");
}
