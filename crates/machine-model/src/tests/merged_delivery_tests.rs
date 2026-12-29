use super::*;

proptest! {
    #![proptest_config(Histories::WithMerges.config())]

    // spec: merged-delivery/merged-delivery/merged-delivery-has-a-way-out [unit]
    #[test]
    fn a_task_whose_pull_requests_merged_goes_on_or_closes(history in world::history_with_merges()) {
        Histories::WithMerges.judged_beforehand();
        holds(&history, |verdicts| &verdicts.merged)?;
        holds(&history, |verdicts| &verdicts.invariants)?;
        holds(&history, |verdicts| &verdicts.one_state)?;
    }
}

/// The turn that runs the work left for after the merge ends while the user has its node paused:
/// resuming the node tells it to go on with that work.
// spec: merged-delivery/merged-delivery/merged-delivery-has-a-way-out [unit]
#[test]
fn a_node_paused_during_its_work_after_the_merge_goes_on_when_resumed() {
    use super::super::world::{Action, Turn, UserAct};
    let history = History {
        script: vec![Turn::DeliverLeavingWork, Turn::DeliverLeavingWork], slots: 3, depends: None, moves_slots: false,
        actions: vec![Action::TurnEnds(0), Action::User(UserAct::Accept, 0), Action::User(UserAct::Pause, 0), Action::User(UserAct::Resume, 0)],
    };
    assert_eq!(judge(&history).merged, None);
}

/// The host of a node at its work after the merge is stopped, and the orchestrator tells it to go
/// on: a new host takes its session, since no slot of the gate brings it one.
// spec: merged-delivery/merged-delivery/merged-delivery-has-a-way-out [unit]
#[test]
fn a_node_whose_host_stopped_during_its_work_after_the_merge_goes_on_when_told() {
    use super::super::world::{Action, Turn, UserAct};
    let history = History {
        script: vec![Turn::DeliverLeavingWork], slots: 3, depends: None, moves_slots: false,
        actions: vec![Action::TurnEnds(0), Action::User(UserAct::Accept, 0), Action::StopsHost(0)],
    };
    assert_eq!(judge(&history).merged, None);
}
