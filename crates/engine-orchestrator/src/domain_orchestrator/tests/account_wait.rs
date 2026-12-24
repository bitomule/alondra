//! The orchestrator goes on in the conversation it has: while the account that conversation runs
//! on is signed out, it waits for that account's sign-in instead of starting on another account.
use super::testing::fixture;
use super::*;
use alondra_core::accounts::{AccountBilling, AccountId, AccountKey};
use alondra_core::model_selection::{AccountModelCatalog, CatalogModel};
use crate::orchestrator_conversation::{Conversation, Migration};

fn record(domain: &dyn alondra_engine_ports::Runtime, id: &str, command: Command) {
    let state = domain.state();
    domain.execute_as_system(CommandEnvelope {
        protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(),
        command_id: id.into(), expected_revision: state.revision, command,
    }).unwrap();
}

fn status(key: &AccountKey, name: &str, state: AccountState) -> AccountStatus {
    AccountStatus { antigravity: None, provider: Provider::Claude, id: key.account.clone(), name: name.into(), state,
        native_identity: None, email: None, plan: None, billing: AccountBilling::default(), sign_ins: 0, profile: None }
}

// spec: usage-hold/signed-out-account-keeps-its-work/orchestrator-waits-for-its-account [unit]
#[tokio::test]
async fn the_orchestrator_waits_for_the_sign_in_of_its_conversation_account_while_another_has_a_session() {
    let f = fixture();
    let domain = &*f.executor.domain;
    let (default, work) = (AccountKey::native(Provider::Claude), AccountKey::new(Provider::Claude, AccountId::parse("work").unwrap()));
    record(domain, "two-accounts", Command::RecordAccounts {
        accounts: vec![status(&default, "Default", AccountState::SignedOut), status(&work, "Work", AccountState::SignedIn)],
        reserve: alondra_core::usage::default_reserve() });
    record(domain, "two-accounts-order", Command::RecordAccountConfiguration { order: vec![default.clone(), work.clone()], version: "two-accounts".into() });
    let catalog = AccountModelCatalog { account: work.clone(), revision: "fixture-models".into(), native_default: None, measured_at: now_millis(),
        models: vec![CatalogModel { model: "opus".into(), display_name: "Native fixture model".into(), reasoning_efforts: vec![], default_reasoning_effort: None,
            context_window: Some(200000), input_modalities: vec!["text".into()], is_default: false, hidden: false }] };
    record(domain, "work-models", Command::RecordModelCatalog { catalog });
    let mut runtime = load(&f.executor.home).unwrap();
    runtime.conversation = Some(Conversation::new("conversation-on-default".into(), &default, now_millis(), Migration::First));
    save(&f.executor.home, &runtime).unwrap();

    f.ask(1, "Where do I put change 1?");
    f.tick().await;
    assert_eq!(f.starts().len(), 0, "the batch does not start on Work while Default, its conversation's account, is signed out");
    assert!(load(&f.executor.home).unwrap().active_run.is_none());
    assert!(domain.engine().account_wait().is_waiting(), "the orchestrator waits for the sign-in of Default");
}
