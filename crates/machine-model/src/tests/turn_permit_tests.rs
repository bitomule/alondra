// spec: turn-permit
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

fn checked(history: &History) -> Result<(), String> {
    let mut machine = Machine::new(history);
    for action in &history.actions {
        machine.act(action);
        if let Some(why) = let_go_on_with_nobody(&machine) {
            return Err(with_trace(&machine, format!("{why} after {action:?}")));
        }
    }
    let mut broken = None;
    machine.rest(|machine| broken = broken.take().or_else(|| let_go_on_with_nobody(machine)));
    if let Some(why) = broken.or_else(|| judge(history).answers) {
        return Err(with_trace(&machine, why));
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, failure_persistence: None, rng_seed: proptest::test_runner::RngSeed::Fixed(7), ..ProptestConfig::default() })]

    // spec: turn-permit/turn-permit/no-history-leaves-a-turn-let-go-on-with-nobody-carrying-it
    #[test]
    fn no_history_leaves_a_turn_let_go_on_with_nobody_carrying_it(history in world::history_with_execution_holds()) {
        checked(&history).map_err(TestCaseError::fail)?;
    }
}
