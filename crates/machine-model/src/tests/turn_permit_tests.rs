// spec: turn-permit
use super::world::Action;
use super::*;

/// A permit whose turn needs a host that no one runs.
fn let_go_on_with_nobody(machine: &Machine) -> Option<String> {
    let state = machine.state();
    machine.permits.tasks()
        .find(|task| matches!(machine.permits.of(task), TurnPermit::Carried { .. })
            && !machine.world.hosts.contains_key(*task)
            && state.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.host_released() && lifecycle.waits_for_slot()))
        .map(|task| format!("{task} was let go on and nobody carries its turn"))
}

/// A task whose input is still pending and waits for none of the user, another task, its turn or
/// room on the Mac.
fn pending_and_waiting_for_nothing(machine: &Machine) -> Option<String> {
    let state = machine.state();
    let index = ReadIndex::build(&state);
    open_tasks(&state).into_iter()
        .filter(|task| state.lifecycle_of(task).is_ok_and(|lifecycle| !lifecycle.pending_inputs().is_empty()))
        .filter(|task| !state.waits_for_turn(task) && !matches!(situation(&index, task),
            Situation::NeedsYou | Situation::Paused | Situation::Delivered(Delivery::ForReview)
            | Situation::Waiting(WaitsFor::Tasks | WaitsFor::Slot | WaitsFor::Machine | WaitsFor::Disk)))
        .map(|task| format!("{task} has an input pending and reads {:?}", situation(&index, &task)))
        .next()
}

fn checked(history: &History) -> Result<(), String> {
    let mut history = history.clone();
    history.actions.extend((0..TASKS.len()).map(Action::ReleasesExecution));
    history.actions.extend([Action::MemoryTight(false), Action::DiskFull(false)]);
    let mut machine = Machine::new(&history);
    for action in &history.actions {
        machine.act(action);
        if let Some(why) = let_go_on_with_nobody(&machine) {
            return Err(with_trace(&machine, format!("{why} after {action:?}")));
        }
    }
    let mut broken = None;
    machine.rest(|machine| broken = broken.take().or_else(|| let_go_on_with_nobody(machine)));
    if let Some(why) = broken.or_else(|| pending_and_waiting_for_nothing(&machine)).or_else(|| unheard(&machine, &machine.state())) {
        return Err(with_trace(&machine, why));
    }
    let verdicts = judge(&history);
    match [verdicts.answers, verdicts.ends].into_iter().flatten().next() {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, failure_persistence: None, rng_seed: proptest::test_runner::RngSeed::Fixed(7), ..ProptestConfig::default() })]

    // spec: turn-permit/turn-permit/no-history-leaves-a-turn-let-go-on-with-nobody-carrying-it
    #[test]
    fn no_history_leaves_a_turn_let_go_on_with_nobody_carrying_it(history in world::history_with_execution_holds()) {
        checked(&history).map_err(TestCaseError::fail)?;
    }
}
