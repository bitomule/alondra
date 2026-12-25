// implements: github-reads
//! What the daemon already knows of each repository's pull requests, and when that stops being
//! true. Every read of GitHub is kept until something changes in its repository: a generation per
//! repository goes up when GitHub says something changed or when the daemon changed something
//! there, and a read taken under an older generation is never served again.
use crate::github::{GhFailure, Pending};
use alondra_foundation::locks::Poisonable as _;
use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long to wait before asking again when GitHub names no `X-Poll-Interval`.
pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_secs(60);

fn repository_key(host: &str, repository: &str) -> (String, String) {
    (alondra_domain_model::normalize_pr_host(host), repository.to_ascii_lowercase())
}

/// The generation of each repository: it goes up when what was read of it may be out of date.
#[derive(Default)]
pub struct Changes(Mutex<BTreeMap<(String, String), u64>>);

impl Changes {
    pub fn generation(&self, host: &str, repository: &str) -> u64 {
        self.0.lock_or_recover("the generations of repositories").get(&repository_key(host, repository)).copied().unwrap_or_default()
    }

    /// Something changed in `repository`: what was read of it before is out of date.
    pub fn bump(&self, host: &str, repository: &str) {
        *self.0.lock_or_recover("the generations of repositories").entry(repository_key(host, repository)).or_default() += 1;
    }
}

/// What was read of the pull requests of each repository, each under the generation it was read in.
pub struct Memo<K: Ord, V: Clone> {
    changes: Arc<Changes>,
    entries: Mutex<BTreeMap<((String, String), K), (u64, V)>>,
}

impl<K: Ord, V: Clone> Memo<K, V> {
    pub fn new(changes: Arc<Changes>) -> Self {
        Self { changes, entries: Mutex::new(BTreeMap::new()) }
    }

    /// What was read under the repository's current generation, if anything.
    pub fn recall(&self, host: &str, repository: &str, key: &K) -> Option<V> where K: Clone {
        let repository = repository_key(host, repository);
        let generation = self.changes.generation(&repository.0, &repository.1);
        let entries = self.entries.lock_or_recover("the memory of reads");
        entries.get(&(repository, key.clone())).filter(|(read_in, _)| *read_in == generation).map(|(_, value)| value.clone())
    }

    /// What was last read, whatever changed in the repository since.
    pub fn latest(&self, host: &str, repository: &str, key: &K) -> Option<V> where K: Clone {
        let entries = self.entries.lock_or_recover("the memory of reads");
        entries.get(&(repository_key(host, repository), key.clone())).map(|(_, value)| value.clone())
    }

    /// Keeps what a read answered, under the generation it started in.
    pub fn keep(&self, host: &str, repository: &str, generation: u64, key: K, value: V) {
        self.entries.lock_or_recover("the memory of reads").insert((repository_key(host, repository), key), (generation, value));
    }

    /// The repository's generation, to take before a read starts.
    pub fn generation(&self, host: &str, repository: &str) -> u64 {
        self.changes.generation(host, repository)
    }

    /// What was read, or `read` when nothing current was. Only a read that worked is kept.
    pub async fn get_or_read<F>(&self, host: &str, repository: &str, key: K, read: F) -> Result<V, GhFailure>
    where
        K: Clone,
        F: Future<Output = Result<V, GhFailure>>,
    {
        if let Some(known) = self.recall(host, repository, &key) {
            return Ok(known);
        }
        let generation = self.generation(host, repository);
        let value = read.await?;
        self.keep(host, repository, generation, key, value.clone());
        Ok(value)
    }
}

/// What asking GitHub whether a repository's pull requests changed answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Polled {
    pub changed: bool,
    /// No sooner than this after the answer may GitHub be asked again: its `X-Poll-Interval`.
    pub next_after: Duration,
}

/// How the daemon learns from GitHub that a repository's pull requests changed without reading
/// them: a conditional request that GitHub answers 304 when nothing moved, which costs no limit.
pub trait ReadChanges: Send + Sync + 'static {
    /// Asks GitHub whether anything changed in `repository` since the last answer; a change makes
    /// what was read of it out of date.
    fn poll<'a>(&'a self, host: &'a str, repository: &'a str) -> Pending<'a, Polled>;

    /// What was read of `repository` is out of date, whatever GitHub said.
    fn invalidate(&self, host: &str, repository: &str);
}

impl<T: ReadChanges> ReadChanges for Arc<T> {
    fn poll<'a>(&'a self, host: &'a str, repository: &'a str) -> Pending<'a, Polled> { (**self).poll(host, repository) }
    fn invalidate(&self, host: &str, repository: &str) { (**self).invalidate(host, repository) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_read_is_kept_until_its_repository_changes() {
        let changes = Arc::new(Changes::default());
        let memo: Memo<u64, String> = Memo::new(changes.clone());
        let reads = std::sync::atomic::AtomicUsize::new(0);
        let read = || async { reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst); Ok::<_, GhFailure>("first".to_owned()) };
        memo.get_or_read("github.com", "Owner/Site", 7, read()).await.unwrap();
        memo.get_or_read("github.com", "owner/site", 7, read()).await.unwrap();
        assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 1);
        changes.bump("github.com", "owner/site");
        memo.get_or_read("github.com", "owner/site", 7, read()).await.unwrap();
        assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_failed_read_is_not_kept() {
        let memo: Memo<u64, String> = Memo::new(Arc::new(Changes::default()));
        assert!(memo.get_or_read("github.com", "owner/site", 7, async { Err(GhFailure::Unreadable("down".into())) }).await.is_err());
        assert_eq!(memo.get_or_read("github.com", "owner/site", 7, async { Ok("up".to_owned()) }).await.unwrap(), "up");
    }

    #[tokio::test]
    async fn a_read_that_started_before_a_change_is_never_served_after_it() {
        let changes = Arc::new(Changes::default());
        let memo: Memo<u64, String> = Memo::new(changes.clone());
        let slow = async { changes.bump("github.com", "owner/site"); Ok::<_, GhFailure>("old".to_owned()) };
        memo.get_or_read("github.com", "owner/site", 7, slow).await.unwrap();
        assert_eq!(memo.recall("github.com", "owner/site", &7), None);
    }
}
