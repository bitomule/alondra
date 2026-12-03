//! A task a usage limit holds goes on with another account in its own native session: whatever
//! step the daemon dies after, the task starts once on the new account, resuming the session it
//! ran in, with no summary of it.
use super::*;
use crate::domain_store::provider_transition::Phase;
use crate::provider_transition::TransitionsOf as _;
use alondra_core::accounts::AccountKey;

fn catalogs(world: &World) {
    use alondra_core::model_selection::{AccountModelCatalog, CatalogModel};
    for account in [AccountId::default_account(), work()] {
        let catalog = AccountModelCatalog {
            account: AccountKey::new(Provider::Claude, account.clone()), revision: format!("catalog-{account}"), measured_at: 1, native_default: Some("claude-fixture".into()),
            models: vec![CatalogModel { model: "claude-fixture".into(), display_name: "Claude fixture".into(), reasoning_efforts: vec!["high".into()], default_reasoning_effort: Some("high".into()), context_window: Some(200_000), input_modalities: vec!["text".into()], is_default: true, hidden: false }],
        };
        run(&world.domain, &Actor::System, &format!("catalog-{account}"), Command::RecordModelCatalog { catalog }).unwrap();
    }
}

async fn within<T>(what: &str, future: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(std::time::Duration::from_secs(30), future).await.unwrap_or_else(|_| panic!("{what} never happened"))
}

/// The Mac as the restarted daemon measures it, with room for one more node.
fn room(world: &World) {
    alondra_engine_admission::measure_machine(&*world.domain, &alondra_core::Machine { memory_total: 16 << 30, memory_available: 12 << 30,
        memory_free_percent: Some(75), cpus: 11, disk_total: 500_000_000_000, disk_available: 100_000_000_000, ..Default::default() },
        alondra_engine_ports::disk::Space { total: 500_000_000_000, free: 100_000_000_000, purgeable: 0 });
    alondra_engine_admission::machine_watch::record_build_room(&*world.domain, alondra_core::now_millis());
}

async fn advance_until_done(world: &World) -> Phase {
    let domain = world.domain.clone() as Arc<dyn alondra_engine_ports::Runtime>;
    for _ in 0..20 {
        match crate::provider_transition::advance(&domain, &TASK.into()).await {
            Ok(Phase::Done) => return Phase::Done,
            Ok(Phase::Aborted) => panic!("the move was aborted"),
            Ok(_) => {}
            Err(error) => panic!("the move stopped: {}", error.message),
        }
    }
    panic!("the move never ended")
}

#[cfg(not(feature = "real-hosts"))]
// spec: usage-hold.move-to-another-account/restart-in-the-middle-starts-once
#[tokio::test]
async fn a_held_task_resumed_elsewhere_starts_once_in_its_session_after_a_restart_at_every_step() {
    for died in [Phase::Draining, Phase::SourceFenced, Phase::ContextReady] {
        let mut world = within("the held task", World::new()).await;
        catalogs(&world);
        let session = world.starts()[0]["session"].as_str().unwrap().to_owned();
        crate::provider_transition::request_resume(&*world.domain, &TASK.into(), AccountKey::new(Provider::Claude, AccountId::default_account())).unwrap();
        *world.domain.selection_changes().crash_at.lock().unwrap() = Some(died);
        let domain = world.domain.clone() as Arc<dyn alondra_engine_ports::Runtime>;
        assert!(within("the first step", crate::provider_transition::advance(&domain, &TASK.into())).await.is_err(), "the daemon dies right after {died:?}");
        world.domain.selection_changes().die();
        within("the restart", world.restart()).await;
        assert_eq!(within("the move", advance_until_done(&world)).await, Phase::Done);
        within("the settled selection", world.until(|domain| domain.read().state().tasks[&TaskId::from(TASK)].pending_selection.is_none())).await;
        room(&world);
        within("the start pass", crate::provider_transition::pass(&(world.domain.clone() as Arc<dyn alondra_engine_ports::Runtime>))).await;
        within("the second start", world.until(|_| world.starts().len() > 1)).await;
        let starts = world.starts();
        assert_eq!(starts.len(), 2, "a restart after {died:?} starts the task once on the new account: {starts:?}");
        assert_eq!(starts[1]["resume"].as_str(), Some(session.as_str()), "it resumes the session it ran in");
        assert_eq!(world.domain.state().unwrap().task_account(&TASK.into()), AccountId::default_account());
        assert_eq!(world.prompts().last().map(String::as_str), Some(MOVED_ON), "it goes on with no summary of its session");
    }
}
