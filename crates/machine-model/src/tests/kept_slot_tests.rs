use super::*;

proptest! {
    #![proptest_config(Histories::Plain.config())]

    #[test]
    fn every_task_ends_live_or_in_the_users_hands(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.ends)?;
    }

    #[test]
    fn nothing_reads_as_working_without_a_live_session_or_process(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.working)?;
    }

    // spec: kept-slot/kept-slot/same-count-everywhere [unit]
    #[test]
    fn the_counts_agree_at_every_step(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.counts)?;
    }

    // spec: kept-slot/kept-slot/over-the-limit-only-by-a-return [unit]
    #[test]
    fn no_slot_goes_over_the_limit_to_a_task_that_owns_none(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.slots)?;
    }

    #[test]
    fn an_acknowledged_command_changed_the_state_or_was_a_repeat(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.unchanged)?;
    }

    // spec: running-reason/declared-wait/never-running-without-a-reason [unit]
    #[test]
    fn no_history_leaves_a_running_task_without_a_reason(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.reasons)?;
    }

    #[test]
    fn every_step_keeps_the_domain_invariants(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.invariants)?;
    }

    #[test]
    fn every_step_keeps_the_domain_invariants_when_answers_come_again(history in world::history_with_answers_again()) {
        Histories::WithAnswersAgain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.invariants)?;
    }

    #[test]
    fn an_answer_given_again_never_changes_the_state(history in world::history_with_answers_again()) {
        Histories::WithAnswersAgain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.stale_answers)?;
    }

    #[test]
    fn a_close_always_leaves_running(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.close)?;
    }

    #[test]
    fn a_step_never_re_arms_in_a_loop(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.rearms)?;
    }

    #[test]
    fn no_node_is_woken_more_than_three_times_without_progress(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.wakes)?;
    }

    #[test]
    fn a_move_ends_moved_or_refused(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.moves)?;
    }

    #[test]
    fn no_deadline_ends_in_a_card_for_the_user(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.clock_cards)?;
    }

    #[test]
    fn an_answer_always_reaches_its_turn(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.answers)?;
    }

    #[test]
    fn an_answered_card_a_task_waits_on_always_has_its_answer_owed_to_the_node(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.owed_answers)?;
    }

    #[test]
    fn a_task_waits_for_the_user_only_on_a_card_the_inbox_lists(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.unlisted)?;
    }

    #[test]
    fn a_closing_node_is_never_taken_over_asks_nothing_and_keeps_no_host(history in world::history_with_cleanups()) {
        Histories::WithCleanups.judged_beforehand();
        holds(&history, |verdicts| &verdicts.closing)?;
    }

    // spec: node-stall/no-carry-on-cards/no-history-asks-only-to-go-on [unit]
    #[test]
    fn no_card_asks_the_user_only_to_carry_on(history in world::history_with_failed_turns()) {
        Histories::WithFailedTurns.judged_beforehand();
        holds(&history, |verdicts| &verdicts.carry_on_only)?;
    }

    #[test]
    fn a_task_the_orchestrator_has_to_re_plan_was_always_handed_to_it(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.unhanded)?;
    }
}

proptest! {
    #![proptest_config(Histories::WithCommandsAndWaits.config())]

    // spec: running-reason/declared-wait/never-running-without-a-reason [unit]
    #[test]
    fn no_task_handing_commands_or_waiting_for_others_runs_without_a_reason(history in world::history_with_commands_and_waits()) {
        Histories::WithCommandsAndWaits.judged_beforehand();
        holds(&history, |verdicts| &verdicts.reasons)?;
    }

    // spec: kept-slot/kept-slot/same-count-everywhere [unit]
    #[test]
    fn the_counts_agree_with_commands_and_waits(history in world::history_with_commands_and_waits()) {
        Histories::WithCommandsAndWaits.judged_beforehand();
        holds(&history, |verdicts| &verdicts.counts)?;
    }

    // spec: kept-slot/kept-slot/over-the-limit-only-by-a-return [unit]
    #[test]
    fn no_slot_goes_over_the_limit_with_commands_and_waits(history in world::history_with_commands_and_waits()) {
        Histories::WithCommandsAndWaits.judged_beforehand();
        holds(&history, |verdicts| &verdicts.slots)?;
    }
}
