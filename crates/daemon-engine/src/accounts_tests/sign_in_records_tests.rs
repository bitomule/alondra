use super::*;

/// Three tasks of the default account of `provider`, held by its expired sign-in, and when the
/// first and the last of them stopped.
fn three_wait_for_the_sign_in(domain: &Arc<DomainRuntime>, provider: Provider) -> (i64, i64) {
    use alondra_domain_model::{Actor, LaunchPlan, LifecycleRecord, RuntimeObservation, SdkApiFailure, TaskId};
    let run = |actor: Actor, command: Command| {
        domain.execute_fixture(&actor, CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: domain.read().state().data_epoch.clone(),
            command_id: format!("fixture-wait-{}", alondra_foundation::random_hex(16)).into(), expected_revision: 0, command }).unwrap();
    };
    run(Actor::User { user_id: "device:d".into() }, Command::CreateRequest { request_id: "r".into(), body: "Build".into(), auto_merge: false, maintenance: false, message: false });
    run(Actor::Orchestrator { generation: 0 }, Command::TitleRequest { request_id: "r".into(), title: "Build".into() });
    for (task, node) in [("t", "a"), ("u", "b"), ("v", "c")] {
        run(Actor::System, Command::RegisterAgent { agent_id: node.into(), name: node.into(), at: 0 });
        run(Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: task.into(), request_id: "r".into(),
            title: format!("Build {task}"), agent_id: None, review_prs: false, dependencies: Default::default(), stack: None, launch: Some(LaunchPlan::new("node", "/tmp")) });
        crate::domain_store::admit_through_sdk_on(domain, provider, &task.into(), node);
        let LifecycleRecord::Planned { input } = domain.read().state().lifecycle_journal[&TaskId::from(task)][0].clone() else { panic!("planned first") };
        run(Actor::System, Command::RecordRuntimeFacts { task_id: task.into(), generation: 1, facts: vec![
            RuntimeObservation::ResourceAvailable, RuntimeObservation::TurnStarted { turn: "turn-1".into(), input } ] });
    }
    for task in ["t", "u", "v"] {
        run(Actor::System, Command::RecordTurnBoundary { task_id: task.into(), generation: 1, turn: "turn-1".into(), failed: None,
            failure: Some(SdkApiFailure { error: "authentication_failed".into(), status: Some(401), resets_at: None, ..Default::default() }) });
    }
    let raised: Vec<_> = domain.read().state().sign_in_holds().into_iter().map(|held| domain.read().state().interactions[&held.card].order).collect();
    assert_eq!(raised.len(), 3);
    let times = domain.own_read().revision_times(&raised).unwrap();
    (*times.values().min().unwrap(), *times.values().max().unwrap())
}

fn claude_record(worked: i64) -> String {
    serde_json::json!({"oauthAccount": {"emailAddress": "me@example.org", "profileFetchedAt": worked}, "numStartups": 4}).to_string()
}

fn codex_record(worked: &str) -> String {
    serde_json::json!({"tokens": {"access_token": "not read"}, "last_refresh": worked}).to_string()
}

fn sign_in_cards_open(domain: &DomainRuntime) -> usize {
    let read = domain.read();
    let state = read.state();
    state.interactions.values().filter(|card| alondra_domain_model::ProviderHold::of(card) == Some(alondra_domain_model::ProviderHold::SignedOut) && state.open(card)).count()
}

const MINUTES: i64 = 60_000;

// 2026-12-31: the user signed in again and the cards of five tasks stayed, since nothing told
// Alondra the session worked.
// spec: usage-hold/signed-out-account-keeps-its-work/the-sign-in-the-provider-s-program-records-ends-only-the-waits-that-began-before-it
#[test]
fn a_session_claude_records_after_the_tasks_stopped_lets_them_go_on() {
    for (after, cards) in [(true, 0), (false, 3)] {
        let claude = InstalledClaude::new();
        claude.install("2.1.354", &["opus"]);
        claude.check();
        let (first, last) = three_wait_for_the_sign_in(&claude.domain, Provider::Claude);
        claude.check();
        assert_eq!(sign_in_cards_open(&claude.domain), 3, "Claude saying it is signed in proves nothing");
        std::fs::write(claude.f.user_home.join(".claude.json"), claude_record(if after { last + 5 * MINUTES } else { first - 3 * MINUTES })).unwrap();
        claude.check();
        assert_eq!(sign_in_cards_open(&claude.domain), cards, "recorded after the stop: {after}");
        assert_eq!(claude.domain.read().state().sign_in_holds().len(), cards);
        let account = claude.domain.read().state().accounts.iter().find(|account| account.provider == Provider::Claude).unwrap().state;
        assert_eq!(account == AccountState::SignedIn, after);
    }
}

// spec: usage-hold/signed-out-account-keeps-its-work/the-sign-in-the-provider-s-program-records-ends-only-the-waits-that-began-before-it
#[test]
fn a_session_codex_records_after_the_tasks_stopped_lets_them_go_on() {
    for (after, cards) in [(true, 0), (false, 3)] {
        let f = fixture();
        let domain = Arc::new(crate::wiring::open(&f.home).unwrap());
        enable_programs(&domain, &f, Provider::Codex, "/usr/bin:/bin");
        let mut config = AccountsConfig::fresh();
        config.connect(Provider::Codex);
        std::fs::write(alondra_core::options::path_in(&f.home), config.to_toml()).unwrap();
        alondra_engine_doubles::accounts::of(domain.ports()).answer_codex(None, Ok(alondra_engine_doubles::accounts::codex_fixture()));
        check(&*domain, &f.home);
        three_wait_for_the_sign_in(&domain, Provider::Codex);
        check(&*domain, &f.home);
        assert_eq!(sign_in_cards_open(&domain), 3, "Codex saying it is signed in proves nothing");
        std::fs::create_dir_all(f.user_home.join(".codex")).unwrap();
        std::fs::write(f.user_home.join(".codex/auth.json"), codex_record(if after { "2999-12-31T15:08:05.123456Z" } else { "2020-12-31T15:00:05.123456Z" })).unwrap();
        check(&*domain, &f.home);
        assert_eq!(sign_in_cards_open(&domain), cards, "recorded after the stop: {after}");
        assert_eq!(domain.read().state().sign_in_holds().len(), cards);
    }
}

// spec: usage-hold/signed-out-account-keeps-its-work/the-sign-in-the-provider-s-program-records-ends-only-the-waits-that-began-before-it
#[tokio::test]
async fn a_session_recorded_while_a_task_waits_asks_for_a_check_of_the_accounts() {
    let claude = InstalledClaude::new();
    claude.install("2.1.354", &["opus"]);
    claude.check();
    let (_, last) = three_wait_for_the_sign_in(&claude.domain, Provider::Claude);
    let record = claude.f.user_home.join(".claude.json");
    std::fs::write(&record, claude_record(last - 9 * MINUTES)).unwrap();
    let following = tokio::spawn(crate::sign_in_records::follow(claude.domain.clone(), claude.f.home.clone()));
    claude.domain.live().account_check.notified().await;
    let replaced = claude.f.user_home.join(".claude.json.tmp");
    for worked in [last + MINUTES, last + 2 * MINUTES] {
        std::fs::write(&replaced, claude_record(worked)).unwrap();
        std::fs::rename(&replaced, &record).unwrap();
        claude.domain.live().account_check.notified().await;
    }
    following.abort();
    assert!(following.await.unwrap_err().is_cancelled());
}
