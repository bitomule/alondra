use super::*;

proptest! {
    #![proptest_config(Histories::WithChecksAndRoles.config())]

    // spec: finished-checks/alondra-step/nobody-on-it-is-impossible [unit]
    #[test]
    fn no_history_leaves_a_task_standing_still_with_nobody_on_it(history in world::history_with_checks_and_roles()) {
        Histories::WithChecksAndRoles.judged_beforehand();
        holds(&history, |verdicts| &verdicts.nobody)?;
    }
}

/// The node opens a pull request and stops with nothing to say while the orchestrator answers
/// nothing: the checks that finish then reach it, and settle the case of its stop.
// spec: finished-checks/alondra-step/nobody-on-it-is-impossible [unit]
#[test]
fn a_node_that_stopped_hears_of_its_checks_while_the_orchestrator_answers_nothing() {
    use super::super::world::{Action, Turn};
    let history = History { script: std::iter::once(Turn::OpenPr).chain(vec![Turn::Empty; 12]).collect(), slots: 3, depends: None, moves_slots: false, actions: vec![] };
    let mut machine = Machine::new(&history);
    let first = TaskId::from(TASKS[0]);
    let stopped = |machine: &Machine| machine.state().lifecycle_of(&first).unwrap().cards().iter().any(|(_, reason)| *reason == alondra_domain::WaitReason::Unheard);
    machine.act(&Action::OrchestratorAnswers(false));
    for _ in 0..12 {
        if stopped(&machine) {
            break;
        }
        machine.act(&Action::TurnEnds(0));
    }
    assert!(stopped(&machine), "{}", with_trace(&machine, "its node never stopped".into()));
    machine.act(&Action::ChecksEnd { task: 0, failed: true });
    let state = machine.state();
    assert_eq!(state.pr_checks.values().map(|checks| checks.news.clone()).collect::<Vec<_>>(), [alondra_domain_model::ChecksNews::Told], "{}", with_trace(&machine, "its node was not told".into()));
    assert!(!stopped(&machine), "the news settles the case of the stop");
}
