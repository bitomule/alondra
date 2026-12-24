// implements: github-reads
//! Asking GitHub whether a repository's pull requests changed, without reading them: conditional
//! requests carry the ETag GitHub gave last time, and an answer 304 costs no rate limit
//! (docs.github.com, "Best practices for using the REST API").
use crate::cli::GhCli;
use alondra_engine_ports::github::{GhFailure, Pending};
use alondra_engine_ports::github_limit::{Origin, counted_as};
use alondra_engine_ports::github_reads::{DEFAULT_POLL_INTERVAL, Polled, ReadChanges};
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

impl GhCli {
    /// One conditional request: whether `path` answers anything but what the last answer was.
    async fn conditional(&self, host: &str, path: &str) -> Result<Polled, GhFailure> {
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
            return Ok(Polled { changed: false, next_after });
        }
        if !answer.success() {
            return Err(answer.failure());
        }
        let etag = answer.headers.get("etag").cloned();
        let changed = known.is_some() && known != etag;
        let mut etags = self.reads.etags.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match etag {
            Some(etag) => etags.insert(path.to_owned(), etag),
            None => etags.remove(path),
        };
        Ok(Polled { changed, next_after })
    }
}

impl ReadChanges for GhCli {
    /// The repository's listing, and the check runs of every commit whose checks were last read
    /// as running: a finished check changes nothing else GitHub lists. A change makes what was
    /// read of the repository out of date.
    fn poll<'a>(&'a self, host: &'a str, repository: &'a str) -> Pending<'a, Polled> {
        Box::pin(counted_as(Origin::Signal, async move {
            let mut polled = self.conditional(host, &listing(repository)).await?;
            let running = self.reads.batches.recall(host, repository, &()).map(|read| read.running()).unwrap_or_default();
            for head in running {
                let runs = self.conditional(host, &check_runs(repository, &head)).await?;
                polled = Polled { changed: polled.changed || runs.changed, next_after: polled.next_after.max(runs.next_after) };
            }
            if polled.changed {
                self.changes.bump(host, repository);
            }
            Ok(polled)
        }))
    }

    fn invalidate(&self, host: &str, repository: &str) {
        self.changes.bump(host, repository);
    }
}
