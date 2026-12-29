use super::*;

// spec: validation-verdicts/rejected-test/a-rejection-stays-out-of-the-ledger [unit]
#[test]
fn rejecting_a_test_writes_no_ledger_entry_and_says_so() {
    let (base, daemon) = scripted_daemon(vec![Daemon::Answers(EPOCH), Daemon::Answers(r#"{"effect":["Validation recorded."]}"#)]);
    let call = json!({"task_id":"t-1","subject":"billing/refund-what-is-left [unit]","check":"check","verdict":"unmet","reasoning":"It only refunds the whole order"});

    let answer = record_validation(&crate::test_client(base), &"a".repeat(64), &call, &mut |_, judgment, _| panic!("{} is written to the ledger", judgment.subject)).unwrap();

    daemon.join().unwrap();
    assert!(answer.contains("The verdict on a test stays in this task, and Probata's ledger keeps its pass"), "{answer}");
}
