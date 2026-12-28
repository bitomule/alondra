// implements: github-reads
//! Asking GitHub whether a repository's pull requests changed, without reading them: conditional
//! requests carry the ETag GitHub gave last time, and an answer 304 costs no rate limit
//! (docs.github.com, "Best practices for using the REST API").
use crate::cli::{Asked, GhCli};
use alondra_engine_ports::github::{GhFailure, HttpAnswer, Pending};
use alondra_engine_ports::github_limit::{Origin, counted_as};
use alondra_engine_ports::github_reads::{DEFAULT_POLL_INTERVAL, Polled, ReadChanges, Reuse};
use serde_json::Value;
use std::time::Duration;

/// The open pull requests of a repository, the most recently updated first and only one of them:
/// whichever pull request is pushed to, commented on, reviewed, merged or closed, that answer
/// changes.
fn listing(repository: &str) -> String {
    format!("repos/{repository}/pulls?state=open&sort=updated&direction=desc&per_page=1")
}

fn check_runs(repository: &str, head: &str) -> String {
    format!("repos/{repository}/commits/{head}/check-runs?per_page=100")
}

fn statuses(repository: &str, head: &str) -> String {
    format!("repos/{repository}/commits/{head}/status?per_page=100")
}

/// What the listing says of its pull request. GitHub embeds the whole repository in it, whose push
/// date moves with any branch: that alone says nothing of a pull request.
fn listed(body: &[u8]) -> String {
    let Ok(mut listing) = serde_json::from_slice::<Value>(body) else { return String::from_utf8_lossy(body).into_owned() };
    for pull in listing.as_array_mut().into_iter().flatten() {
        for side in ["head", "base"] {
            if let Some(repository) = pull[side]["repo"].as_object_mut() {
                for moved_by_any_push in ["pushed_at", "updated_at", "size"] {
                    repository.remove(moved_by_any_push);
                }
            }
        }
    }
    listing.to_string()
}

impl GhCli {
    /// One conditional request: GitHub's answer when it is not the one it gave last, and no sooner
    /// than when it may be asked again.
    async fn conditional(&self, host: &str, path: &str) -> Result<(Option<HttpAnswer>, Duration), GhFailure> {
        let host = alondra_domain_model::normalize_pr_host(host);
        let known = self.reads.etags.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(path).cloned();
        let header = known.as_ref().map(|etag| format!("If-None-Match: {etag}"));
        let mut args = vec!["--hostname", host.as_str()];
        if let Some(header) = &header {
            args.extend(["-H", header.as_str()]);
        }
        args.push(path);
        let answer = self.api(&args, Duration::from_secs(30)).await?;
        let next_after = answer.headers.get("x-poll-interval").and_then(|seconds| seconds.parse().ok()).map_or(DEFAULT_POLL_INTERVAL, Duration::from_secs);
        if answer.status == 304 {
            self.not_modified();
            return Ok((None, next_after));
        }
        if !answer.success() {
            return Err(answer.failure());
        }
        let mut etags = self.reads.etags.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match answer.headers.get("etag") {
            Some(etag) => etags.insert(path.to_owned(), etag.clone()),
            None => etags.remove(path),
        };
        drop(etags);
        Ok((Some(answer), next_after))
    }

    /// Keeps what `path` says now, and gives what it said before.
    fn seen(&self, path: &str, now: String) -> Option<String> {
        self.reads.seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(path.to_owned(), now)
    }

    /// Whether a branch the open pull requests merge into moved, when a push that touched none of
    /// them is all the listing can have answered for.
    async fn base_moved(&self, host: &str, repository: &str) -> Result<bool, GhFailure> {
        let bases = self.reads.batches.latest(host, repository, &()).map(|read| read.bases()).unwrap_or_default();
        let mut moved = false;
        for (base, read_at) in bases {
            let path = format!("repos/{repository}/git/ref/heads/{base}");
            let (Some(answer), _) = self.conditional(host, &path).await? else { continue };
            let tip = serde_json::from_slice::<Value>(&answer.body).ok()
                .and_then(|reference| reference["object"]["sha"].as_str().map(str::to_owned))
                .ok_or_else(|| GhFailure::Unreadable(format!("GitHub did not say where {base} is")))?;
            moved |= self.seen(&path, tip.clone()).unwrap_or(read_at) != tip;
        }
        Ok(moved)
    }
}

impl GhCli {
    async fn ask_changes(&self, host: &str, repository: &str) -> Result<Polled, GhFailure> {
        let path = listing(repository);
        let (answer, mut next_after) = self.conditional(host, &path).await?;
        let mut changed = false;
        if let Some(answer) = answer {
            let now = listed(&answer.body);
            if let Some(before) = self.seen(&path, now.clone()) {
                changed = before != now || self.base_moved(host, repository).await?;
            }
        }
        let read = self.reads.batches.recall(host, repository, &(), Reuse::Any);
        let followed = read.map(|read| read.running().iter().map(|head| check_runs(repository, head))
            .chain(read.pending().iter().map(|head| statuses(repository, head))).collect::<Vec<_>>()).unwrap_or_default();
        for path in followed {
            let known = self.reads.etags.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).contains_key(&path);
            let (answer, after) = self.conditional(host, &path).await?;
            changed |= known && answer.is_some();
            next_after = next_after.max(after);
        }
        if changed {
            self.changes.bump(host, repository);
        }
        Ok(Polled { changed, next_after })
    }
}

impl ReadChanges for GhCli {
    /// The repository's listing, and the check runs and commit statuses of every commit whose checks
    /// were last read as running: a finished check changes nothing else GitHub lists. A change makes
    /// what was read of the repository out of date.
    fn poll<'a>(&'a self, host: &'a str, repository: &'a str) -> Pending<'a, Polled> {
        Box::pin(counted_as(Origin::Signal, async move {
            self.waiting_out(host, repository, Asked::Changes)?;
            let polled = self.ask_changes(host, repository).await;
            self.answered(host, repository, Asked::Changes, matches!(polled, Err(GhFailure::Http(..) | GhFailure::NotFound(_))));
            polled
        }))
    }

    fn invalidate(&self, host: &str, repository: &str) {
        self.changes.bump(host, repository);
    }
}
