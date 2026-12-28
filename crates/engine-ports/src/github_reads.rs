// implements: github-reads
//! What the daemon already knows of each repository's pull requests, and when that stops being
//! true. Every read of GitHub is kept until something changes in its repository: a generation per
//! repository goes up when GitHub says something changed or when the daemon changed something
//! there, and a read taken under an older generation is never served again.
use crate::github::{GhFailure, Pending};
use alondra_foundation::locks::Poisonable as _;
use std::collections::BTreeMap;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long to wait before asking again when GitHub names no `X-Poll-Interval`.
pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_secs(60);

/// How a repository is told apart: GitHub ignores the case of its name.
pub fn repository_key(host: &str, repository: &str) -> (String, String) {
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

/// A place in the order things happen in the daemon, whatever the clock says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Moment(u64);

impl Moment {
    pub fn now() -> Self {
        static MOMENTS: AtomicU64 = AtomicU64::new(0);
        Self(MOMENTS.fetch_add(1, Ordering::SeqCst))
    }
}

tokio::task_local! {
    static SINCE: Moment;
}

/// Runs `work` so that it takes, of what was already read, only what was read after `moment`.
pub fn since<F: Future>(moment: Moment, work: F) -> impl Future<Output = F::Output> {
    SINCE.scope(moment, work)
}

/// Runs `work` so that it asks GitHub again, whatever was already read.
pub fn afresh<F: Future>(work: F) -> impl Future<Output = F::Output> {
    since(Moment::now(), work)
}

/// What of the reads already made may answer the work running now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reuse {
    /// Whatever was read while nothing changed in the repository.
    Any,
    /// Of that, only the reads that started after this moment.
    After(Moment),
    Nothing,
}

impl Reuse {
    /// The limit [`since`] set on the work running now, if one did.
    pub fn since() -> Option<Self> {
        SINCE.try_with(|moment| Self::After(*moment)).ok()
    }

    fn admits(self, began: Moment) -> bool {
        match self {
            Self::Any => true,
            Self::After(moment) => began > moment,
            Self::Nothing => false,
        }
    }
}

/// When a read started: under which generation of its repository, and at which moment.
#[derive(Clone, Copy, Debug)]
pub struct Began {
    generation: u64,
    moment: Moment,
}

/// What was read of the pull requests of each repository, each with when its read started.
pub struct Memo<K: Ord, V: Clone> {
    changes: Arc<Changes>,
    entries: Mutex<BTreeMap<((String, String), K), (Began, V)>>,
}

impl<K: Ord, V: Clone> Memo<K, V> {
    pub fn new(changes: Arc<Changes>) -> Self {
        Self { changes, entries: Mutex::new(BTreeMap::new()) }
    }

    /// What was read under the repository's current generation, if anything `reuse` admits.
    pub fn recall(&self, host: &str, repository: &str, key: &K, reuse: Reuse) -> Option<V> where K: Clone {
        let repository = repository_key(host, repository);
        let generation = self.changes.generation(&repository.0, &repository.1);
        let entries = self.entries.lock_or_recover("the memory of reads");
        entries.get(&(repository, key.clone())).filter(|(began, _)| began.generation == generation && reuse.admits(began.moment)).map(|(_, value)| value.clone())
    }

    /// What was last read, whatever changed in the repository since.
    pub fn latest(&self, host: &str, repository: &str, key: &K) -> Option<V> where K: Clone {
        let entries = self.entries.lock_or_recover("the memory of reads");
        entries.get(&(repository_key(host, repository), key.clone())).map(|(_, value)| value.clone())
    }

    /// Marks the start of a read, to keep its answer with.
    pub fn begin(&self, host: &str, repository: &str) -> Began {
        Began { generation: self.changes.generation(host, repository), moment: Moment::now() }
    }

    /// Keeps what the read that `began` answered, unless one that started later answered already.
    pub fn keep(&self, host: &str, repository: &str, began: Began, key: K, value: V) {
        let mut entries = self.entries.lock_or_recover("the memory of reads");
        let key = (repository_key(host, repository), key);
        if entries.get(&key).is_none_or(|(kept, _)| kept.moment <= began.moment) {
            entries.insert(key, (began, value));
        }
    }

    /// What was read, or `read` when `reuse` admits nothing current. Only a read that worked is kept.
    pub async fn get_or_read<F>(&self, host: &str, repository: &str, key: K, reuse: Reuse, read: F) -> Result<V, GhFailure>
    where
        K: Clone,
        F: Future<Output = Result<V, GhFailure>>,
    {
        if let Some(known) = self.recall(host, repository, &key, reuse) {
            return Ok(known);
        }
        let began = self.begin(host, repository);
        let value = read.await?;
        self.keep(host, repository, began, key, value.clone());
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
        memo.get_or_read("github.com", "Owner/Site", 7, Reuse::Any, read()).await.unwrap();
        memo.get_or_read("github.com", "owner/site", 7, Reuse::Any, read()).await.unwrap();
        assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 1);
        changes.bump("github.com", "owner/site");
        memo.get_or_read("github.com", "owner/site", 7, Reuse::Any, read()).await.unwrap();
        assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_failed_read_is_not_kept() {
        let memo: Memo<u64, String> = Memo::new(Arc::new(Changes::default()));
        assert!(memo.get_or_read("github.com", "owner/site", 7, Reuse::Any, async { Err(GhFailure::Unreadable("down".into())) }).await.is_err());
        assert_eq!(memo.get_or_read("github.com", "owner/site", 7, Reuse::Any, async { Ok("up".to_owned()) }).await.unwrap(), "up");
    }

    #[tokio::test]
    async fn a_read_that_started_before_a_change_is_never_served_after_it() {
        let changes = Arc::new(Changes::default());
        let memo: Memo<u64, String> = Memo::new(changes.clone());
        let slow = async { changes.bump("github.com", "owner/site"); Ok::<_, GhFailure>("old".to_owned()) };
        memo.get_or_read("github.com", "owner/site", 7, Reuse::Any, slow).await.unwrap();
        assert_eq!(memo.recall("github.com", "owner/site", &7, Reuse::Any), None);
    }

    #[tokio::test]
    async fn work_since_a_moment_takes_only_what_was_read_after_it() {
        let memo: Memo<u64, String> = Memo::new(Arc::new(Changes::default()));
        let read = |answer: &str| { let answer = answer.to_owned(); async { Ok::<_, GhFailure>(answer) } };
        let recalled = || memo.recall("github.com", "owner/site", &7, Reuse::since().unwrap_or(Reuse::Any));
        memo.get_or_read("github.com", "owner/site", 7, Reuse::Any, read("before")).await.unwrap();
        let moment = Moment::now();
        assert_eq!(since(moment, async { recalled() }).await, None);
        assert_eq!(recalled().as_deref(), Some("before"));
        memo.get_or_read("github.com", "owner/site", 7, Reuse::After(moment), read("after")).await.unwrap();
        assert_eq!(since(moment, async { recalled() }).await.as_deref(), Some("after"));
        assert_eq!(since(moment, afresh(async { recalled() })).await, None);
    }

    #[tokio::test]
    async fn a_read_that_started_before_the_moment_and_ended_after_it_is_not_admitted() {
        let memo: Memo<u64, String> = Memo::new(Arc::new(Changes::default()));
        let began = memo.begin("github.com", "owner/site");
        let moment = Moment::now();
        memo.keep("github.com", "owner/site", began, 7, "slow".to_owned());
        assert_eq!(memo.recall("github.com", "owner/site", &7, Reuse::After(moment)), None);
    }

    #[test]
    fn a_read_that_started_earlier_never_replaces_the_answer_of_a_later_one() {
        let memo: Memo<u64, String> = Memo::new(Arc::new(Changes::default()));
        let (earlier, later) = (memo.begin("github.com", "owner/site"), memo.begin("github.com", "owner/site"));
        memo.keep("github.com", "owner/site", later, 7, "computing".to_owned());
        memo.keep("github.com", "owner/site", earlier, 7, "clean".to_owned());
        assert_eq!(memo.recall("github.com", "owner/site", &7, Reuse::Any).as_deref(), Some("computing"));
    }
}
