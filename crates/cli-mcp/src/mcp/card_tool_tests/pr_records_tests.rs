use super::*;

// spec: pr-records/round-of-a-pull-request/a-result-is-read-and-written-from-the-worktree-of-its-round [unit]
#[test]
fn a_judgment_is_written_to_the_ledger_from_the_worktree_alondra_validates_the_round_in() {
    let call = json!({"task_id":"t-1","subject":"billing/refund-what-is-left [review]","check":"judged","verdict":"met","reasoning":"It gives back 12 EUR"});
    for (answered, worktree) in [(r#"{"effect":["Validation recorded."],"worktree":"/second"}"#, Some("/second")), (r#"{"effect":["Validation recorded."]}"#, None)] {
        let (base, daemon) = scripted_daemon(vec![Daemon::Answers(EPOCH), Daemon::Answers(answered)]);
        let mut written_from = vec![];

        let answer = record_validation(&crate::test_client(base), &"a".repeat(64), &call, &mut |from, _, _| {
            written_from.push(from.map(std::path::Path::to_path_buf));
            Ok(true)
        }).unwrap();

        daemon.join().unwrap();
        assert_eq!(written_from, [worktree.map(PathBuf::from)]);
        assert_eq!(answer.contains("/second"), worktree.is_some(), "{answer}");
    }
}
