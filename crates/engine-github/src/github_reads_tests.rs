//! The engine suite of the component `github-reads`: what the PR watcher reads, how often, and
//! what it does while GitHub's rate limits refuse it.
use crate::domain_github::tests::{HEAD, authorized, cancelled_with_its_pr_open, command, facts, open, registered};
use crate::domain_github::{FakeObserver, ObservationFailures, Observed, PrObserver, reconcile, watched};
use alondra_engine_ports::github::ObservedMany;
use crate::domain_runtime::DomainRuntime;
use alondra_core::clock::{self, VirtualRuntime};
use alondra_domain_model::*;
use alondra_engine_ports::github::{Closed, GhFailure};
use alondra_engine_ports::github_limit::{Origin, RateLimit};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const EPOCH: i64 = 1_796_138_291_000;

/// The fake GitHub, counting each call that reads pull requests, refusing every call while a limit holds.
struct Counting {
    github: FakeObserver,
    reads: AtomicU64,
    read: Mutex<Vec<u64>>,
    limit: Mutex<Option<RateLimit>>,
}

impl Counting {
    fn new() -> Self {
        Self { github: FakeObserver::new(), reads: AtomicU64::new(0), read: Mutex::default(), limit: Mutex::default() }
    }

    fn limit_for(&self, lasts: Duration) {
        *self.limit.lock().unwrap() = Some(RateLimit { resumes: Some(clock::now_millis() + lasts.as_millis() as i64), ..RateLimit::primary("API rate limit already exceeded for user ID 1.") });
    }

    fn refusal(&self) -> Option<GhFailure> {
        self.limited().map(GhFailure::RateLimited)
    }

    fn reads(&self) -> u64 {
        self.reads.load(Ordering::Relaxed)
    }
}

impl PrObserver for Counting {
    fn observe<'a>(&'a self, host: &'a str, repository: &'a str, number: u64) -> Observed<'a> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.read.lock().unwrap().push(number);
        match self.refusal() {
            Some(refusal) => Box::pin(async move { Err(refusal) }),
            None => self.github.observe(host, repository, number),
        }
    }
    fn observe_many<'a>(&'a self, host: &'a str, repository: &'a str, numbers: &'a [u64]) -> ObservedMany<'a> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.read.lock().unwrap().extend(numbers);
        let refusal = self.refusal();
        Box::pin(async move {
            if let Some(refusal) = refusal {
                return Err(refusal);
            }
            let mut read = Vec::new();
            for &number in numbers {
                read.push((number, self.github.observe(host, repository, number).await));
            }
            Ok(read)
        })
    }
    fn limited(&self) -> Option<RateLimit> {
        self.limit.lock().unwrap().clone().filter(|limit| limit.left().is_some())
    }
    fn close<'a>(&'a self, host: &'a str, repository: &'a str, number: u64, expected: &'a ProviderPrKey, comment: &'a str) -> Closed<'a> {
        match self.refusal() {
            Some(refusal) => Box::pin(async move { Err(refusal) }),
            None => self.github.close(host, repository, number, expected, comment),
        }
    }
}

/// Registers more pull requests of task `t`, each `(repository, number)`.
fn more_prs(domain: &DomainRuntime, prs: &[(&str, u64)]) {
    for (repository, number) in prs {
        command(domain, Actor::Agent { agent_id: "a".into() }, &format!("pr-{repository}-{number}"), Command::RegisterPr {
            task_id: "t".into(), pr_id: format!("pr-{number}").into(), host: "github.com".into(), repository: (*repository).into(),
            number: *number, head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash],
        });
    }
}

fn problems(domain: &DomainRuntime) -> Vec<Interaction> {
    domain.state().unwrap().interactions.values().filter(|card| card.card.kind == CardKind::Problem && !card.withdrawn).cloned().collect()
}

// spec: github-reads.no-card/no-card-while-limited
#[test]
fn forty_minutes_of_spent_budget_open_no_card_hand_nothing_back_and_count_no_failure() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let (_fixture, domain) = open("limited-forty-minutes");
        authorized(&domain);
        more_prs(&domain, &[("owner/repo", 8), ("owner/repo", 9), ("owner/repo", 10), ("owner/repo", 11), ("owner/repo", 12), ("owner/repo", 13)]);
        let observer = Counting::new();
        for number in 7..=13 {
            observer.github.set(number, Err(GhFailure::Unreadable("must not be read".into())));
        }
        let before = domain.state().unwrap().tasks[&"t".into()].state;
        observer.limit_for(Duration::from_secs(40 * 60));
        let mut failures = ObservationFailures::default();
        for _ in 0..40 {
            reconcile(&domain, &observer, &mut failures).await.unwrap();
            clock::advance(Duration::from_secs(60)).await;
        }
        assert_eq!(problems(&domain), vec![], "no card about reading, merging or closing a pull request");
        assert_eq!(domain.state().unwrap().tasks[&"t".into()].state, before, "no delivery goes back to its node");
        assert_eq!(observer.reads(), 0, "no read while the limit holds, so none counts as failed");
        for number in 7..=13 {
            observer.github.set(number, Err(GhFailure::Exit(Some(1), "HTTP 502".into())));
        }
        for _ in 0..4 {
            reconcile(&domain, &observer, &mut failures).await.unwrap();
        }
        assert_eq!(problems(&domain), vec![], "four real failures after the limit are still under five: the limit counted none");
    });
}

// spec: github-reads.no-card/real-failures-still-count
#[tokio::test]
async fn a_pull_request_github_cannot_report_for_another_reason_still_raises_its_card() {
    let (_fixture, domain) = open("real-failures");
    registered(&domain);
    let observer = Counting::new();
    observer.github.set(7, Err(GhFailure::Exit(Some(1), "HTTP 502".into())));
    let mut failures = ObservationFailures::default();
    for _ in 0..5 {
        reconcile(&domain, &observer, &mut failures).await.unwrap();
    }
    let raised = problems(&domain);
    assert_eq!(raised.len(), 1);
    assert_eq!(raised[0].card.title.as_deref(), Some("Alondra cannot read PR owner/repo#7 on GitHub"));
}

// spec: github-reads.no-card/open-card-closes-on-a-read
#[tokio::test]
async fn a_card_raised_before_a_restart_closes_on_the_first_good_read() {
    let (_fixture, domain) = open("card-before-restart");
    registered(&domain);
    let observer = Counting::new();
    observer.github.set(7, Err(GhFailure::Exit(Some(1), "HTTP 502".into())));
    let mut before_restart = ObservationFailures::default();
    for _ in 0..5 {
        reconcile(&domain, &observer, &mut before_restart).await.unwrap();
    }
    assert_eq!(problems(&domain).len(), 1);
    drop(before_restart);
    observer.github.set(7, Ok(facts(HEAD, PrState::Open)));
    reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
    assert_eq!(problems(&domain), vec![], "the restarted daemon withdraws the card it never counted");
}

// spec: github-reads.budget/one-call-per-repository
#[tokio::test]
async fn one_round_costs_one_call_per_repository() {
    let (_fixture, domain) = open("one-call-per-repository");
    registered(&domain);
    let site: Vec<(&str, u64)> = (8..=31).map(|number| ("owner/repo", number)).collect();
    more_prs(&domain, &site);
    more_prs(&domain, &[("owner/app", 41), ("owner/app", 42), ("owner/app", 43)]);
    let observer = Counting::new();
    for number in (7..=31).chain(41..=43) {
        observer.github.set(number, Ok(alondra_engine_ports::github::PrFacts { allowed_methods: vec![MergeMethod::Squash, MergeMethod::Rebase], ..facts(HEAD, PrState::Open) }));
    }
    reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
    assert_eq!(observer.reads(), 2, "one call for owner/repo and one for owner/app");
    let state = domain.state().unwrap();
    assert_eq!(state.pull_requests.len(), 28);
    assert!(state.pull_requests.values().all(|pr| pr.allowed_methods == [MergeMethod::Squash, MergeMethod::Rebase]), "each recorded with its repository's merge methods");
}

// spec: github-reads.budget/an-hour-of-following
#[test]
fn an_hour_of_following_25_pull_requests_leaves_the_details_room_within_120_calls() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let (_fixture, domain) = open("an-hour");
        registered(&domain);
        let site: Vec<(&str, u64)> = (8..=31).map(|number| ("owner/repo", number)).collect();
        more_prs(&domain, &site);
        let observer = std::sync::Arc::new(Counting::new());
        for number in 7..=31 {
            observer.github.set(number, Ok(facts(HEAD, PrState::Open)));
        }
        let domain = std::sync::Arc::new(domain);
        let watcher = tokio::spawn(crate::domain_github::run(domain.clone(), observer.clone(), Duration::from_secs(60)));
        clock::advance(Duration::from_secs(3600) - Duration::from_millis(1)).await;
        watcher.abort();
        let watcher_calls = observer.reads();
        assert!(watcher_calls <= 60, "the PR watcher made {watcher_calls} calls in an hour");
        let details_calls = 60;
        assert!(watcher_calls + details_calls <= 120, "with the details of the apps, one call a minute for the repository");
    });
}

// spec: github-reads.budget/ended-task-not-read
#[tokio::test]
async fn a_pull_request_of_an_ended_task_is_not_read() {
    let (_fixture, domain) = open("ended-task");
    registered(&domain);
    let live = domain.state().unwrap().as_ref().clone();
    assert_eq!(watched(&live).len(), 1, "the pull request of a live task is followed");
    for ended in [TaskState::Done, TaskState::Cancelled] {
        let mut state = live.clone();
        let task = state.tasks.get_mut(&"t".into()).unwrap();
        task.state = ended;
        task.open_pr = None;
        assert_eq!(watched(&state), vec![], "a task {ended:?} that owes its pull request nothing");
    }
}

// spec: github-reads.budget/owed-close-still-read
#[tokio::test]
async fn a_pull_request_alondra_still_has_to_close_is_read_until_it_is_closed() {
    let (_fixture, domain) = open("owed-close");
    cancelled_with_its_pr_open(&domain);
    let observer = Counting::new();
    observer.github.set(7, Ok(facts(HEAD, PrState::Open)));
    let mut failures = ObservationFailures::default();
    reconcile(&domain, &observer, &mut failures).await.unwrap();
    assert!(observer.read.lock().unwrap().contains(&7), "read while the close is owed");
    assert_eq!(*observer.github.1.lock().unwrap(), vec![(7, "Cancelled in Alondra: Task".to_owned())], "and closed on GitHub");
    let reads = observer.reads();
    for _ in 0..5 {
        reconcile(&domain, &observer, &mut failures).await.unwrap();
    }
    assert_eq!(observer.reads(), reads, "never read again after its close");
}

// spec: github-reads.budget/hourly-line
#[test]
fn every_hour_the_log_says_what_github_cost() {
    let calls = [(Origin::Watcher, 60), (Origin::Merger, 2)].into();
    assert_eq!(crate::github_calls::hourly_line(&calls, 25),
        "GitHub calls in the last hour: 62 (PR watcher 60, merger 2); 25 pull requests followed, 2.5 calls per pull request");
    assert_eq!(crate::github_calls::hourly_line(&Default::default(), 0), "GitHub calls in the last hour: 0; 0 pull requests followed");
}

const BOUNDARY: &str = include_str!("../../../specs/github-reads/boundary.toml");

// spec: github-reads.boundary/depends-on-no-component
#[test]
fn github_reads_depend_on_no_other_component() {
    let listed: Vec<&str> = BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, ["[]"]);
}
