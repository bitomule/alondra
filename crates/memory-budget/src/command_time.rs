//! What a command costs, compared between a HOME of 100 tasks and the realistic one. A TellNode is
//! measured in bytes allocated, which a busy Mac does not change. Asking a question is measured in
//! the processor time of this process, never elapsed time, and the two HOMEs take turns round by
//! round: a busy Mac slows both HOMEs of a round alike, so their ratio holds under load.
use crate::allocation::allocated_by;
use crate::home::{Home, REALISTIC, SMALL, Shape};
use crate::runtime::{agent, open, run, user};
use alondra_domain_model::{
    Actor, CardKind, CardSpec, Command, CommandEnvelope, CommandOutcome, DomainError, DomainRules, DomainState, QuestionOption,
    ReadIndex, Recipient, Scope, TaskId, TaskState, TaskWorktree, WorktreeOrigin, measure,
};
use alondra_engine_kernel::domain_runtime::DomainRuntime;
use alondra_store_sqlite::Sqlite;
use std::time::Instant;

/// How much more a command may cost on the realistic HOME than on the small one.
const MOST_TIMES: f64 = 3.0;

/// How many more bytes a TellNode may allocate for each task the domain holds. Bytes allocated are
/// counted, so the check gives the same answer whatever else the Mac is doing.
const MOST_BYTES_PER_EXTRA_TASK: u64 = 1_250;

/// How many times a command and the read index after it may look at each task of the domain to find
/// the task of a node, however many nodes run.
const MOST_LOOKS_PER_TASK: u64 = 10;

/// A HOME between the small and the realistic one, with `tasks` tasks and the realistic HOME's
/// proportions.
fn scaled(tasks: usize) -> Shape {
    let part = |of: usize| of * (tasks - REALISTIC.running) / (REALISTIC.tasks - REALISTIC.running);
    Shape {
        tasks,
        ended_events: part(REALISTIC.ended_events),
        busiest_events: part(REALISTIC.busiest_events),
        cards: part(REALISTIC.cards),
        validations: part(REALISTIC.validations),
        outputs: part(REALISTIC.outputs),
        agents: part(REALISTIC.agents),
        ended_with_node: part(REALISTIC.ended_with_node),
        unarchived: part(REALISTIC.unarchived),
        results: part(REALISTIC.results),
        waiting_notices: part(REALISTIC.waiting_notices),
        specs: part(REALISTIC.specs),
        stages: part(REALISTIC.stages),
        ..REALISTIC
    }
}

/// The processor time this process has spent, in seconds.
fn cpu_seconds() -> f64 {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    assert_eq!(unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) }, 0);
    let usage = unsafe { usage.assume_init() };
    let seconds = |time: libc::timeval| time.tv_sec as f64 + time.tv_usec as f64 / 1_000_000.0;
    seconds(usage.ru_utime) + seconds(usage.ru_stime)
}

fn running(n: usize) -> TaskId {
    TaskId::from(format!("running-{}", n % REALISTIC.running).as_str())
}

fn tell(n: usize) -> Command {
    Command::TellNode { task_id: running(n), text: "Go on".into(), from_user: true, answers: None }
}

fn ask(n: usize) -> Command {
    ask_on(n, n)
}

fn ask_on(n: usize, task: usize) -> Command {
    Command::AskQuestion {
        interaction_id: format!("question-{n}").as_str().into(),
        scope: Scope::Task { task_id: running(task) },
        recipient: Recipient::User,
        body: "Choose the next step".into(),
        attachments: vec![],
        blocking: true,
        options: vec![QuestionOption { id: "continue".into(), label: "Continue".into(), description: None }],
        card: CardSpec::derived(CardKind::Provide, "Choose the next step"),
    }
}

fn answer(n: usize) -> Command {
    Command::AnswerQuestion { interaction_id: format!("question-{n}").as_str().into(), option_id: "continue".into(), inputs: Default::default(), attachments: vec![] }
}

/// A HOME opened by the domain, and how many commands it has been given.
struct Opened {
    _home: Home,
    runtime: DomainRuntime,
    given: usize,
}

impl Opened {
    fn new(shape: &Shape) -> Self {
        let home = if shape.tasks == REALISTIC.tasks && !shape.sdk_nodes { Home::realistic() } else { Home::built(shape) };
        let runtime = open(&home);
        Self { _home: home, runtime, given: 0 }
    }

    fn next(&mut self) -> usize {
        self.given += 1;
        self.given - 1
    }

    fn tell(&mut self, commands: usize) {
        for _ in 0..commands {
            let n = self.next();
            run(&self.runtime, &Actor::System, &format!("tell-{n}"), tell(n)).unwrap();
        }
    }

    /// A node asks `times` questions and the user answers each: two commands each time.
    fn ask_and_answer(&mut self, times: usize) {
        for _ in 0..times {
            let n = self.next();
            run(&self.runtime, &agent(), &format!("ask-{n}"), ask(n)).unwrap();
            run(&self.runtime, &user(), &format!("answer-{n}"), answer(n)).unwrap();
        }
    }
}

/// The median, over `rounds` rounds, of how many times more processor time `step` takes per
/// command on `large` than on `small`. Each round runs `step` on both, the first of them taking
/// turns, so neither HOME always runs while the Mac is busier.
fn median_ratio(small: &mut Opened, large: &mut Opened, rounds: usize, mut step: impl FnMut(&mut Opened)) -> (f64, Vec<(f64, f64)>) {
    let mut timed = |opened: &mut Opened| {
        let started = cpu_seconds();
        step(opened);
        cpu_seconds() - started
    };
    let mut times = vec![];
    for round in 0..rounds {
        let (small_time, large_time) = if round % 2 == 0 {
            let small_time = timed(small);
            (small_time, timed(large))
        } else {
            let large_time = timed(large);
            (timed(small), large_time)
        };
        times.push((small_time, large_time));
    }
    let mut ratios: Vec<f64> = times.iter().map(|(small, large)| large / small.max(1e-6)).collect();
    ratios.sort_by(f64::total_cmp);
    let median = (ratios[(rounds - 1) / 2] + ratios[rounds / 2]) / 2.0;
    (median, times)
}

fn report(times: &[(f64, f64)], commands_per_round: usize) -> String {
    times.iter().map(|(small, large)| format!("{:.2} ms against {:.2} ms", small * 1000.0 / commands_per_round as f64, large * 1000.0 / commands_per_round as f64)).collect::<Vec<_>>().join("; ")
}

// spec: daemon-memory/command-cost/tell-time-independent-of-domain-size [unit]
#[test]
fn telling_a_running_node_allocates_at_most_1_25_kb_more_per_extra_task_on_the_realistic_home() {
    let (mut small, mut large) = (Opened::new(&SMALL), Opened::new(&REALISTIC));
    small.tell(REALISTIC.running);
    large.tell(REALISTIC.running);

    const COMMANDS: usize = 20;
    let per_command = |opened: &mut Opened| allocated_by(|| opened.tell(COMMANDS)).1 / COMMANDS as u64;
    let (small_bytes, large_bytes) = (per_command(&mut small), per_command(&mut large));
    let extra_tasks = (REALISTIC.tasks - SMALL.tasks) as u64;
    let most = small_bytes + MOST_BYTES_PER_EXTRA_TASK * extra_tasks;
    eprintln!("TellNode: {small_bytes} bytes per command on {} tasks, {large_bytes} on {}; at most {most}", SMALL.tasks, REALISTIC.tasks);

    assert!(
        large_bytes <= most,
        "a TellNode allocates {large_bytes} bytes on {} tasks and {small_bytes} on {}: {} bytes per extra task, at most {MOST_BYTES_PER_EXTRA_TASK}",
        REALISTIC.tasks,
        SMALL.tasks,
        large_bytes.saturating_sub(small_bytes) / extra_tasks
    );
}

// spec: daemon-memory/command-cost/question-time-independent-of-domain-size [unit]
#[test]
fn asking_and_answering_a_question_costs_at_most_three_times_more_on_the_realistic_home() {
    let (mut small, mut large) = (Opened::new(&SMALL), Opened::new(&REALISTIC));

    let (ratio, times) = median_ratio(&mut small, &mut large, 10, |opened| opened.ask_and_answer(10));
    eprintln!("AskQuestion and AnswerQuestion: {ratio:.2} times; per command, small against realistic: {}", report(&times, 20));

    assert!(ratio <= MOST_TIMES, "asking and answering costs {ratio:.1} times more on 2,300 tasks than on 100; per command, small against realistic: {}", report(&times, 20));
}

// spec: daemon-memory/command-cost/node-tasks-found-without-a-look-per-node [unit]
#[test]
fn telling_one_of_60_sdk_nodes_looks_at_each_task_at_most_10_times_to_find_the_task_of_a_node() {
    let opened = Opened::new(&Shape { sdk_nodes: true, ended_events: 3 * (REALISTIC.tasks - REALISTIC.running), busiest_events: 3, running_events: 4 * REALISTIC.running, outputs: 0, ..REALISTIC });
    let tasks = opened.runtime.state().unwrap().tasks.len() as u64;
    assert_eq!(tasks, REALISTIC.tasks as u64);

    let before = measure::tasks_read();
    run(&opened.runtime, &Actor::System, "tell", tell(7)).unwrap();
    let after_command = measure::tasks_read();
    let index = ReadIndex::build(opened.runtime.read().state());
    let looks = measure::tasks_read() - before;
    eprintln!("TellNode on {} SDK nodes: {} looks for the command and {} for the read index", REALISTIC.running, after_command - before, looks - (after_command - before));

    assert_eq!(index.slots().len(), REALISTIC.running, "every node of its own works");
    assert!(after_command - before >= REALISTIC.running as u64, "the command settles the slots on this thread, where the looks are counted");
    assert!(looks <= MOST_LOOKS_PER_TASK * tasks, "{looks} looks at {tasks} tasks to find the task of a node, at most {MOST_LOOKS_PER_TASK} per task");
}

// spec: daemon-memory/command-cost/every-invariant-still-checked [unit]
#[test]
fn every_command_on_the_realistic_home_leaves_a_domain_that_passes_the_whole_check() {
    let opened = Opened::new(&REALISTIC);
    let mut cancelled = 0;
    for n in 0..300 {
        let (actor, id, command) = match n % 6 {
            2 => (agent(), format!("ask-{n}"), ask_on(n, n % 50)),
            3 => (user(), format!("answer-{}", n - 1), answer(n - 1)),
            4 if cancelled < 10 => {
                cancelled += 1;
                (user(), format!("cancel-{n}"), Command::CancelTask { task_id: running(49 + cancelled), reason: Some("Not needed".into()) })
            }
            _ => (Actor::System, format!("tell-{n}"), tell(n % 50)),
        };
        run(&opened.runtime, &actor, &id, command).unwrap_or_else(|error| panic!("command {id} was refused: {error:?}"));
        let read = opened.runtime.read();
        let state = read.state();
        state.validate().unwrap_or_else(|error| panic!("after {id} the whole domain breaks an invariant: {error:?}"));
        assert!(**read.index() == ReadIndex::build(state), "after {id} the read index differs from the one built from scratch");
    }
    assert_eq!(cancelled, 10);
}

/// The domain's rules, with what the test changes on top of what each command does, checked the
/// way a command's result is checked before it commits.
struct Breaking(std::sync::Mutex<Option<fn(&mut DomainState)>>);

impl DomainRules for Breaking {
    fn transition(&self, state: &DomainState, actor: &Actor, envelope: &CommandEnvelope) -> Result<(DomainState, CommandOutcome), DomainError> {
        let (mut next, outcome) = alondra_domain_rules::Rules.transition(state, actor, envelope)?;
        if let Some(change) = *self.0.lock().unwrap() {
            change(&mut next);
            next.validate_change(state)?;
        }
        Ok((next, outcome))
    }
    fn anticipate(&self, state: &DomainState, actor: &Actor, envelope: &CommandEnvelope) -> Result<CommandOutcome, DomainError> {
        alondra_domain_rules::Rules.anticipate(state, actor, envelope)
    }
}

fn worktree_of_running_7(state: &mut DomainState) {
    let task = state.tasks.get_mut(&running(7)).unwrap();
    task.worktrees.insert("/work/running-7".into(), TaskWorktree { origin: WorktreeOrigin::Task, branch: Some("running-7".into()), discard: false, end: None });
}

fn cancel_running_7(state: &mut DomainState) {
    state.tasks.get_mut(&running(7)).unwrap().state = TaskState::Cancelled;
}

// spec: daemon-memory/command-cost/breaking-an-invariant-still-refused [unit]
#[test]
fn a_change_that_breaks_an_invariant_is_refused_on_the_realistic_home() {
    static RULES: Breaking = Breaking(std::sync::Mutex::new(None));
    let rules = &RULES;
    *rules.0.lock().unwrap() = Some(worktree_of_running_7);
    let home = Home::realistic();
    let runtime = DomainRuntime::open_observed(home.path(), &home.database(), &Sqlite(rules), None, vec![]).unwrap();
    run(&runtime, &Actor::System, "worktree", tell(7)).unwrap();
    assert!(runtime.state().unwrap().tasks[&running(7)].open_worktrees().next().is_some());
    let revision = runtime.state().unwrap().revision;

    *rules.0.lock().unwrap() = Some(cancel_running_7);
    let refused = match run(&runtime, &Actor::System, "cancel", tell(3)) {
        Err(alondra_engine_ports::journal::StoreError::Domain(refused)) => refused,
        other => panic!("the change was not refused by the domain: {other:?}"),
    };

    assert_eq!((refused.code.as_str(), refused.message.as_str()), ("invalid_input", "Task running-7 ended with a worktree of its own still there"));
    assert_eq!(runtime.state().unwrap().revision, revision);
}

#[test]
#[ignore = "a measurement: prints how long TellNode takes on HOMEs of 100, 600 and 2,300 tasks"]
fn print_the_time_of_a_command_by_domain_size() {
    /// What else the Mac does slows most rounds of a busy moment, not the fastest one.
    const ROUND: usize = 20;
    let commands: usize = std::env::var("COMMANDS").ok().and_then(|n| n.parse().ok()).unwrap_or(200);
    let sizes: Vec<usize> = std::env::var("TASKS").map(|list| list.split(',').filter_map(|n| n.parse().ok()).collect()).unwrap_or_else(|_| vec![SMALL.tasks, 600, REALISTIC.tasks]);
    for shape in sizes.into_iter().map(|tasks| if tasks == SMALL.tasks { SMALL } else { scaled(tasks) }) {
        let mut opened = Opened::new(&shape);
        opened.tell(REALISTIC.running);
        eprintln!("measuring {} tasks", shape.tasks);
        let (cpu, wall) = (cpu_seconds(), Instant::now());
        let mut rounds: Vec<f64> = (0..commands.div_ceil(ROUND)).map(|_| {
            let before = cpu_seconds();
            opened.tell(ROUND);
            (cpu_seconds() - before) * 1000.0 / ROUND as f64
        }).collect();
        let (cpu, wall) = (cpu_seconds() - cpu, wall.elapsed().as_secs_f64());
        let told = rounds.len() * ROUND;
        rounds.sort_by(f64::total_cmp);
        eprintln!(
            "{} tasks: {told} TellNode, {:.2} ms of processor and {:.2} ms elapsed each; by rounds of {ROUND}, {:.2} ms in the fastest and {:.2} in the median",
            shape.tasks, cpu * 1000.0 / told as f64, wall * 1000.0 / told as f64, rounds[0], rounds[rounds.len() / 2]
        );
    }
}
