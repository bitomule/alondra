//! What bazelqueue says about its requests: Alondra decides on `jobs[].state` and
//! `jobs[].request.workspace` of `bazelqueue status --json`, the builds a worktree still has queued
//! or running.
use std::collections::BTreeSet;
use std::io::Read as _;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const ANSWER_WITHIN: Duration = Duration::from_secs(2);

/// The workspaces with a request not finished yet; none when the queue is not installed, does not
/// answer in time or answers something else, so a missing queue never keeps a node asleep.
pub(crate) fn unfinished_workspaces() -> BTreeSet<String> {
    let Ok(mut child) = Command::new("bazelqueue").args(["status", "--json"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return BTreeSet::new() };
    let Some(mut stdout) = child.stdout.take() else { return BTreeSet::new() };
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).map(|_| bytes)
    });
    let started = Instant::now();
    while child.try_wait().ok().flatten().is_none() {
        if started.elapsed() >= ANSWER_WITHIN {
            let _ = child.kill();
            let _ = child.wait();
            return BTreeSet::new();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    reader.join().ok().and_then(Result::ok).map(|bytes| parse_unfinished(&bytes)).unwrap_or_default()
}

fn parse_unfinished(status: &[u8]) -> BTreeSet<String> {
    let Ok(status) = serde_json::from_slice::<serde_json::Value>(status) else { return BTreeSet::new() };
    status.get("jobs").and_then(|jobs| jobs.as_array()).into_iter().flatten()
        .filter(|job| job.get("state").and_then(|state| state.as_str()).is_some_and(|state| state != "finished"))
        .filter_map(|job| job.pointer("/request/workspace")?.as_str().map(str::to_owned))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::parse_unfinished;

    #[test]
    fn only_the_workspaces_of_requests_not_finished_wait() {
        let status = br#"{"jobs":[
            {"state":"queued","request":{"workspace":"/w/a"}},
            {"state":"running","request":{"workspace":"/w/b"}},
            {"state":"finished","request":{"workspace":"/w/c"}},
            {"state":"queued","request":{}}]}"#;
        assert_eq!(parse_unfinished(status), ["/w/a".to_owned(), "/w/b".to_owned()].into());
        assert!(parse_unfinished(b"not json").is_empty());
        assert!(parse_unfinished(br#"{"held":true}"#).is_empty());
    }
}
