//! What the disk gate reserves for each task, when a task stops reserving, and how the gate says
//! who holds the disk.
use super::tests::{GB, Home, ask, enqueue, finish, run, start, world};
use super::*;
use crate::domain_runtime::DomainRuntime;
use alondra_core::Machine;
use alondra_domain_model::{Actor, Command, RunningReason};
use alondra_engine_ports::disk::Space;

const SAMPLE: Millis = 10_000;

fn key(task: &str) -> Key {
    Key::Task(task.into())
}

/// A watch whose projects kept these peaks, in GB.
fn watch_with(projects: &[(&str, &[f64])]) -> crate::machine_watch::MachineWatch {
    let watch = crate::machine_watch::MachineWatch::default();
    for (project, peaks) in projects {
        let peaks: Vec<u64> = peaks.iter().map(|peak| (peak * GB as f64) as u64).collect();
        watch.seed_peaks(project, &peaks);
    }
    watch.measure_disk(Space { free: 100 * GB, purgeable: 0, total: 500 * GB });
    watch
}

/// What the gate reserves for a task of `project` it admits.
fn reserves(watch: &crate::machine_watch::MachineWatch, task: &str, project: &str) -> u64 {
    watch.reserve_admission(key(task), Some(project.into()));
    watch.disk_holders(&BTreeMap::new(), &|_| false, 0).iter().find(|holder| holder.key == key(task)).map_or(0, |holder| holder.bytes)
}

// spec: disk-gate/reservation/average-of-its-project
#[test]
fn a_project_measured_three_times_reserves_the_average_of_its_peaks() {
    assert_eq!(reserves(&watch_with(&[("app", &[1.0, 2.0, 6.0])]), "t", "app"), 3 * GB);
}

// spec: disk-gate/reservation/never-under-one-gigabyte
#[test]
fn the_average_is_never_under_one_gigabyte() {
    assert_eq!(reserves(&watch_with(&[("app", &[0.1, 0.2, 0.3])]), "t", "app"), GB);
}

// spec: disk-gate/reservation/project-measured-too-few-times
#[test]
fn a_project_measured_too_few_times_reserves_the_average_of_the_measured_ones_or_its_own_if_larger() {
    let watch = watch_with(&[("app", &[1.0, 2.0, 6.0]), ("web", &[2.0, 2.0, 2.0]), ("new", &[0.5]), ("big", &[9.0])]);
    assert_eq!(reserves(&watch, "t-new", "new"), 2_500_000_000);
    assert_eq!(reserves(&watch, "t-big", "big"), 9 * GB);
}

// spec: disk-gate/reservation/nothing-measured-yet
#[test]
fn with_no_project_measured_three_times_the_gate_reserves_8_gb() {
    assert_eq!(reserves(&watch_with(&[("web", &[2.0, 2.0])]), "t", "app"), 8 * GB);
}

// spec: disk-gate/reservation/one-estimate-per-task
#[test]
fn a_task_admitted_three_times_between_two_readings_reserves_one_estimate() {
    let watch = watch_with(&[("app", &[1.0, 2.0, 6.0])]);
    for _start_resume_and_handover in 0..3 {
        watch.reserve_admission(key("A"), Some("app".into()));
    }
    assert_eq!(watch.disk_reserved(&BTreeMap::new()), 3 * GB);
}

// spec: disk-gate/reservation/node-at-work-reserves-what-is-left
#[test]
fn a_node_at_work_reserves_its_estimate_less_what_it_already_took() {
    let watch = watch_with(&[("app", &[6.0, 6.0, 6.0])]);
    let working = BTreeMap::from([(TaskId::from("t"), Some("app".to_owned()))]);
    watch.measure_peaks(40 * GB, &BTreeMap::new(), 0);
    watch.measure_peaks(40 * GB, &working, 1);
    watch.measure_peaks(35 * GB, &working, 2);
    assert_eq!(watch.disk_reserved(&working), GB, "6 GB less the 5 it took");
}

fn create(domain: &DomainRuntime, id: &str, title: &str, project: &str) {
    let mut launch = alondra_domain_model::LaunchPlan::new("node", "/tmp");
    launch.project = Some(project.into());
    run(domain, Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: id.into(), request_id: "r".into(), title: title.into(), agent_id: None, review_prs: false,
        dependencies: Default::default(), stack: None, launch: Some(launch),
    });
}

// spec: disk-gate/release/ended-task-releases
#[test]
fn a_task_that_ends_stops_reserving_at_the_gates_next_decision() {
    let (_home, domain) = world();
    for id in ["A", "B"] {
        create(&domain, id, id, "app");
    }
    let open = domain.state().unwrap();
    let ends: [(&str, fn(&mut alondra_domain_model::Task)); 3] = [
        ("cancelled", |task| task.state = TaskState::Cancelled),
        ("done", |task| task.state = TaskState::Done),
        ("closing after its delivery was accepted", |task| task.state = TaskState::Closing),
    ];
    for (ending, end) in ends {
        let watch = watch_with(&[("app", &[1.0, 2.0, 6.0])]);
        for id in ["A", "B"] {
            watch.reserve_admission(key(id), Some("app".into()));
        }
        assert_eq!(watch.disk_reserved(&BTreeMap::new()), 6 * GB);
        let mut state = open.as_ref().clone();
        end(state.tasks.get_mut(&TaskId::from("A")).unwrap());
        let holders = watch.disk_holders(&BTreeMap::new(), &|task| releases_disk(&state, task), 0);
        assert_eq!(holders, [alondra_engine_ports::admission::DiskHolder { key: key("B"), bytes: 3 * GB }], "A {ending}");
        assert_eq!(watch.disk_reserved(&BTreeMap::new()), 3 * GB, "A {ending}: released without a new reading");
    }
    assert!(!releases_disk(&open, &"A".into()), "a task at work keeps its reservation");
}

/// A sample of the Mac with its own disk at `usable` bytes, `free` of them free right now.
fn disk_sample(domain: &DomainRuntime, usable: u64, free: u64, now: Millis) {
    crate::machine_watch::pace(domain, &Machine { at: now, memory_total: 16 << 30, memory_available: 12 << 30, memory_free_percent: Some(50), cpus: 11, load: [5.0; 3],
        disk_total: 500 * GB, disk_available: free, disk_purgeable: usable - free, ..Machine::default() });
    domain.machine_watch().measure_disk(Space { free, purgeable: usable - free, total: 500 * GB });
}

// spec: disk-gate/reservation/the-peaks-of-a-project-are-what-its-own-nodes-took-while-they-ran
#[test]
fn a_project_reserves_the_average_of_what_its_own_nodes_took_while_they_ran() {
    let (_home, domain): (Home, _) = world();
    let mut now = alondra_core::now_millis();
    let mut read = |usable: u64| {
        now += SAMPLE;
        disk_sample(&domain, usable, usable, now);
        now
    };
    read(100 * GB);
    for (id, project, peak) in [("a1", "app", 1), ("w1", "web", 5), ("a2", "app", 2), ("w2", "web", 5), ("a3", "app", 6), ("w3", "web", 5)] {
        create(&domain, id, id, project);
        start(&domain, id, read(100 * GB));
        read(100 * GB);
        read((100 - peak) * GB);
        let ended = read(100 * GB);
        finish(&domain, id, ended);
        read(100 * GB);
    }
    assert_eq!(reserves(domain.machine_watch(), "next", "app"), 3 * GB);
}

/// 28 November, 10:23: a high priority task that only had to run one command waited with 25.6 GB
/// usable, because the gate counted the admissions of a task that kept handing over between its
/// stages, and kept counting them once it was cancelled.
// spec: disk-gate/release/held-command-task-starts
#[test]
fn a_task_that_only_runs_a_command_is_not_held_by_the_reservations_of_a_cancelled_task() {
    let (_home, domain): (Home, _) = world();
    let gate = &domain.admission();
    gate.tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(6)) });
    gate.ignore_mac();
    domain.machine_watch().seed_peaks("app", &[GB, 2 * GB, 6 * GB]);
    let (usable, free) = (25_600_000_000, 21_800_000_000);
    let base = alondra_core::now_millis();
    disk_sample(&domain, usable, free, base);
    for id in ["A", "B", "C", "D"] {
        create(&domain, id, id, "app");
    }
    for id in ["A", "B"] {
        assert_eq!(ask(&domain, id, base), Ok(()), "{id} starts");
        start(&domain, id, base);
    }
    disk_sample(&domain, usable, free, base + SAMPLE);
    assert_eq!(domain.machine_watch().disk_reserved(&working_projects(&*domain, &domain.state().unwrap())), 6 * GB, "A and B reserve 3 GB each");
    for admission in 0..3 {
        assert_eq!(ask(&domain, "C", base + SAMPLE + admission * IN_FLIGHT), Ok(()), "C admitted, time {admission}");
    }
    run(&domain, Actor::User { user_id: "u".into() }, Command::CancelTask { task_id: "C".into(), reason: None });
    run(&domain, Actor::User { user_id: "u".into() }, Command::SetPriority { task_id: "D".into(), priority: TaskPriority::High });
    let now = base + SAMPLE + 3 * IN_FLIGHT;
    enqueue(&domain, "D", now);
    let snapshot = gate.snapshot(&*domain, now).unwrap();
    assert_eq!(snapshot.disk_needed, 14 * GB, "6 GB for A and B, 3 GB for D and the 5 GB line");
    assert_eq!(snapshot.hold, None, "D starts");
    let waiting = Waiting { key: key("D"), priority: TaskPriority::High, resuming: false, since: now };
    assert_eq!(gate.ask(&*domain, waiting, now), Ok(()));
}

/// Alpha, Beta, Gamma and Delta work and reserve 4, 3, 2 and 1 GB; the disk has 12 GB usable and
/// Echo waits alone in the queue to start, needing 18 GB.
fn four_reserve_and_echo_waits() -> (Home, Arc<DomainRuntime>, Millis) {
    let (home, domain) = world();
    let gate = &domain.admission();
    gate.tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(6)) });
    gate.ignore_mac();
    let tasks = [("alpha", "Alpha", "p4", 4), ("beta", "Beta", "p3", 3), ("gamma", "Gamma", "p2", 2), ("delta", "Delta", "p1", 1)];
    for (_, _, project, gb) in tasks {
        domain.machine_watch().seed_peaks(project, &[gb * GB; 3]);
    }
    let base = alondra_core::now_millis();
    disk_sample(&domain, 12 * GB, 12 * GB, base);
    domain.machine_watch().measure_disk(Space { free: 100 * GB, purgeable: 0, total: 500 * GB });
    for (id, title, project, _) in tasks {
        create(&domain, id, title, project);
        assert_eq!(ask(&domain, id, base), Ok(()), "{id} starts");
        start(&domain, id, base);
    }
    disk_sample(&domain, 12 * GB, 12 * GB, base + SAMPLE);
    create(&domain, "echo", "Echo", "p3");
    enqueue(&domain, "echo", base + SAMPLE);
    (home, domain, base + SAMPLE)
}

// spec: disk-gate/waiting-reason/orchestrator-gets-every-one
#[test]
fn the_orchestrator_reads_every_task_that_holds_the_disk() {
    let (_home, domain, now) = four_reserve_and_echo_waits();
    assert_eq!(queued_text(&*domain, &"echo".into(), now),
        "It waits in the queue, 1 of 1: the disk has no room for one more build (12.0 GB free of 18.0 GB needed; reserved by “Alpha” 4.0 GB, “Beta” 3.0 GB, “Gamma” 2.0 GB and “Delta” 1.0 GB). Alondra starts it by itself when its turn comes; you do not need to launch it again.");
}

// spec: disk-gate/waiting-reason/log-gets-every-one
#[test]
fn the_gates_log_line_names_every_task_that_holds_the_disk() {
    let (_home, domain, now) = four_reserve_and_echo_waits();
    let snapshot = domain.admission().snapshot(&*domain, now).unwrap();
    let hold = snapshot.hold.expect("the disk holds echo");
    let line = hold_line(&domain.state().unwrap(), snapshot.queue.len(), "echo", TaskPriority::Normal, &hold, None, &[], &[], 0).unwrap();
    assert_eq!(line, "the admission gate holds 1 waiting (next echo, Normal): the disk has no room for one more build: 12.0 GB free of 18.0 GB needed, reserved by alpha 4.00 GB, beta 3.00 GB, gamma 2.00 GB, delta 1.00 GB");
}

fn open_machine_cards(domain: &DomainRuntime) -> Vec<alondra_core::machine_incident::MachineCard> {
    domain.state().unwrap().interactions.values()
        .filter(|card| card.system_card == Some(alondra_domain_model::SystemCard::Machine) && !card.withdrawn
            && matches!(card.payload, alondra_domain_model::InteractionPayload::Question { answer: None, .. }))
        .filter_map(|card| alondra_core::machine_incident::MachineCard::from_body(&card.body)).collect()
}

/// The Mac with 22% memory free, the system holding 8.5 GB, swap 8.6 GB and one program 2.1 GB.
fn short_of_memory(at: Millis) -> Machine {
    Machine { at, memory_total: 16 << 30, memory_available: 3 << 30, memory_free_percent: Some(22), cpus: 11,
        compressor: Some(alondra_core::MemoryCompressor { swap_used: 8_600_000_000, swap_total: Some(10 * GB), ..Default::default() }),
        memory_holders: Some(alondra_core::MemoryHolders { wired: 8_500_000_000, others: vec![("Browser".into(), 2_100_000_000)] }), ..Machine::default() }
}

fn memory_world() -> (Home, Arc<DomainRuntime>) {
    let (home, domain) = world();
    create(&domain, "echo", "Echo", "p3");
    enqueue(&domain, "echo", alondra_core::now_millis());
    (home, domain)
}

// spec: disk-gate/memory-hold/card-names-who-holds-memory
#[test]
fn memory_that_holds_the_queue_with_no_node_working_puts_a_card_in_front_of_the_user() {
    let (_home, domain) = memory_world();
    crate::machine_watch::look(&*domain, short_of_memory(alondra_core::now_millis()));
    let cards = open_machine_cards(&domain);
    assert_eq!(cards.len(), 1, "{cards:?}");
    let (need, why) = cards[0].text(alondra_view_model::Lang::En);
    assert_eq!(need, "Free memory or restart the Mac: the queue cannot start");
    assert!(why.starts_with("Memory held by: system 8.5 GB, swap 8.6 GB, Browser 2.1 GB."), "{why}");
    assert!(why.contains("Restart the Mac or close those programs"), "{why}");
}

// spec: disk-gate/memory-hold/one-card-while-held
#[test]
fn a_queue_that_stays_held_keeps_one_card() {
    let (_home, domain) = memory_world();
    for step in 0..3 {
        crate::machine_watch::look(&*domain, short_of_memory(alondra_core::now_millis() + step * SAMPLE));
    }
    assert_eq!(open_machine_cards(&domain).len(), 1);
}

// spec: disk-gate/memory-hold/card-closes-when-admitting
#[test]
fn the_card_closes_when_memory_has_room_again() {
    let (_home, domain) = memory_world();
    crate::machine_watch::look(&*domain, short_of_memory(alondra_core::now_millis()));
    assert_eq!(open_machine_cards(&domain).len(), 1);
    let roomy = Machine { at: alondra_core::now_millis() + 5 * SAMPLE, memory_total: 16 << 30, memory_available: 12 << 30, memory_free_percent: Some(75), cpus: 11, ..Machine::default() };
    for step in 0..40 {
        crate::machine_watch::look(&*domain, Machine { at: roomy.at + step * SAMPLE, ..roomy.clone() });
    }
    assert!(open_machine_cards(&domain).is_empty());
}

// spec: disk-gate/memory-hold/no-card-while-a-node-works
#[test]
fn memory_only_paces_starts_while_a_node_works() {
    let (_home, domain) = memory_world();
    create(&domain, "alpha", "Alpha", "p1");
    let now = alondra_core::now_millis();
    assert_eq!(ask(&domain, "alpha", now), Ok(()));
    start(&domain, "alpha", now);
    crate::machine_watch::look(&*domain, short_of_memory(now + SAMPLE));
    let snapshot = domain.admission().snapshot(&*domain, now + SAMPLE).unwrap();
    assert_eq!(snapshot.working, 1, "alpha works");
    assert!(matches!(snapshot.hold, Some(Hold::Memory { .. })), "memory holds the queue: {:?}", snapshot.hold);
    assert!(open_machine_cards(&domain).is_empty());
}

// spec: disk-gate/memory-hold/next-is-not-blocked-by-dependencies
#[test]
fn a_task_that_waits_for_another_is_never_the_next_to_start() {
    let (_home, domain) = world();
    create(&domain, "beta", "Beta", "p1");
    let mut launch = alondra_domain_model::LaunchPlan::new("node", "/tmp");
    launch.project = Some("p1".into());
    run(&domain, Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: "alpha".into(), request_id: "r".into(), title: "Alpha".into(), agent_id: None, review_prs: false,
        dependencies: ["beta".into()].into(), stack: None, launch: Some(launch) });
    let now = alondra_core::now_millis();
    enqueue(&domain, "alpha", now);
    create(&domain, "echo", "Echo", "p3");
    enqueue(&domain, "echo", now + 1);
    let snapshot = domain.admission().snapshot(&*domain, now + 2).unwrap();
    let queued: Vec<&Key> = snapshot.queue.iter().map(|waiting| &waiting.key).collect();
    assert!(queued.contains(&&key("echo")) && !queued.contains(&&key("alpha")), "{queued:?}");
}

// spec: disk-gate/room-wakes/room-for-one-of-two
#[tokio::test]
async fn room_for_one_build_gives_the_turn_to_the_task_that_waited_longest() {
    let (home, domain): (Home, _) = world();
    let gate = &domain.admission();
    gate.tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(6)) });
    gate.ignore_mac();
    domain.machine_watch().seed_peaks("app", &[3 * GB, 3 * GB, 3 * GB]);
    let base = alondra_core::now_millis();
    disk_sample(&domain, 100 * GB, 100 * GB, base);
    for id in ["t-a", "t-b"] {
        create(&domain, id, id, "app");
        assert_eq!(ask(&domain, id, base), Ok(()), "{id} starts");
        start(&domain, id, base);
        finish(&domain, id, base);
        run(&domain, Actor::System, Command::RecordHostReleased { task_id: id.into(), generation: 1 });
    }
    let short = GB;
    for (id, at) in [("t-b", base + SAMPLE), ("t-a", base + 2 * SAMPLE)] {
        disk_sample(&domain, short, short, at);
        run(&domain, Actor::System, Command::TellNode { task_id: id.into(), text: "Run the suites again".into(), from_user: true, answers: None });
        pass_at(&*domain, &home.0, at).await.unwrap();
    }
    let held = |id: &str| domain.state().unwrap().tasks[&TaskId::from(id)].running_reason;
    assert_eq!((held("t-a"), held("t-b")), (Some(RunningReason::Disk), Some(RunningReason::Disk)));

    let one_more = alondra_engine_ports::disk::recovered_lines().usable + GB;
    disk_sample(&domain, one_more, one_more, base + 3 * SAMPLE);
    pass_at(&*domain, &home.0, base + 3 * SAMPLE).await.unwrap();
    let working = gate.snapshot(&*domain, base + 3 * SAMPLE).unwrap().working_tasks;
    assert_eq!(working.iter().collect::<Vec<_>>(), [&TaskId::from("t-b")]);
    assert_eq!((domain.state().unwrap().tasks[&TaskId::from("t-b")].turn_held, held("t-a")), (None, Some(RunningReason::Disk)));
}

#[test]
fn a_map_of_holds_read_before_one_already_recorded_never_replaces_it() {
    let (_home, domain): (Home, _) = world();
    let gate = &domain.admission();
    gate.tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(6)) });
    gate.ignore_mac();
    let base = alondra_core::now_millis();
    disk_sample(&domain, 100 * GB, 100 * GB, base);
    create(&domain, "t-a", "t-a", "app");
    assert_eq!(ask(&domain, "t-a", base), Ok(()));
    start(&domain, "t-a", base);
    finish(&domain, "t-a", base);
    run(&domain, Actor::System, Command::RecordHostReleased { task_id: "t-a".into(), generation: 1 });
    run(&domain, Actor::System, Command::TellNode { task_id: "t-a".into(), text: "Run the suites again".into(), from_user: true, answers: None });
    let held = || domain.state().unwrap().tasks[&TaskId::from("t-a")].turn_held;

    crate::admission::record_holds(&*domain, 2, [(TaskId::from("t-a"), alondra_domain_model::TurnHold::Disk)].into());
    crate::admission::record_holds(&*domain, 1, Default::default());
    assert_eq!(held(), Some(alondra_domain_model::TurnHold::Disk));

    crate::admission::record_holds(&*domain, 3, Default::default());
    assert_eq!(held(), None);
}
