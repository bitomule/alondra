//! The volumes besides the Mac's own that the gate watches, on doubled disks.
use super::tests::{GB, ask, run, start};
use super::*;
use crate::build_volumes::disk_bar;
use crate::domain_runtime::DomainRuntime;
use alondra_core::Machine;
use alondra_domain_model::{Actor, Command, WorktreeOrigin};
use alondra_engine_doubles::disk::Disks;
use alondra_engine_ports::disk::{Disk, Space, Volume};
use alondra_view_model::{Lang, Level};
use std::path::Path;

const MB: u64 = 1_000_000;
const SAMPLE: Millis = 10_000;
const BUILD: &str = "/Volumes/Build";

fn space(free: u64) -> Space {
    Space { free, purgeable: 0, total: 1_000 * GB }
}

struct Home(crate::test_support::Directory);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Home {
    fn path(&self) -> std::path::PathBuf {
        self.0.to_path_buf()
    }
}

/// A world whose doubled Mac has 100 GB free on its own disk and 32 MB free on "Build".
fn world() -> (Home, Arc<DomainRuntime>, Arc<Disks>) {
    let disks = Arc::new(Disks::default());
    disks.set_own(space(100 * GB));
    disks.set_volume(BUILD, space(32 * MB));
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    let domain = Arc::new(crate::wiring::open_reading(&home, Some(disks.clone())).unwrap());
    run(&domain, Actor::User { user_id: "u".into() }, Command::CreateRequest { request_id: "r".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false });
    run(&domain, Actor::User { user_id: "u".into() }, Command::TitleRequest { request_id: "r".into(), title: "Work".into() });
    read_the_mac(&domain, 1);
    (Home(home), domain, disks)
}

fn create(domain: &DomainRuntime, id: &str, project: &str, checkout: &str) {
    let mut launch = alondra_domain_model::LaunchPlan::new("node", checkout);
    launch.project = Some(project.into());
    run(domain, Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: id.into(), request_id: "r".into(), title: id.into(), agent_id: None, review_prs: false,
        dependencies: Default::default(), stack: None, launch: Some(launch),
    });
}

/// "Echo", of the project "app" checked out at `checkout`.
fn echo(domain: &DomainRuntime, checkout: &str) {
    create(domain, "echo", "app", checkout);
}

fn read_the_mac(domain: &DomainRuntime, now: Millis) {
    crate::machine_watch::look(domain, Machine { at: now, memory_total: 16 << 30, memory_available: 12 << 30, memory_free_percent: Some(75), cpus: 11,
        disk_total: 1_000 * GB, disk_available: 100 * GB, ..Machine::default() });
    domain.machine_watch().measure_disk(space(100 * GB));
}

fn build_disk_hold(free: u64, via: &str) -> Hold {
    Hold::BuildDisk { free, needed: 5 * GB, name: "Build".into(), via: via.into() }
}

// spec: disk-gate/build-volumes/volume-of-a-task-folder
#[test]
fn a_task_waits_when_a_folder_it_writes_to_is_on_a_low_volume() {
    for source in ["the checkout", "the worktree of another open task", "the chosen worktrees folder"] {
        let (home, domain, disks) = world();
        // A task's worktree is recorded only once it exists, so "Build" is mounted in the test's folder.
        let mount = home.path().join("Build");
        std::fs::create_dir_all(mount.join("folder/.git")).unwrap();
        let mount = mount.canonicalize().unwrap();
        disks.set_volume(&mount, space(32 * MB));
        let on_build = mount.join("folder").to_string_lossy().into_owned();
        let on_build = on_build.as_str();
        echo(&domain, if source == "the checkout" { on_build } else { "/code/app" });
        if source == "the worktree of another open task" {
            create(&domain, "other", "app", "/code/app");
            run(&domain, Actor::System, Command::RecordTaskWorktree { task_id: "other".into(), path: on_build.into(), origin: WorktreeOrigin::Task, branch: None });
        }
        if source == "the chosen worktrees folder" {
            let root = alondra_core::options::WorktreesRoot { path: on_build.into(), volume_id: "build".into() };
            let options = alondra_core::options::with_worktrees_root("", Some(&root)).unwrap();
            std::fs::write(alondra_core::options::path_in(&home.path()), options).unwrap();
        }
        assert_eq!(ask(&domain, "echo", SAMPLE), Err(build_disk_hold(32 * MB, on_build)), "{source}");
    }
}

// spec: disk-gate/build-volumes/volume-a-link-leads-to
#[test]
fn a_task_waits_when_a_link_of_its_checkout_leads_to_a_low_volume() {
    let (_home, domain, disks) = world();
    disks.link("/code/app/.bazel-links/bazel-out", "/Volumes/Build/output");
    echo(&domain, "/code/app");
    assert_eq!(ask(&domain, "echo", SAMPLE), Err(build_disk_hold(32 * MB, "/code/app/.bazel-links/bazel-out")));
    let state = domain.state().unwrap();
    let hold = ask(&domain, "echo", SAMPLE).unwrap_err();
    assert_eq!(hold_line(&state, 1, "echo", TaskPriority::Normal, &hold, None, &[], &[], 0).unwrap(),
        "the admission gate holds 1 waiting (next echo, Normal): the disk “Build” has no room for one more build: 32 MB free of 5.0 GB needed, reached through /code/app/.bazel-links/bazel-out");
    assert_eq!(queued_text(&*domain, &"echo".into(), SAMPLE),
        "It waits in the queue, 1 of 1: the disk “Build” has no room for one more build (32 MB free of 5.0 GB needed, reached through /code/app/.bazel-links/bazel-out). Alondra starts it by itself when its turn comes; you do not need to launch it again.");
}

// spec: disk-gate/build-volumes/a-task-waits-when-a-link-of-another-open-worktree-leads-to-a-low-volume
#[test]
fn a_task_waits_when_a_link_of_another_open_tasks_worktree_leads_to_a_low_volume() {
    for link in ["bazel-out", ".bazel-links/bazel-out"] {
        let (home, domain, disks) = world();
        let worktree = home.path().join("other");
        std::fs::create_dir_all(worktree.join(".git")).unwrap();
        let worktree = worktree.canonicalize().unwrap();
        let via = worktree.join(link);
        disks.link(&via, "/Volumes/Build/output");
        echo(&domain, "/code/app");
        create(&domain, "other", "app", "/code/app");
        run(&domain, Actor::System, Command::RecordTaskWorktree { task_id: "other".into(), path: worktree.to_string_lossy().into_owned(), origin: WorktreeOrigin::Task, branch: None });
        assert_eq!(ask(&domain, "echo", SAMPLE), Err(build_disk_hold(32 * MB, &via.to_string_lossy())), "{link}");
    }
}

// spec: disk-gate/build-volumes/other-projects-go-ahead
#[test]
fn a_task_that_does_not_write_to_the_low_volume_goes_ahead_of_the_one_that_does() {
    let (_home, domain, _disks) = world();
    echo(&domain, "/Volumes/Build/app");
    create(&domain, "foxtrot", "web", "/code/web");
    super::tests::enqueue(&domain, "echo", 1);
    super::tests::enqueue(&domain, "foxtrot", 2);
    let live = domain.admission().live(&*domain, SAMPLE).unwrap();
    let queued: Vec<(&str, usize, bool)> = live.queued.iter()
        .map(|queued| (queued.task_id.as_str(), queued.position, matches!(queued.hold, alondra_view_model::LiveHold::BuildDisk { .. }))).collect();
    assert_eq!(queued, [("foxtrot", 1, false), ("echo", 2, true)]);
    assert_eq!(ask(&domain, "echo", SAMPLE), Err(build_disk_hold(32 * MB, "/Volumes/Build/app")));
    assert_eq!(ask(&domain, "foxtrot", SAMPLE), Ok(()));
}

// spec: disk-gate/build-volumes/running-nodes-go-on
#[test]
fn a_low_build_volume_holds_no_turn_of_a_node_at_work() {
    let (_home, domain, _disks) = world();
    echo(&domain, "/Volumes/Build/app");
    start(&domain, "echo", SAMPLE);
    read_the_mac(&domain, 2 * SAMPLE);
    assert_eq!(domain.admission().paused(&*domain, "agent-echo"), None);
    wants_another_turn(&domain, "echo");
    assert!(domain.state().unwrap().waits_for_turn(&"echo".into()), "its next turn waits for the gate");
    assert!(domain.admission().may_take_turn(&*domain, &"echo".into(), 3 * SAMPLE), "the gate lets it take it");
    assert_eq!(domain.admission().paused(&*domain, "agent-echo"), None);
}

/// The node of `id` ends its turn and is told something more, so its next turn asks the gate.
fn wants_another_turn(domain: &DomainRuntime, id: &str) {
    let turn = domain.state().unwrap().lifecycle_of(&id.into()).unwrap().turn().unwrap().as_str().to_owned();
    run(domain, Actor::System, Command::RecordTurnBoundary { task_id: id.into(), generation: 1, turn, failure: None, failed: None });
    crate::wiring::engine(domain).working(&format!("agent-{id}"), None);
    run(domain, Actor::System, Command::TellNode { task_id: id.into(), text: "Go on".into(), from_user: false, answers: None });
}

// spec: disk-gate/build-volumes/recovery-needs-margin
// spec: disk-gate/build-volumes/recovery-needs-margin-2
#[test]
fn a_volume_that_was_low_needs_margin_to_count_as_having_room() {
    let (_home, domain, disks) = world();
    echo(&domain, "/Volumes/Build/app");
    assert!(ask(&domain, "echo", SAMPLE).is_err());
    disks.set_volume(BUILD, space(6 * GB));
    read_the_mac(&domain, 2 * SAMPLE);
    assert_eq!(ask(&domain, "echo", 2 * SAMPLE), Err(build_disk_hold(6 * GB, "/Volumes/Build/app")));
    disks.set_volume(BUILD, space(7 * GB));
    read_the_mac(&domain, 3 * SAMPLE);
    assert_eq!(ask(&domain, "echo", 3 * SAMPLE), Ok(()));
}

// spec: disk-gate/build-volumes/a-volume-with-little-free-right-now-is-low-even-if-macos-can-free-more
#[test]
fn a_volume_with_little_free_right_now_is_low_even_if_macos_can_free_more() {
    for (was_low, free, starts) in [(false, 1_900 * MB, false), (false, 2 * GB, true), (true, 2_900 * MB, false), (true, 3 * GB, true)] {
        let (_home, domain, disks) = world();
        echo(&domain, "/Volumes/Build/app");
        if was_low {
            assert!(ask(&domain, "echo", SAMPLE).is_err());
        }
        disks.set_volume(BUILD, Space { free, purgeable: 14 * GB, total: 1_000 * GB });
        read_the_mac(&domain, 2 * SAMPLE);
        let asked = ask(&domain, "echo", 2 * SAMPLE);
        match starts {
            true => assert_eq!(asked, Ok(()), "was low {was_low}, {free} free"),
            false => assert!(matches!(asked, Err(Hold::BuildDisk { .. })), "was low {was_low}, {free} free: {asked:?}"),
        }
    }
}

// spec: disk-gate/build-volumes/unreadable-volume-never-holds
#[test]
fn a_volume_that_stops_being_readable_stops_holding() {
    let (_home, domain, disks) = world();
    disks.link("/code/app/output", "/Volumes/Build/output");
    echo(&domain, "/code/app");
    assert!(ask(&domain, "echo", SAMPLE).is_err());
    disks.unreadable(BUILD);
    read_the_mac(&domain, 2 * SAMPLE);
    assert_eq!(ask(&domain, "echo", 2 * SAMPLE), Ok(()));
}

fn node_waits_naming(domain: &DomainRuntime, id: &str, path: &str) {
    start(domain, id, SAMPLE);
    let session = format!("agent-{id}");
    name_full_path(domain, &session, path.into());
    assert!(domain.admission().hold_back(domain, &session, Reason::Declared { reason: "the build disk is full".into() }, 2 * SAMPLE));
    crate::wiring::engine(domain).working(&session, None);
}

fn comes_back(domain: &DomainRuntime, id: &str, now: Millis) -> Result<(), Hold> {
    domain.admission().ask(domain, Waiting { key: Key::Resume(format!("agent-{id}")), priority: TaskPriority::Normal, resuming: true, since: 2 * SAMPLE }, now)
}

// spec: disk-gate/build-volumes/named-path-keeps-the-node-waiting
// spec: disk-gate/build-volumes/named-path-keeps-the-node-waiting-2
#[test]
fn a_node_comes_back_only_once_the_volume_of_the_path_it_named_has_room() {
    let (_home, domain, disks) = world();
    echo(&domain, "/code/app");
    node_waits_naming(&domain, "echo", "/Volumes/Build/out/x/server.pid");
    let waiting = domain.state().unwrap().lifecycle_of(&"echo".into()).unwrap().pending_inputs().len();
    assert_eq!(comes_back(&domain, "echo", 3 * SAMPLE), Err(build_disk_hold(32 * MB, "/Volumes/Build/out/x/server.pid")));
    assert!(domain.admission().paused(&*domain, "agent-echo").is_some());
    let live = domain.admission().live(&*domain, 3 * SAMPLE).unwrap();
    assert!(matches!(live.queued.as_slice(), [queued] if queued.task_id == "echo" && matches!(queued.hold, alondra_view_model::LiveHold::BuildDisk { .. })), "{:?}", live.queued);
    assert!(live.paused.is_empty(), "its row names the disk, not a wait for the Mac: {:?}", live.paused);
    assert_eq!(domain.state().unwrap().lifecycle_of(&"echo".into()).unwrap().pending_inputs().len(), waiting, "it is told nothing");
    disks.set_volume(BUILD, space(12 * GB));
    read_the_mac(&domain, 4 * SAMPLE);
    assert_eq!(comes_back(&domain, "echo", 4 * SAMPLE), Ok(()));
}

// spec: disk-gate/build-volumes/named-path-keeps-the-node-waiting
// spec: disk-gate/build-volumes/named-path-keeps-the-node-waiting-2
#[test]
fn a_node_that_named_a_path_of_a_volume_that_is_not_mounted_keeps_waiting_until_it_is_back() {
    let (_home, domain, disks) = world();
    disks.unmount("/Volumes/External");
    echo(&domain, "/code/app");
    node_waits_naming(&domain, "echo", "/Volumes/External/bazel/0123");
    read_the_mac(&domain, 3 * SAMPLE);
    let absent = Hold::BuildDisk { free: 0, needed: 5 * GB, name: "External".into(), via: "/Volumes/External/bazel/0123".into() };
    assert_eq!(comes_back(&domain, "echo", 3 * SAMPLE), Err(absent), "the Mac's own disk has room, the absent volume none");
    disks.set_volume("/Volumes/External", space(200 * GB));
    disks.mount("/Volumes/External");
    read_the_mac(&domain, 4 * SAMPLE);
    assert_eq!(comes_back(&domain, "echo", 4 * SAMPLE), Ok(()));
}

// spec: disk-gate/build-volumes/named-path-lasts-as-its-task
// spec: disk-gate/build-volumes/named-path-lasts-as-its-task-2
#[test]
fn the_path_a_node_named_is_watched_until_its_task_ends_also_after_a_restart() {
    let (home, domain, _disks) = world();
    create(&domain, "alpha", "app", "/code/app");
    node_waits_naming(&domain, "alpha", "/Volumes/Build/out");
    let watched = |watch: &crate::machine_watch::MachineWatch| {
        let state = domain.state().unwrap();
        let writers = domain.machine_watch().writers(&state);
        let id: TaskId = "alpha".into();
        watch.low_volumes(&writers, std::iter::once(&id), None).into_iter().flat_map(|(_, low)| low).map(|low| low.name).collect::<Vec<_>>()
    };
    let disks = Arc::new(Disks::default());
    disks.set_volume(BUILD, space(32 * MB));
    let restarted = || crate::machine_watch::MachineWatch::persisted_in(&home.path(), disks.clone());
    assert_eq!(watched(&restarted()), ["Build"]);
    run(&domain, Actor::User { user_id: "u".into() }, Command::CancelTask { task_id: "alpha".into(), reason: None });
    assert!(low_disks(&*domain).is_empty(), "a cancelled task writes nowhere");
    read_the_mac(&domain, 3 * SAMPLE);
    assert_eq!(watched(&restarted()), Vec::<String>::new(), "forgotten with its task");
}

// spec: disk-gate/build-volumes/launch-refusal-names-the-volume
#[test]
fn a_launch_into_a_folder_with_a_low_build_volume_is_refused_by_name() {
    let (_home, domain, disks) = world();
    disks.link("/code/app/output", "/Volumes/Build/output");
    assert_eq!(domain.machine_watch().refuse_launch(Path::new("/code/app")).as_deref(),
        Some("The disk “Build” is nearly full (32 MB free, reached through /code/app/output): Alondra starts no node that writes there until there is space again"));
}

// spec: disk-gate/build-volumes/reads-each-folder-once-per-reading
// spec: disk-gate/build-volumes/reads-each-folder-once-per-reading-2
#[test]
fn the_links_of_each_folder_are_read_once_between_two_readings_of_the_mac() {
    let (_home, domain, disks) = world();
    for id in ["one", "two", "three"] {
        create(&domain, id, "app", "/code/app");
        super::tests::enqueue(&domain, id, 1);
    }
    let read = || disks.links_read(Path::new("/code/app"));
    assert_eq!(read(), 0, "nothing asked for them yet");
    read_the_mac(&domain, SAMPLE);
    for _ in 0..10 {
        domain.admission().snapshot(&*domain, SAMPLE).unwrap();
    }
    assert_eq!(read(), 1, "once between two readings");
    read_the_mac(&domain, 2 * SAMPLE);
    domain.admission().snapshot(&*domain, 2 * SAMPLE).unwrap();
    assert_eq!(read(), 2);
}

// spec: disk-gate/build-volumes/measures-each-volume-once
#[test]
fn a_volume_is_measured_once_per_reading_however_many_folders_are_on_it() {
    let (home, domain, disks) = world();
    let mount = home.path().canonicalize().unwrap().join("Build");
    disks.set_volume(&mount, space(32 * MB));
    for id in ["one", "two", "three"] {
        let worktree = mount.join(id);
        std::fs::create_dir_all(worktree.join(".git")).unwrap();
        create(&domain, id, "app", "/code/app");
        run(&domain, Actor::System, Command::RecordTaskWorktree { task_id: id.into(), path: worktree.to_string_lossy().into_owned(), origin: WorktreeOrigin::Task, branch: None });
        super::tests::enqueue(&domain, id, 1);
    }
    let measured = || mount.ancestors().map(|folder| disks.measured(folder)).collect::<Vec<_>>();
    let folders = || ["one", "two", "three"].map(|id| disks.measured(&mount.join(id)));
    let (before, own_before) = (measured(), disks.measured(Path::new("/code/app")));
    read_the_mac(&domain, SAMPLE);
    for _ in 0..10 {
        assert!(domain.admission().snapshot(&*domain, SAMPLE).unwrap().hold.is_some());
    }
    let after = measured();
    assert_eq!(after[0], before[0] + 1, "once for the three worktrees and the ten looks");
    assert_eq!(after[1..], before[1..], "never the disk the checkout is on");
    assert_eq!((folders(), disks.measured(Path::new("/code/app"))), ([0; 3], own_before));
}

// spec: disk-gate/build-volumes/reading-holds-nobody
#[test]
fn while_the_volumes_are_read_the_gate_and_the_screens_go_on_with_the_latest_reading() {
    let (_home, domain, disks) = world();
    echo(&domain, "/Volumes/Build/app");
    super::tests::enqueue(&domain, "echo", 1);
    assert_eq!(ask(&domain, "echo", SAMPLE), Err(build_disk_hold(32 * MB, "/Volumes/Build/app")));
    let (seen, meanwhile) = std::sync::mpsc::channel();
    let reading = Arc::downgrade(&domain);
    disks.while_measuring(move || {
        let domain = reading.upgrade().unwrap();
        let free = domain.admission().inner.try_lock().is_some();
        let shown = free.then(|| low_disks(&*domain).into_iter().map(|low| low.name).collect::<Vec<_>>());
        seen.send(shown).unwrap();
    });
    disks.set_volume(BUILD, space(500 * GB));
    read_the_mac(&domain, 2 * SAMPLE);
    let hold = domain.admission().snapshot(&*domain, 2 * SAMPLE).unwrap().hold;
    assert_eq!(meanwhile.try_recv(), Ok(Some(vec!["Build".to_owned()])), "the gate is free and the screens show the latest reading");
    assert_eq!(hold, None);
    assert_eq!(ask(&domain, "echo", 2 * SAMPLE), Ok(()));
}

fn low(name: &str, free: u64) -> crate::build_volumes::LowVolume {
    let volume = Volume { mount: Path::new("/Volumes").join(name), space: space(free) };
    crate::build_volumes::LowVolume { name: volume.name(), mount: volume.mount, via: "/code/app".into(), space: volume.space }
}

// spec: disk-gate/build-volume-shown/bar-shows-the-low-volume
#[test]
fn the_disk_bar_reads_the_low_volume_as_nearly_full() {
    for (lang, text) in [(Lang::En, "32 MB free on “Build”"), (Lang::Es, "32 MB libres en «Build»")] {
        let bar = disk_bar(&[low("Build", 32 * MB)], lang).expect("a low volume takes the bar");
        assert_eq!((bar.id.as_str(), bar.text.as_str(), bar.level), ("disk", text, Level::Hot));
        assert!(bar.value > 0.99, "{}", bar.value);
    }
}

// spec: disk-gate/build-volume-shown/bar-shows-the-fullest-of-several
#[test]
fn with_several_low_volumes_the_bar_names_the_one_with_least_free() {
    assert_eq!(disk_bar(&[low("Work", GB), low("Build", 32 * MB)], Lang::En).unwrap().text, "32 MB free on “Build”");
}

// spec: disk-gate/build-volume-shown/bar-unchanged-with-room
#[test]
fn with_every_build_volume_with_room_there_is_no_bar_of_its_own() {
    let (_home, domain, disks) = world();
    echo(&domain, "/Volumes/Build/app");
    assert!(disk_bar(&low_disks(&*domain), Lang::En).is_some());
    disks.set_volume(BUILD, space(500 * GB));
    read_the_mac(&domain, SAMPLE);
    assert_eq!(disk_bar(&low_disks(&*domain), Lang::En), None, "the Mac's own disk bar stays as it is");
}
