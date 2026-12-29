use super::*;

// spec: validation-verdicts/person-judgment/alondra-writes-the-answer-to-the-ledger [unit]
#[tokio::test]
async fn the_answer_of_the_user_is_written_to_the_ledger_with_no_call_of_the_agent() {
    for (option, met) in [("holds", true), ("does_not_hold", false)] {
        let (fixture, ledger) = asking_a_judgment().await;
        let writing = writer(&fixture).await;

        press(&fixture, option);
        until(&fixture, || owed(&fixture) == 0).await;

        assert_eq!(*ledger.written.lock().unwrap(), [PersonJudgment { subject: "billing/refund-screen [look]".into(), inputs: "shown".into(), met, reasoning: "The total is cut".into() }], "{option}");
        writing.abort();
    }
}

// spec: validation-verdicts/person-judgment/a-judgment-that-could-not-be-written-is-written-the-next-time-it-is-needed [unit]
#[tokio::test]
async fn an_owed_judgment_is_written_when_the_agent_asks_for_validation_or_delivers() {
    let calls = [json!({"kind":"ready_for_validation", "task_id":TASK}),
        json!({"kind":"present_result", "task_id":TASK, "interaction_id":"result-1", "body":"Refunds give back what is left", "targets":[], "is_final":true})];
    for (call, restarted) in calls.iter().flat_map(|call| [(call, false), (call, true)]) {
        let (mut fixture, ledger) = asking_a_judgment().await;
        if restarted {
            press(&fixture, "holds");
            let writing = writer(&fixture).await;
            assert!(ledger.written.lock().unwrap().is_empty(), "what was owed at the start waits for its node");
            writing.abort();
        } else {
            *ledger.refusal.lock().unwrap() = Some("origin could not be reached");
            let writing = writer(&fixture).await;
            press(&fixture, "holds");
            until(&fixture, || told(&fixture).contains("origin could not be reached")).await;
            writing.abort();
            *ledger.refusal.lock().unwrap() = None;
        }
        assert_eq!(owed(&fixture), 1, "{call}, restarted: {restarted}");
        let asked = questions(&fixture);

        let mut envelope = fixture.envelope(call.clone());
        envelope["expected_revision"] = json!(0);
        let answered = fixture.post(&fixture.agent, &envelope).await;

        assert_eq!(ledger.written.lock().unwrap().len(), 1, "{call}, restarted: {restarted}: {answered:?}");
        assert_eq!((owed(&fixture), questions(&fixture)), (0, asked), "{call}, restarted: {restarted}");
    }
}

// spec: validation-verdicts/person-judgment/a-judgment-is-not-written-over-files-the-user-did-not-see [unit]
#[tokio::test]
async fn the_agent_is_told_that_the_judgment_is_kept_and_why_it_is_not_in_the_ledger() {
    let (fixture, ledger) = asking_a_judgment().await;
    *ledger.refusal.lock().unwrap() = Some("the files it reads in the worktree are not the ones the card showed");
    let writing = writer(&fixture).await;

    press(&fixture, "holds");
    until(&fixture, || told(&fixture).contains("not in the ledger yet")).await;

    let said = told(&fixture);
    assert!(said.contains("billing/refund-screen [look] is kept for commit 0123456789 and is not in the ledger yet: the files it reads in the worktree are not the ones the card showed"), "{said}");
    assert!(ledger.written.lock().unwrap().is_empty());
    assert_eq!(owed(&fixture), 1);
    writing.abort();
}
