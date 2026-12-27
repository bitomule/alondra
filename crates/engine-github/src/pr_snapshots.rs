// implements: github-reads
//! Learning from GitHub that a repository's pull requests changed, without reading them. Each
//! followed repository is asked whether anything changed, as often as GitHub says it may be asked;
//! a change makes what the daemon read of the repository out of date, and the next part of the
//! daemon that needs a pull request reads it again, all of them together in one call. While GitHub
//! refuses calls nothing is asked, and every repository is read again when it lets them through.
use alondra_core::clock;
use alondra_domain_model::DomainState;
use alondra_engine_ports::Runtime;
use alondra_engine_ports::github::{GhFailure, PrObserver, followed};
use alondra_engine_ports::github_reads::{DEFAULT_POLL_INTERVAL, ReadChanges};
use std::collections::BTreeSet;
use std::sync::Arc;

/// `(host, repository)` of every pull request the daemon follows.
fn repositories(state: &DomainState) -> BTreeSet<(String, String)> {
    followed(state).into_iter().map(|pr| (pr.host, pr.repository)).collect()
}

/// Asks GitHub about each followed repository until the daemon stops.
pub async fn run(domain: Arc<dyn Runtime>, changes: Arc<dyn ReadChanges>, observer: Arc<dyn PrObserver>) {
    let mut moved = domain.subscribe();
    loop {
        let asked = repositories(&domain.state());
        if asked.is_empty() {
            if moved.changed().await.is_err() {
                return;
            }
            continue;
        }
        if let Some(left) = observer.limited().and_then(|limit| limit.left()) {
            clock::sleep(left).await;
            for (host, repository) in &asked {
                changes.invalidate(host, repository);
            }
            continue;
        }
        let mut wait = DEFAULT_POLL_INTERVAL;
        for (host, repository) in &asked {
            match changes.poll(host, repository).await {
                Ok(polled) => wait = wait.max(polled.next_after),
                Err(GhFailure::RateLimited(_)) => break,
                Err(error) => log!("could not ask GitHub whether {repository} changed: {error}"),
            }
        }
        let ready = clock::sleep(wait);
        tokio::pin!(ready);
        loop {
            tokio::select! {
                () = &mut ready => break,
                moved = moved.changed() => {
                    if moved.is_err() {
                        return;
                    }
                    if !repositories(&domain.state()).is_subset(&asked) {
                        break;
                    }
                }
            }
        }
    }
}
