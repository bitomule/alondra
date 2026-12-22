//! The engine suite of the component `account-usage`: choosing the account of a task records the
//! provider that could not take it.
use super::orchestrator_tools_tests::{exhaust_claude, launch_body, opus_and_fable_world};
use crate::engine_fixtures::orchestrator_tools::*;
use alondra_core::accounts::{AccountId, Provider};
use alondra_core::model_selection::{ModelKey, ModelProfile, TaskSelection};
use alondra_daemon_engine::domain_orchestrator_tools::native_launch;
use alondra_domain_model::{Actor, Command, TaskId};
use serde_json::json;

fn exhaust_codex(f: &Fixture) {
    let now = alondra_core::now_millis();
    command(&f.domain, Actor::System, Command::RecordAccountUsage {
        provider: Provider::Codex, account: AccountId::default_account(),
        reading: alondra_core::codex_account::parse_rate_limits(&json!({"rateLimits":{"primary":{
            "usedPercent":100,"windowDurationMins":300,"resetsAt":now/1000+3600}}}), None).unwrap(),
        at: now, day: alondra_daemon_engine_model::local_day(now),
    });
}

fn sonnet_world() -> Fixture {
    let f = bare_world();
    connect_claude_and_codex(&f);
    for mut catalog in f.domain.state().unwrap().model_catalogs.clone() {
        catalog.native_default = Some(catalog.models[0].model.clone());
        command(&f.domain, Actor::System, Command::RecordModelCatalog { catalog });
    }
    f
}

fn chosen(f: &Fixture, model: &str) -> (Provider, TaskSelection) {
    let file = crate::options::options_at(&f.home).unwrap();
    let requested = file.orchestrator_defaults(None, None);
    let task = f.domain.state().unwrap().tasks[&TaskId::from("t")].clone();
    let body = launch_body(f, json!({"model": model}));
    let (resolved, account, _) = native_launch(&*f.domain, &f.home, &task, &requested, &file, &body, Default::default()).unwrap().unwrap();
    (account.provider, resolved.selection.unwrap())
}

// spec: account-usage/unavailable-provider/routing-records-the-provider [unit]
#[test]
fn choosing_the_account_of_a_task_that_could_not_use_its_first_provider_records_that_provider() {
    super::wired();
    let sonnet = sonnet_world();
    exhaust_codex(&sonnet);
    let (provider, selection) = chosen(&sonnet, "sonnet");
    assert_eq!((provider, selection.unavailable_provider), (Provider::Claude, Some(Provider::Codex)));

    let opus = opus_and_fable_world();
    exhaust_claude(&opus);
    let (provider, selection) = chosen(&opus, "claude/opus");
    assert_eq!((provider, selection.unavailable_provider), (Provider::Codex, Some(Provider::Claude)));
}

// spec: account-usage/unavailable-provider/first-choice-records-nothing [unit]
#[test]
fn a_task_its_first_provider_takes_records_no_unavailable_provider() {
    super::wired();
    let (provider, selection) = chosen(&sonnet_world(), "sonnet");
    assert_eq!((provider, selection.unavailable_provider), (Provider::Codex, None));
}

// spec: account-usage/unavailable-provider/record-survives-a-restart [unit]
#[test]
fn the_recorded_provider_is_still_there_after_the_daemon_restarts() {
    super::wired();
    let f = sonnet_world();
    let mut selection = TaskSelection::automatic(ModelProfile::Implementation);
    selection.request_model(Some(ModelKey::parse_wire("claude/sonnet").unwrap()));
    selection.unavailable_provider = Some(Provider::Codex);
    command(&f.domain, Actor::System, Command::RecordTaskSelection { task_id: TaskId::from("t"), selection, pending: None });
    let restarted = crate::engine_fixtures::open(&f.home).unwrap();
    let read = restarted.read();
    let kept = read.state().tasks[&TaskId::from("t")].selection.as_ref().and_then(|selection| selection.unavailable_provider);
    assert_eq!(kept, Some(Provider::Codex));
}
