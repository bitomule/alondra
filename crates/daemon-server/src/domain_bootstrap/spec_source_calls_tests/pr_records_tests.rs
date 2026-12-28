use super::*;

// spec: pr-records/round-of-a-pull-request/a-result-is-read-and-written-from-the-worktree-of-its-round [unit]
#[tokio::test]
async fn the_answer_of_the_user_is_written_from_the_worktree_of_the_pull_request_it_is_about() {
    for named in [Some("owner/app#6"), Some("owner/app#5"), None] {
        let (fixture, ledger, root) = asking_a_judgment_of(named).await;
        let writing = writer(&fixture).await;

        press(&fixture, "holds");
        until(&fixture, || owed(&fixture) == 0).await;

        let of_its_round = if named == Some("owner/app#6") { beside(&root) } else { root };
        assert_eq!(*ledger.written_from.lock().unwrap(), [of_its_round], "{named:?}");
        writing.abort();
    }
}
