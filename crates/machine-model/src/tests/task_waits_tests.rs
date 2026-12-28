use super::*;

proptest! {
    #![proptest_config(Histories::WithADependency.config())]

    // spec: task-waits/wait-is-a-dependency/no-unseen-or-finished-wait [unit]
    #[test]
    fn no_history_leaves_a_task_waiting_for_what_is_over_or_unseen(history in history_with_a_dependency()) {
        Histories::WithADependency.judged_beforehand();
        holds(&history, |verdicts| &verdicts.waits)?;
    }

    #[test]
    fn a_task_waiting_for_another_ends_live_or_in_the_users_hands_with_no_card_by_the_clock(history in history_with_a_dependency()) {
        Histories::WithADependency.judged_beforehand();
        holds(&history, |verdicts| &verdicts.ends)?;
        holds(&history, |verdicts| &verdicts.clock_cards)?;
        holds(&history, |verdicts| &verdicts.unlisted)?;
        holds(&history, |verdicts| &verdicts.unhanded)?;
    }
}
