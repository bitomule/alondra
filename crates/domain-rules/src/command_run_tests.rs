//! A node hands Alondra the commands it would wait for with run_command, ends its turn and spends
//! nothing while they run: once the last one ends, it is told how every one ended, once.
use super::lifecycle_tests::{exec, last, must, node, sdk_turn, user, world};
use super::*;
use alondra_domain_model::command_runs::{CommandEnd, CommandToRun};

const TEST: &str = "bazelisk test //crates/core:alondra_core_test";

fn command(text: &str) -> CommandToRun {
    CommandToRun { arguments: text.split(' ').map(str::to_owned).collect(), time_limit_minutes: None }
}

fn run(s: &mut DomainState, id: &str, commands: Vec<CommandToRun>) -> Result<CommandOutcome, DomainError> {
    exec(s, node("a"), Command::RunCommands { task_id: "t".into(), interaction_id: id.into(), commands })
}

fn started(s: &mut DomainState, id: &str, index: usize) {
    must(s, Actor::System, Command::RecordCommandStarted { task_id: "t".into(), run: id.into(), index, boot: "boot-1".into(), at_ms: 1_000 });
}

fn ended(s: &mut DomainState, id: &str, index: usize, end: CommandEnd) -> CommandOutcome {
    must(s, Actor::System, Command::RecordCommandEnded { task_id: "t".into(), run: id.into(), index, end })
}

fn exited(code: i32, minutes: u64, tail: &str) -> CommandEnd {
    CommandEnd::Exited { code, millis: minutes * 60_000, tail: tail.into(), output: String::new() }
}

fn end_turn(s: &mut DomainState) -> CommandOutcome {
    must(s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-1".into(), failure: None, failed: None })
}

/// What the node of "t" is told by `outcome`.
fn told(outcome: &CommandOutcome) -> Vec<String> {
    outcome.effects.iter().filter_map(|effect| match effect {
        DomainEffect::NotifyAgent { agent_id, message, .. } if agent_id.0 == "a" => Some(message.clone()),
        _ => None,
    }).collect()
}

/// Task "t" of node "a", whose turn handed Alondra `commands` as call `t-1-run-1` and ended.
fn handed_over(commands: &[&str]) -> DomainState {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    run(&mut s, "t-1-run-1", commands.iter().map(|text| command(text)).collect()).unwrap();
    for index in 0..commands.len() {
        started(&mut s, "t-1-run-1", index);
    }
    end_turn(&mut s);
    s
}

fn turns_started(s: &DomainState) -> usize {
    s.lifecycle_journal[&TaskId::from("t")].iter()
        .filter(|record| matches!(record, LifecycleRecord::TurnStarted { .. } | LifecycleRecord::TurnResumed { .. } | LifecycleRecord::TurnUnprompted { .. }))
        .count()
}

// spec: command-runs/run-and-wake/command-passes [unit]
#[test]
fn a_command_that_ends_well_wakes_the_node_once_with_exit_0_its_time_its_last_lines_and_its_output() {
    let mut s = handed_over(&[TEST]);
    let turns = turns_started(&s);

    let outcome = ended(&mut s, "t-1-run-1", 0, CommandEnd::Exited { code: 0, millis: 14 * 60_000, tail: "test result: ok. 412 passed".into(),
        output: ".scratch/runs/t-1-run-1/1.log".into() });

    let told = told(&outcome);
    assert_eq!(told.len(), 1, "{told:?}");
    let message = &told[0];
    for part in [TEST, "exit 0", "14 min", "test result: ok. 412 passed", ".scratch/runs/t-1-run-1/1.log"] {
        assert!(message.contains(part), "the message names {part}: {message}");
    }
    assert_eq!(turns_started(&s), turns, "the node ran no turn between the call and the message");
}

// spec: command-runs/run-and-wake/command-fails [unit]
#[test]
fn a_command_that_fails_wakes_the_node_with_its_code_and_the_end_of_its_output() {
    let mut s = handed_over(&[TEST]);
    let tail: String = (4801..=5000).map(|line| format!("line {line}\n")).collect();

    let outcome = ended(&mut s, "t-1-run-1", 0, CommandEnd::Exited { code: 3, millis: 60_000, tail: tail.clone(),
        output: ".scratch/runs/t-1-run-1/1.log".into() });

    let [message] = told(&outcome).try_into().unwrap();
    assert!(message.contains(TEST) && message.contains("exit 3"), "{message}");
    assert!(message.contains(tail.trim_end()), "the message holds the end of the output: {message}");
    assert!(message.contains(".scratch/runs/t-1-run-1/1.log"), "{message}");
}

// spec: command-runs/run-and-wake/several-wake-once [unit]
#[test]
fn several_commands_wake_the_node_once_when_the_last_one_ends_in_the_order_given() {
    let mut s = handed_over(&["make lint", TEST, "bazelisk build //crates/alondrad:alondrad"]);

    let first = ended(&mut s, "t-1-run-1", 0, exited(0, 2, "clean"));
    let second = ended(&mut s, "t-1-run-1", 1, exited(1, 9, "1 failed"));
    let third = ended(&mut s, "t-1-run-1", 2, exited(0, 20, "built"));

    assert!(told(&first).is_empty() && told(&second).is_empty(), "nothing is told before the last command ends");
    let [message] = told(&third).try_into().unwrap();
    let lint = message.find("`make lint`: exit 0").expect(&message);
    let test = message.find(&format!("`{TEST}`: exit 1")).expect(&message);
    let build = message.find("`bazelisk build //crates/alondrad:alondrad`: exit 0").expect(&message);
    assert!(lint < test && test < build, "{message}");
    assert!(told(&ended(&mut s, "t-1-run-1", 2, exited(0, 20, "built"))).is_empty(), "the same end recorded again tells nothing");
}

// spec: command-runs/run-and-wake/waiting-is-not-an-empty-turn [unit]
#[test]
fn a_turn_that_ends_with_commands_running_waits_for_them_and_is_not_empty() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    run(&mut s, "t-1-run-1", vec![command(TEST)]).unwrap();
    started(&mut s, "t-1-run-1", 0);

    let outcome = end_turn(&mut s);

    let LifecycleRecord::TurnEnded { wake, awaits, .. } = last(&s, "t") else { panic!("{:?}", last(&s, "t")) };
    assert_eq!((wake, awaits), (None, Some(TurnAwait::Commands)), "no empty-turn wake");
    assert!(told(&outcome).is_empty());
    assert!(!outcome.effects.iter().any(|effect| matches!(effect, DomainEffect::NotifyOrchestrator { .. })), "no stall case: {:?}", outcome.effects);
    assert_eq!(s.live_state(&"t".into()), Some(alondra_domain::LiveState::RunningCommands));
    let running = &s.tasks[&TaskId::from("t")].command_runs[0].commands[0];
    assert_eq!((running.text().as_str(), running.started.as_ref().map(|started| started.at_ms)), (TEST, Some(1_000)),
        "the task shows the command's text and when it started");
    let review = must(&mut s, Actor::System, Command::ReviewWaits);
    assert!(told(&review).is_empty(), "the wait holds while the command runs");
}

// spec: command-runs/run-and-wake/node-paused-meanwhile [unit]
// spec: command-runs/run-and-wake/node-paused-meanwhile-2 [unit]
#[test]
fn a_command_that_ends_while_its_node_is_paused_waits_for_the_node_and_comes_first_when_it_resumes() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    run(&mut s, "t-1-run-1", vec![command(TEST)]).unwrap();
    started(&mut s, "t-1-run-1", 0);
    must(&mut s, Actor::System, Command::MoveNode { agent_id: "a".into(), event: NodeEvent::Paused {
        pause: Pause { reason: PauseReason::Memory, since: 1, cut: None, turn_since: None, cleanup: PauseCleanup::Done, released: false } } });
    end_turn(&mut s);
    assert!(s.tasks[&TaskId::from("t")].command_runs[0].commands[0].running(), "a pause stops no command");

    let outcome = ended(&mut s, "t-1-run-1", 0, exited(0, 14, "ok"));
    let [message] = told(&outcome).try_into().unwrap();
    must(&mut s, Actor::System, Command::TellNode { task_id: "t".into(), text: message.clone(), from_user: false, answers: None });
    let turns = turns_started(&s);
    assert!(s.node_pause(&"a".into()).is_some());
    must(&mut s, Actor::System, Command::TellNode { task_id: "t".into(), text: "Carry on".into(), from_user: false, answers: None });
    must(&mut s, Actor::System, Command::MoveNode { agent_id: "a".into(), event: NodeEvent::Resumed });

    assert_eq!(turns_started(&s), turns, "the node was not woken while it was paused");
    let told: Vec<&str> = s.lifecycle_journal[&TaskId::from("t")].iter().filter_map(|record| match record {
        LifecycleRecord::Told { text, .. } => text.as_deref(),
        _ => None,
    }).collect();
    assert_eq!(told.first().copied(), Some(message.as_str()), "its first message once resumed holds the outcome: {told:?}");
}

// spec: command-runs/run-and-wake/task-closed-stops-commands [unit]
#[test]
fn the_node_of_a_task_that_ended_hears_nothing_of_its_commands() {
    let mut s = handed_over(&[TEST, "make lint"]);
    must(&mut s, user(), Command::CancelTask { task_id: "t".into(), reason: None });

    let outcomes = [ended(&mut s, "t-1-run-1", 0, exited(143, 1, "")), ended(&mut s, "t-1-run-1", 1, exited(143, 1, ""))];

    assert!(outcomes.iter().all(|outcome| told(outcome).is_empty()), "the node gets no message about them");
}

// spec: command-runs/run-and-wake/time-limit [unit]
#[test]
fn a_command_stopped_at_its_time_limit_says_so() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    run(&mut s, "t-1-run-1", vec![CommandToRun { time_limit_minutes: Some(30), ..command(TEST) }]).unwrap();

    let outcome = ended(&mut s, "t-1-run-1", 0, CommandEnd::TimedOut { millis: 30 * 60_000, tail: "still building".into(), output: String::new() });

    let [message] = told(&outcome).try_into().unwrap();
    assert!(message.contains(TEST) && message.contains("stopped at its time limit of 30 min"), "{message}");
}

// spec: command-runs/run-and-wake/cannot-start [unit]
#[test]
fn a_command_that_cannot_start_is_reported_with_the_reason() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    run(&mut s, "t-1-run-1", vec![command("no-such-program --version")]).unwrap();

    let outcome = ended(&mut s, "t-1-run-1", 0, CommandEnd::CannotStart { reason: "No such file or directory (os error 2)".into() });

    let [message] = told(&outcome).try_into().unwrap();
    assert!(message.contains("no-such-program --version") && message.contains("could not start: No such file or directory"), "{message}");
}

// spec: command-runs/run-and-wake/alondra-restarts [unit]
#[test]
fn a_command_cut_short_by_a_restart_asks_the_node_to_run_it_again() {
    let mut s = handed_over(&[TEST]);

    let outcome = ended(&mut s, "t-1-run-1", 0, CommandEnd::Cut);

    let [message] = told(&outcome).try_into().unwrap();
    assert!(message.contains(TEST) && message.contains("cut short by a restart of Alondra; run it again"), "{message}");
}

// spec: command-runs/run-and-wake/limits [unit]
#[test]
fn a_call_outside_the_limits_is_refused_and_starts_nothing() {
    let cases: [(usize, Vec<CommandToRun>, &str); 4] = [
        (0, vec![], "commands holds 1 to 4 items"),
        (0, vec![command(TEST); 5], "commands holds 1 to 4 items"),
        (3, vec![command(TEST); 2], "a task runs at most 4 commands at once"),
        (0, vec![CommandToRun { time_limit_minutes: Some(300), ..command(TEST) }], "a time limit is 1 to 240 minutes"),
    ];
    for (running, given, message) in cases {
        let mut s = world();
        sdk_turn(&mut s, "t", "a");
        if running > 0 {
            run(&mut s, "earlier", vec![command(TEST); running]).unwrap();
        }
        let before = s.tasks[&TaskId::from("t")].command_runs.clone();

        let error = run(&mut s, "t-1-run-1", given).unwrap_err();

        assert_eq!(error.code, "invalid_input");
        assert!(error.to_string().contains(message), "{error}");
        assert_eq!(s.tasks[&TaskId::from("t")].command_runs, before, "no new command starts");
    }
}

// spec: command-runs/run-and-wake/sent-twice-runs-once [unit]
#[test]
fn the_same_call_sent_twice_runs_its_commands_once() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    run(&mut s, "t-1-run-1", vec![command(TEST)]).unwrap();

    let again = run(&mut s, "t-1-run-1", vec![command(TEST)]).unwrap_err();

    assert_eq!(again.code, "no_effect");
    assert!(again.to_string().contains("already started its commands"), "{again}");
    let runs = &s.tasks[&TaskId::from("t")].command_runs;
    assert_eq!((runs.len(), runs[0].commands.len()), (1, 1), "the command runs once");
}

#[test]
fn an_id_reused_days_later_for_other_commands_is_refused_and_leaves_the_task_without_a_wait() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    run(&mut s, "t-1-run-1", vec![command(TEST)]).unwrap();
    started(&mut s, "t-1-run-1", 0);
    ended(&mut s, "t-1-run-1", 0, exited(0, 1, "ok"));
    let before = s.tasks[&TaskId::from("t")].command_runs.clone();

    let error = run(&mut s, "t-1-run-1", vec![command("make lint")]).unwrap_err();
    end_turn(&mut s);

    assert_eq!(error.code, "interaction_id_reused");
    assert!(error.to_string().contains("new interaction_id") && !error.to_string().contains("Alondra tells you once"), "{error}");
    assert_eq!(s.tasks[&TaskId::from("t")].command_runs, before, "nothing starts");
    let LifecycleRecord::TurnEnded { awaits, .. } = last(&s, "t") else { panic!("{:?}", last(&s, "t")) };
    assert_eq!(awaits, None,"no wait for commands that do not run");
}

#[test]
fn the_same_commands_sent_again_after_they_ended_answer_with_how_they_ended() {
    let mut s = handed_over(&[TEST]);
    ended(&mut s, "t-1-run-1", 0, exited(1, 1, "boom"));

    let error = run(&mut s, "t-1-run-1", vec![command(TEST)]).unwrap_err();

    assert_eq!(error.code, "interaction_id_reused");
    assert!(error.to_string().contains(&format!("`{TEST}`: exit 1")), "{error}");
}

#[test]
fn only_the_node_of_the_task_hands_it_commands() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");

    let error = exec(&mut s, node("b"), Command::RunCommands { task_id: "t".into(), interaction_id: "t-1-run-1".into(), commands: vec![command(TEST)] }).unwrap_err();

    assert_eq!(error.code, "not_assigned");
}

// spec: command-runs/slot/command-after-the-merge-wakes [unit]
#[test]
fn a_command_handed_over_after_the_merge_wakes_the_node_once_for_a_turn_that_waits_for_no_slot() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    let targets = || vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: "head1".into() }];
    must(&mut s, node("a"), Command::RegisterPr {
        task_id: "t".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "owner/repo".into(), number: 1,
        head: "head1".into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None,
    });
    must(&mut s, node("a"), Command::DeclarePostMergeWork { task_id: "t".into(), reason: Some("Watch the release".into()), waits_for: vec![] });
    must(&mut s, node("a"), Command::PresentResult {
        checklist: vec![], attachments: vec![], task_id: "t".into(), interaction_id: "final".into(), body: "Done".into(),
        targets: targets(), is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the result", &[], true),
    });
    end_turn(&mut s);
    must(&mut s, user(), Command::AcceptDelivery { presentation_id: "final".into(), targets: targets() });
    must(&mut s, Actor::System, Command::ObservePrState {
        pr_id: "pr".into(), head: "head1".into(), base: "main".into(), state: PrState::Merged, merged_head: Some("head1".into()),
    });
    must(&mut s, Actor::System, Command::ReturnSlots { task_ids: ["t".into()].into() });
    run(&mut s, "after-merge", vec![command("gh run watch 42")]).unwrap();
    assert!(s.waits_for_turn(&"t".into()), "the command waits for a slot");
    started(&mut s, "after-merge", 0);
    assert!(s.tasks[&TaskId::from("t")].owns_slot(), "the command that runs holds one");

    let outcome = ended(&mut s, "after-merge", 0, exited(0, 14, "completed"));

    let told = told(&outcome);
    assert_eq!(told.len(), 1, "{told:?}");
    for part in ["gh run watch 42", "exit 0"] {
        assert!(told[0].contains(part), "the message names {part}: {}", told[0]);
    }
    assert!(!s.turn_passes_gate(&"t".into()) && !s.waits_for_turn(&"t".into()), "the turn that reads it waits for no slot");
}

fn run_specs(s: &mut DomainState, component: Option<&str>, worktree: Option<&str>) -> Result<CommandOutcome, DomainError> {
    exec(s, node("a"), Command::RunSpecs { task_id: "t".into(), interaction_id: "t-1-specs-1".into(), component: component.map(str::to_owned), worktree: worktree.map(str::to_owned) })
}

fn spec_commands(s: &DomainState) -> Vec<(Vec<String>, Option<String>)> {
    s.tasks[&TaskId::from("t")].command_runs.iter().flat_map(|run| &run.commands).map(|command| (command.arguments.clone(), command.folder.clone())).collect()
}

fn working() -> DomainState {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    s
}

// spec: node-calls/spec-tools/spec-run-records-what-the-command-line-records [unit]
#[test]
fn spec_run_runs_the_command_that_records_and_wakes_the_node_once() {
    let mut s = working();
    run_specs(&mut s, None, None).unwrap();
    assert_eq!(spec_commands(&s), [(["alondra", "spec", "run"].map(str::to_owned).to_vec(), None)]);
    started(&mut s, "t-1-specs-1", 0);
    end_turn(&mut s);

    let woken = told(&ended(&mut s, "t-1-specs-1", 0, exited(0, 3, "")));

    assert_eq!(woken.len(), 1);
    assert!(woken[0].contains("`spec_run`") && !woken[0].contains("alondra spec") && woken[0].contains("exit 0"), "{woken:?}");
}

// spec: node-calls/spec-tools/spec-run-narrowed-to-a-component [unit]
#[test]
fn spec_run_of_a_component_runs_only_that_component() {
    let mut s = working();
    run_specs(&mut s, Some("billing"), None).unwrap();
    assert_eq!(spec_commands(&s)[0].0, ["alondra", "spec", "run", "billing"].map(str::to_owned).to_vec());

    let refused = run_specs(&mut working(), Some("--all"), None).unwrap_err();
    assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("invalid_input", Some("component")));
}

// spec: node-calls/spec-tools/spec-run-tells-the-agent-what-failed [unit]
#[test]
fn a_failed_spec_run_wakes_the_node_with_the_end_of_its_output() {
    let mut s = working();
    run_specs(&mut s, None, None).unwrap();
    started(&mut s, "t-1-specs-1", 0);
    end_turn(&mut s);
    let end = CommandEnd::Exited { code: 1, millis: 60_000, tail: "billing/refund-what-is-left failed".into(), output: ".scratch/runs/t-1-specs-1/1.log".into() };

    let woken = told(&ended(&mut s, "t-1-specs-1", 0, end));

    assert!(woken[0].contains("exit 1") && woken[0].contains("billing/refund-what-is-left failed") && woken[0].contains(".scratch/runs/t-1-specs-1/1.log"), "{woken:?}");
}

// spec: node-calls/spec-tools/spec-run-counts-among-the-commands-of-its-task [unit]
#[test]
fn spec_run_is_refused_while_four_commands_run() {
    let mut s = working();
    run(&mut s, "t-1-run-1", (0..4).map(|_| command(TEST)).collect()).unwrap();

    let refused = run_specs(&mut s, None, None).unwrap_err();

    assert_eq!(refused.code, "invalid_input");
    assert!(refused.message.contains("a task runs at most 4 commands at once"), "{}", refused.message);
    assert_eq!(spec_commands(&s).len(), 4);
}

// spec: node-calls/spec-tools/the-spec-tools-work-in-another-worktree-of-the-task [unit]
// spec: node-calls/spec-tools/the-spec-tools-refuse-a-folder-that-is-not-of-the-task [unit]
#[test]
fn spec_run_works_only_in_the_worktrees_of_the_task() {
    let mut s = working();
    must(&mut s, Actor::System, Command::RecordTaskWorktree { task_id: "t".into(), path: "/Users/ana/work/site".into(), origin: WorktreeOrigin::Task, branch: None });

    let refused = run_specs(&mut s, None, Some("/Users/ana/work/other")).unwrap_err();
    assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("unknown_worktree", Some("worktree")));
    assert!(spec_commands(&s).is_empty());

    run_specs(&mut s, None, Some("/Users/ana/work/site")).unwrap();
    assert_eq!(spec_commands(&s)[0].1.as_deref(), Some("/Users/ana/work/site"));
}
