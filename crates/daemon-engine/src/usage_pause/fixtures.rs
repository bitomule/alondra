//! What the tests of the usage pause, here and in the server, start from. No library carries it: each
//! test crate compiles this file as a module, and gives it `crate::test_support` and `crate::engine_opening`.
// implements: usage-hold
use alondra_core::{Millis, now_millis};
use alondra_engine_ports::Runtime;
use alondra_core::usage::{Share, UsageReading, WindowKind, WindowReading};
use std::sync::Arc;

pub fn domain() -> (Arc<dyn Runtime>, crate::test_support::Directory) {
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    let domain = Arc::new(crate::engine_opening::open(&home).unwrap());
    let state = domain.state().unwrap();
    domain.execute_as_system(alondra_domain_model::CommandEnvelope {
        protocol_version: alondra_domain_model::PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: "fixture-claude-account".into(),
        expected_revision: state.revision, command: alondra_domain_model::Command::RecordAccounts {
            accounts: vec![alondra_core::accounts::AccountStatus { antigravity: None, provider: alondra_core::accounts::Provider::Claude,
                id: alondra_core::accounts::AccountId::default_account(), name: "Personal".into(), state: alondra_core::accounts::AccountState::SignedIn,
                native_identity: None, email: None, plan: None, billing: Default::default(), sign_ins: 0, profile: None }], reserve: alondra_core::usage::default_reserve(),
        },
    }).unwrap();
    (domain, home)
}

/// The default account's windows as a node's events report them: `(kind, share used, reset)`.
pub fn measure(domain: &dyn Runtime, windows: &[(WindowKind, f64, Millis)]) {
    let reading = UsageReading {
        windows: windows.iter().map(|(kind, used, resets_at)| WindowReading { kind: kind.clone(), used: Share::of(*used), resets_at: Some(*resets_at), exhausted: false, models: vec![] }).collect(),
        plan: None, complete: false,
    };
    alondra_daemon_engine::usage_probe::record(domain, &alondra_core::accounts::AccountId::default_account(), reading, now_millis());
    alondra_daemon_engine::usage_probe::follow(domain, now_millis());
}

pub fn over_pace_domain() -> (Arc<dyn Runtime>, crate::test_support::Directory) {
    let (domain, home) = domain();
    let reset = now_millis() + 5 * 86_400_000;
    for used in [0.12, 0.53] {
        measure(&*domain, &[(WindowKind::Weekly, used, reset)]);
    }
    assert!(alondra_daemon_engine::usage_probe::usage(&*domain, now_millis()).unwrap().over_pace);
    (domain, home)
}

pub fn the_card(domain: &dyn Runtime, prefix: &str) -> Option<alondra_domain_model::Interaction> {
    domain.state().interactions.values().find(|card| card.id.0.starts_with(prefix) && !card.withdrawn).cloned()
}
