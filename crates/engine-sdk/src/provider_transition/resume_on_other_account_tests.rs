//! A task a usage limit holds goes on with another account in its own native session: whatever
//! step the daemon dies after, the task starts once on the new account, resuming the session it
//! ran in, with no summary of it.
use super::*;
use crate::domain_store::provider_transition::Phase;
use crate::contexts::ContextsOf as _;
use crate::provider_transition::TransitionsOf as _;
use alondra_core::accounts::AccountKey;

fn catalogs(world: &World) {
    for account in [AccountId::default_account(), work()] {
        catalog(world, account, &["claude-fixture"]);
    }
}

fn catalog(world: &World, account: AccountId, models: &[&str]) {
    use alondra_core::model_selection::{AccountModelCatalog, CatalogModel};
    let catalog = AccountModelCatalog {
        account: AccountKey::new(Provider::Claude, account.clone()), revision: format!("catalog-{account}-{}", models.join("-")), measured_at: 1, native_default: Some("claude-fixture".into()),
        models: models.iter().map(|model| CatalogModel { model: (*model).into(), display_name: (*model).into(), reasoning_efforts: vec!["high".into()], default_reasoning_effort: Some("high".into()), context_window: Some(200_000), input_modalities: vec!["text".into()], is_default: *model == "claude-fixture", hidden: false }).collect(),
    };
    run(&world.domain, &Actor::System, &format!("catalog-{account}-{}", models.join("-")), Command::RecordModelCatalog { catalog }).unwrap();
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

/// The starts so far, once Claude took the prompt of the start on the new account: a host records
/// its start before the prompt that came with it.
async fn started_on_the_new_account(world: &World) -> Vec<serde_json::Value> {
    let model = world.hosts.model().clone();
    let taken = alondra_core::clock::spawn_blocking_unwatched(move || model.until_prompts(std::time::Duration::from_secs(30), |prompts| prompts.iter().any(|prompt| prompt == MOVED_ON)));
    taken.await.unwrap().unwrap_or_else(|prompts| panic!("the new account never got the task's prompt: {prompts:?}"));
    world.starts()
}

// spec: usage-hold/move-to-another-account/restart-in-the-middle-starts-once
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
        let starts = started_on_the_new_account(&world).await;
        assert_eq!(starts.len(), 2, "a restart after {died:?} starts the task once on the new account: {starts:?}");
        assert_eq!(starts[1]["resume"].as_str(), Some(session.as_str()), "it resumes the session it ran in");
        assert_eq!(world.domain.state().unwrap().task_account(&TASK.into()), AccountId::default_account());
        assert_eq!(world.prompts().last().map(String::as_str), Some(MOVED_ON), "it goes on with no summary of its session");
    }
}

const DAY: alondra_core::Millis = 24 * 60 * 60 * 1000;

/// The weekly reading of `account`: `used` of its week, out of it until `resets_at` when full.
fn usage(world: &World, account: AccountId, used: f64, resets_at: Option<alondra_core::Millis>) {
    use alondra_core::usage::{Share, UsageReading, WindowKind, WindowReading};
    let window = WindowReading { kind: WindowKind::Weekly, used: Share::of(used), resets_at, exhausted: used >= 1.0, models: vec![] };
    let now = alondra_core::now_millis();
    run(&world.domain, &Actor::System, &format!("usage-{account}-{used}-{now}"), Command::RecordAccountUsage { provider: Provider::Claude, account,
        reading: UsageReading { plan: None, complete: false, windows: vec![window] }, at: now, day: alondra_daemon_engine_model::local_day(now) }).unwrap();
}

/// The task held on "work" until `resets_at`, with "default" at `default_used` of its week.
async fn held(default_used: f64, resets_at: Option<alondra_core::Millis>) -> World {
    held_by(World::new(), default_used, resets_at).await
}

async fn held_by(world: impl std::future::Future<Output = World>, default_used: f64, resets_at: Option<alondra_core::Millis>) -> World {
    let world = within("the held task", world).await;
    catalogs(&world);
    usage(&world, work(), 1.0, resets_at);
    usage(&world, AccountId::default_account(), default_used, None);
    world
}

async fn look(world: &World) {
    within("the pass", crate::provider_transition::pass(&(world.domain.clone() as Arc<dyn alondra_engine_ports::Runtime>))).await;
}

fn selection(world: &World, change: impl FnOnce(&mut alondra_core::model_selection::TaskSelection)) {
    let state = world.domain.state().unwrap();
    let mut selection = state.tasks[&TaskId::from(TASK)].selection.clone().unwrap_or_else(|| alondra_core::model_selection::TaskSelection::automatic(alondra_core::model_selection::ModelProfile::Implementation));
    change(&mut selection);
    run(&world.domain, &Actor::System, "selection", Command::RecordTaskSelection { task_id: TASK.into(), selection, pending: None }).unwrap();
}

/// The task goes on once on "default", in the session it ran in on "work", with no summary of it.
async fn goes_on_on_default(world: &World, session: &str) {
    assert!(world.domain.state().unwrap().tasks[&TaskId::from(TASK)].pending_selection.is_some(), "the pass moves the task");
    assert_eq!(within("the move", advance_until_done(world)).await, Phase::Done);
    room(world);
    world.hosts.model().take_prompts_when_awaited();
    look(world).await;
    let starts = started_on_the_new_account(world).await;
    assert_eq!(starts.len(), 2, "one host starts on the new account: {starts:?}");
    assert_eq!(starts[1]["resume"].as_str(), Some(session), "it resumes the session it ran in");
    assert_eq!(world.domain.state().unwrap().task_account(&TASK.into()), AccountId::default_account(), "the task's account is the new one");
    assert_eq!(world.prompts().last().map(String::as_str), Some(MOVED_ON), "its first input holds no summary of its session");
}

async fn stays_on_work(world: &World) {
    look(world).await;
    assert!(world.domain.state().unwrap().tasks[&TaskId::from(TASK)].pending_selection.is_none(), "nothing moves the task");
    assert_eq!(world.starts().len(), 1, "no host starts for it");
    let state = world.domain.state().unwrap();
    assert!(state.held_by_limit(&TASK.into()).is_some(), "it still waits on the limit of its account");
    assert_eq!(state.task_account(&TASK.into()), work());
}

// spec: usage-hold/move-to-another-account/moves-when-the-cache-expires-before-the-reset
#[tokio::test]
async fn a_held_task_whose_cache_expires_before_a_reset_days_away_goes_on_on_the_account_with_room() {
    let world = held(0.1, Some(alondra_core::now_millis() + 3 * DAY)).await;
    let session = world.starts()[0]["session"].as_str().unwrap().to_owned();
    look(&world).await;
    goes_on_on_default(&world, &session).await;
}

// spec: usage-hold/move-to-another-account/unknown-reset-moves
#[tokio::test]
async fn a_held_task_whose_reset_nobody_knows_goes_on_on_the_account_with_room() {
    let refused = async {
        let world = World::with_accounts(true);
        world.launch_refused("rate-limited-without-reset").await;
        world
    };
    let world = held_by(refused, 0.1, None).await;
    let session = world.starts()[0]["session"].as_str().unwrap().to_owned();
    assert_eq!(world.domain.state().unwrap().claude_held().into_iter().find(|held| held.task == TaskId::from(TASK)).and_then(|held| held.resets_at), None, "Claude said nothing of the reset");
    look(&world).await;
    goes_on_on_default(&world, &session).await;
}

// spec: usage-hold/move-to-another-account/unknown-last-request-moves
#[tokio::test]
async fn a_held_task_whose_last_request_nobody_knows_goes_on_although_the_reset_is_near() {
    let world = held(0.1, Some(alondra_core::now_millis() + DAY / 48)).await;
    let session = world.starts()[0]["session"].as_str().unwrap().to_owned();
    assert_eq!(world.domain.contexts().last_request(&TASK.into()), None, "the last request of its conversation is unknown");
    look(&world).await;
    goes_on_on_default(&world, &session).await;
}

// spec: usage-hold/move-to-another-account/room-later-moves-on-the-reading
#[tokio::test]
async fn a_held_task_waits_until_a_reading_shows_another_account_with_room() {
    let world = held(1.0, Some(alondra_core::now_millis() + 3 * DAY)).await;
    let session = world.starts()[0]["session"].as_str().unwrap().to_owned();
    stays_on_work(&world).await;
    usage(&world, AccountId::default_account(), 0.15, None);
    look(&world).await;
    goes_on_on_default(&world, &session).await;
}

// spec: usage-hold/move-to-another-account/pinned-account-waits
#[tokio::test]
async fn a_held_task_the_user_pinned_to_its_account_waits_on_it() {
    let world = held(0.1, Some(alondra_core::now_millis() + 3 * DAY)).await;
    selection(&world, |selection| { selection.account = Some(AccountKey::new(Provider::Claude, work())); selection.account_pinned = true; });
    stays_on_work(&world).await;
}

// spec: usage-hold/move-to-another-account/pinned-model-not-offered-waits
#[tokio::test]
async fn a_held_task_pinned_to_a_model_the_other_account_does_not_offer_waits() {
    let world = held(0.1, Some(alondra_core::now_millis() + 3 * DAY)).await;
    selection(&world, |selection| {
        selection.requested = Some(alondra_core::model_selection::ModelKey { provider: Provider::Claude, model: "claude-pinned".into() });
        selection.allow_model_substitution = false;
    });
    stays_on_work(&world).await;
    catalog(&world, AccountId::default_account(), &["claude-fixture", "claude-pinned"]);
    look(&world).await;
    assert!(world.domain.state().unwrap().tasks[&TaskId::from(TASK)].pending_selection.is_some(), "once the other account offers the pinned model, the task goes on there");
}

// spec: usage-hold/move-to-another-account/separate-conversations-wait
#[tokio::test]
async fn a_held_task_waits_when_the_other_account_does_not_read_its_conversations() {
    let world = held(0.1, Some(alondra_core::now_millis() + 3 * DAY)).await;
    let projects = alondra_core::accounts::folder(&world.home, &work()).unwrap().join("projects");
    std::fs::remove_file(&projects).unwrap();
    std::fs::DirBuilder::new().mode(0o700).create(&projects).unwrap();
    stays_on_work(&world).await;
    assert!(world.prompts().iter().all(|prompt| prompt != MOVED_ON), "no new conversation starts for it");
}

// spec: usage-hold/move-to-another-account/moving-off-waits
// spec: usage-hold/move-to-another-account/moving-off-resumed-waits
#[tokio::test]
async fn with_moving_a_node_off_a_held_or_resumed_task_waits_on_its_account() {
    let off = async {
        let world = World::with_accounts(false);
        world.launch_limited().await;
        world
    };
    let world = held_by(off, 0.1, Some(alondra_core::now_millis() + 3 * DAY)).await;
    stays_on_work(&world).await;
    // Only a turn the model plays is refused by the account's limit.
    world.hosts.model().set_turns(alondra_claude_host_model::Turns::Played);
    world.hosts.model().set_weekly_limit(WORK, Some(alondra_core::now_millis() + 3 * DAY));
    let held = world.domain.state().unwrap().held_by_limit(&TASK.into()).unwrap().card;
    pause_and_resume(&world).await;
    within("the refusal of the resumed turn", world.until(|domain| domain.read().state().held_by_limit(&TASK.into()).is_some_and(|hold| hold.card != held))).await;
    assert!(!crate::provider_transition::resume_elsewhere(&*world.domain, &TASK.into()), "nor does a resume that finds no host of it");
    look(&world).await;
    let state = world.domain.state().unwrap();
    assert!(state.tasks[&TaskId::from(TASK)].pending_selection.is_none(), "resuming it moves nothing");
    assert_eq!(state.task_account(&TASK.into()), work());
    assert!(state.held_by_limit(&TASK.into()).is_some(), "it waits on the limit of its account");
    world.set_moving(true);
    assert!(crate::provider_transition::resume_elsewhere(&*world.domain, &TASK.into()), "once the user turns moving on, resuming it takes it to the account with room");
    assert!(world.domain.state().unwrap().tasks[&TaskId::from(TASK)].pending_selection.is_some());
}

// spec: usage-hold/move-to-another-account/moving-off-by-hand-moves
#[tokio::test]
async fn with_moving_a_node_off_the_user_still_moves_a_held_task_by_hand() {
    let off = async {
        let world = World::with_accounts(false);
        world.launch_limited().await;
        world
    };
    let world = held_by(off, 0.1, Some(alondra_core::now_millis() + 3 * DAY)).await;
    // A launch records the model its execution runs, which this fixture's launch leaves out.
    selection(&world, |selection| selection.effective = Some(alondra_core::model_selection::ModelSelection {
        model: alondra_core::model_selection::ModelKey { provider: Provider::Claude, model: "claude-fixture".into() }, reasoning_effort: Some("high".into()), catalog_revision: format!("catalog-{}-claude-fixture", work()),
    }));
    stays_on_work(&world).await;
    let stamp = world.domain.state().unwrap().task_selection_stamp(&TASK.into()).unwrap();
    let (model, before) = (world.hosts.model().clone(), world.hosts.prompts().len());
    crate::provider_transition::request_move(&*world.domain, &Actor::User { user_id: "ana".into() }, &TASK.into(), AccountKey::new(Provider::Claude, AccountId::default_account()), &stamp, || Ok(())).unwrap();
    assert_eq!(within("the move", advance_until_done(&world)).await, Phase::Done);
    room(&world);
    look(&world).await;
    let taken = alondra_core::clock::spawn_blocking_unwatched(move || model.until_prompts(std::time::Duration::from_secs(30), |prompts| prompts.len() > before));
    within("the prompt of the new host", taken).await.unwrap().unwrap_or_else(|prompts| panic!("the new account never got a prompt: {prompts:?}"));
    look(&world).await;
    let starts = world.starts();
    assert_eq!(starts.len(), 2, "one host starts after the move: {starts:?}");
    assert_ne!(starts[1]["config"], starts[0]["config"], "it runs on the account the user chose, not on the held one");
    assert_eq!(world.domain.state().unwrap().task_account(&TASK.into()), AccountId::default_account(), "the task's account is the one the user chose");
}

/// The user pauses the task's node and resumes it, as the task's actions do.
async fn pause_and_resume(world: &World) {
    use alondra_engine_ports::gate::GateOf as _;
    let (node, now) = (world.node(), alondra_core::now_millis());
    world.domain.gate().pause_by_user(&node.0, now).unwrap();
    assert!(world.domain.gate().resume_now(&node.0, now), "the user resumes it");
    room(world);
    within("the gate's look", alondra_engine_admission::admission::pass(&*world.domain, &world.home)).await.unwrap();
}

async fn no_card_asks_to_relaunch(world: &World) {
    within("the start pass", crate::start_retries::react(&*world.domain, &world.home)).await.unwrap();
    let state = world.domain.state().unwrap();
    let facts = crate::start_failures::facts(&*world.domain, &state).unwrap();
    assert_eq!(facts[&TaskId::from(TASK)].start, alondra_domain_model::Start::Moving, "the done move owns the task's start");
    assert!(state.open_start_problem(&TASK.into()).is_none(), "no card asks to relaunch or cancel the task");
}

#[tokio::test]
async fn a_restart_while_a_moved_task_waits_for_a_slot_keeps_it_waiting_without_a_card() {
    let mut world = within("the held task", World::new()).await;
    catalogs(&world);
    crate::provider_transition::request_resume(&*world.domain, &TASK.into(), AccountKey::new(Provider::Claude, AccountId::default_account())).unwrap();
    assert_eq!(within("the move", advance_until_done(&world)).await, Phase::Done);
    no_card_asks_to_relaunch(&world).await;
    within("the restart", world.restart()).await;
    no_card_asks_to_relaunch(&world).await;
    assert_eq!(world.starts().len(), 1, "nothing starts while there is no slot");
    room(&world);
    look(&world).await;
    let starts = started_on_the_new_account(&world).await;
    no_card_asks_to_relaunch_after_start(&world);
    assert_eq!(starts.len(), 2, "exactly one host starts for it once a slot frees");
    assert_eq!(world.domain.state().unwrap().task_account(&TASK.into()), AccountId::default_account());
}

fn no_card_asks_to_relaunch_after_start(world: &World) {
    assert!(world.domain.state().unwrap().open_start_problem(&TASK.into()).is_none(), "no card about the task");
}

/// The move of the task to "default" stopped right after it admitted its node, whose host then
/// ended: no owner of this daemon runs the task, as the move 0.3.94 left for a cancelled task.
async fn admitted_move(world: &World) {
    catalogs(world);
    crate::provider_transition::request_resume(&*world.domain, &TASK.into(), AccountKey::new(Provider::Claude, AccountId::default_account())).unwrap();
    *world.domain.selection_changes().crash_at.lock().unwrap() = Some(Phase::ContextReady);
    let domain = world.domain.clone() as Arc<dyn alondra_engine_ports::Runtime>;
    let died = within("the move's context", crate::provider_transition::advance(&domain, &TASK.into())).await.unwrap_err();
    assert_eq!(died.message, "the daemon died");
    *world.domain.selection_changes().crash_at.lock().unwrap() = None;
    let change = world.domain.store.lock().unwrap().provider_transition(&TASK.into()).unwrap().expect("the move");
    let scope = alondra_store::AuthorityScope::new(world.domain.state().unwrap().data_epoch.clone()).unwrap();
    world.domain.own(scope, |owner| owner.provider_transition_phase(&change.plan.id, Phase::ContextReady, Phase::TargetAdmitted,
        serde_json::json!({"agent": world.node(), "instance": "sdk-ended", "generation": 9, "input": "input:ended", "context": change.facts}))).unwrap();
    assert!(!world.domain.owns_sdk_host(&world.node()), "no host of this daemon runs the admitted node");
}

fn cancel(world: &World) {
    run(&world.domain, &Actor::User { user_id: "ana".into() }, "cancel", Command::CancelTask { task_id: TASK.into(), reason: None }).unwrap();
    assert!(world.domain.state().unwrap().tasks[&TaskId::from(TASK)].cancelled());
}

/// The cancelled task's node closed, as Alondra's close leaves it: cancelled, with no execution.
fn closed(world: &World) {
    let node = world.node();
    run(&world.domain, &Actor::System, "node-closed", Command::RecordNodeEnd { task_id: TASK.into(), end: NodeEnd::Closed, agent_id: Some(node) }).unwrap();
    let state = world.domain.state().unwrap();
    assert_eq!(state.tasks[&TaskId::from(TASK)].state, TaskState::Cancelled);
    assert!(state.lifecycle_of(&TASK.into()).unwrap().execution().is_none(), "the cancelled task has no execution");
}

fn move_steps(world: &World) -> Vec<String> {
    let observer = rusqlite::Connection::open(&world.database).unwrap();
    let mut statement = observer.prepare("SELECT phase FROM provider_transition_steps WHERE task_id=?1 ORDER BY sequence").unwrap();
    statement.query_map([TASK], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
}

fn taking_over(world: &World) -> bool {
    world.domain.sdk_owners().retakes.lock().unwrap().iter().any(|(task, _)| *task == TaskId::from(TASK))
}

/// The move ended as aborted, nothing takes the task over, no host starts, and a further look
/// commits nothing.
async fn ended_with_its_task(world: &World, starts: usize) {
    look(world).await;
    assert_eq!(move_steps(world).last().map(String::as_str), Some("aborted"), "{:?}", move_steps(world));
    assert!(!taking_over(world), "nothing takes the cancelled task over");
    let revision = world.domain.state().unwrap().revision;
    look(world).await;
    assert_eq!(world.domain.state().unwrap().revision, revision, "a second look commits nothing");
    assert!(world.domain.store.lock().unwrap().provider_transition(&TASK.into()).unwrap().is_none(), "nothing of the move is left to look at");
    assert_eq!(world.starts().len(), starts, "no host of the task starts after the cancel");
}

// spec: usage-hold/cancelled-move/cancel-aborts-admitted-move
#[tokio::test]
async fn a_cancel_after_the_move_admitted_its_node_aborts_the_move_and_takes_nothing_over() {
    let world = within("the held task", World::new()).await;
    admitted_move(&world).await;
    cancel(&world);
    let starts = world.starts().len();
    ended_with_its_task(&world, starts).await;
}

// spec: usage-hold/cancelled-move/stored-cancelled-move-aborted
#[tokio::test]
async fn a_move_left_admitted_for_a_cancelled_task_ends_once_alondra_starts_again() {
    let mut world = within("the held task", World::new()).await;
    admitted_move(&world).await;
    cancel(&world);
    closed(&world);
    let starts = world.starts().len();
    world.domain.selection_changes().die();
    within("the restart", world.restart()).await;
    ended_with_its_task(&world, starts).await;
}

// spec: usage-hold/cancelled-move/ended-task-not-taken-over
#[tokio::test]
async fn a_takeover_asked_for_a_cancelled_task_does_nothing() {
    let world = within("the held task", World::new()).await;
    world.domain.stop_sdk_host(&world.node()).unwrap();
    cancel(&world);
    closed(&world);
    let (revision, starts) = (world.domain.state().unwrap().revision, world.starts().len());
    crate::sdk_owner::retake(&*world.domain, TASK.into());
    assert!(!taking_over(&world), "no owner is reserved for the cancelled task");
    assert_eq!(world.domain.state().unwrap().revision, revision, "the store's revision is the one before the request");
    assert_eq!(world.starts().len(), starts, "no host of the task starts");
}
