use super::*;

proptest! {
    #![proptest_config(Histories::WithSlotChanges.config())]

    // spec: task-slot/slot/one-state-everywhere [unit]
    #[test]
    fn every_history_keeps_the_gate_the_reasons_and_the_screens_in_agreement(history in world::history_with_slot_changes()) {
        Histories::WithSlotChanges.judged_beforehand();
        holds(&history, |verdicts| &verdicts.one_state)?;
    }
}
