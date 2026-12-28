//! The engine suite of the component `github-reads`: what the PR watcher reads, how often, and
//! what it does while GitHub's rate limits refuse it.
use crate::domain_github::tests::{HEAD, authorized, cancelled_with_its_pr_open, command, facts, open, registered, verified};
use crate::domain_github::{FakeObserver, ObservationFailures, Observed, PrObserver, reconcile, run};
use crate::domain_merges::{FakeGithub, Merger};
use crate::domain_runtime::DomainRuntime;
use alondra_core::clock::{self, VirtualRuntime};
use alondra_domain_model::*;
use alondra_engine_ports::github::{Checks, Closed, GhFailure, ObservedMany, Pending, PrFacts, PrMerger, Status, ViaGh};
use alondra_engine_ports::github_limit::{Budget, GithubCalls, Origin, RateLimit, counted_as};
use alondra_engine_ports::github::MergeState;
use alondra_engine_ports::github_reads::{Changes, Memo, Reuse};
use alondra_github_gh::GhCli;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Tue, 01 Dec 2026 15:18:11 GMT.
const EPOCH: i64 = 1_796_138_291_000;
const PRIMARY: &str = "API rate limit already exceeded for user ID 1.";

/// The call GitHub refuses first, which starts its limit.
#[derive(Clone, Copy, PartialEq)]
enum Trip {
    AnyCall,
    Merge,
}

/// The fake GitHub, counting each call that reads pull requests and refusing every call while a
/// limit holds. A limit starts when GitHub refuses a call, as it does on the Mac.
struct Counting {
    github: FakeObserver,
    merger: FakeGithub,
    reads: AtomicU64,
    read: Mutex<Vec<u64>>,
    refused: Mutex<Vec<&'static str>>,
    limit: Mutex<Option<RateLimit>>,
    trip: Mutex<Option<(Trip, Duration)>>,
    verdict_reads: Mutex<Vec<Vec<u64>>>,
    origins: Mutex<BTreeMap<&'static str, BTreeSet<Origin>>>,
    /// With `cached`, a repository is read once until it changes, as the Mac's `gh` reads it, and
    /// `grouped` says when each read reached GitHub.
    cached: std::sync::atomic::AtomicBool,
    changes: Arc<Changes>,
    memo: Memo<(), ()>,
    grouped: Mutex<Vec<clock::Instant>>,
}

impl Counting {
    fn new() -> Self {
        let changes = Arc::new(Changes::default());
        Self { github: FakeObserver::new(), merger: FakeGithub::new(), reads: AtomicU64::new(0), read: Mutex::default(),
            refused: Mutex::default(), limit: Mutex::default(), trip: Mutex::default(), verdict_reads: Mutex::default(),
            origins: Mutex::default(), cached: Default::default(), changes: changes.clone(), memo: Memo::new(changes), grouped: Mutex::default() }
    }

    /// The next `call` GitHub gets is refused for its primary limit, which lasts `lasts` from then.
    fn trip(&self, call: Trip, lasts: Duration) {
        *self.trip.lock().unwrap() = Some((call, lasts));
    }

    fn refusal(&self, call: &'static str) -> Option<GhFailure> {
        self.origins.lock().unwrap().entry(call).or_default().insert(alondra_engine_ports::github_limit::current_origin());
        let mut trip = self.trip.lock().unwrap();
        if let Some((first, lasts)) = *trip && (first == Trip::AnyCall || call == "merge") {
            *trip = None;
            *self.limit.lock().unwrap() = Some(RateLimit { resumes: Some(clock::now_millis() + lasts.as_millis() as i64), ..RateLimit::primary(PRIMARY) });
        }
        drop(trip);
        let refusal = self.limited().map(GhFailure::RateLimited);
        if refusal.is_some() {
            self.refused.lock().unwrap().push(call);
        }
        refusal
    }

    fn gate<'a, T: Send + 'a>(&'a self, call: &'static str, answer: impl FnOnce() -> Pending<'a, T>) -> Pending<'a, T> {
        match self.refusal(call) {
            Some(refusal) => Box::pin(async move { Err(refusal) }),
            None => answer(),
        }
    }

    fn group(&self, repository: &str) {
        if !self.cached.load(Ordering::Relaxed) {
            return;
        }
        if self.memo.recall("github.com", repository, &(), Reuse::since().unwrap_or(Reuse::Any)).is_none() {
            let began = self.memo.begin("github.com", repository);
            self.memo.keep("github.com", repository, began, (), ());
            self.grouped.lock().unwrap().push(clock::instant());
        }
    }

    /// Something changed in `repository`, as a merge there does.
    fn changed(&self, repository: &str) {
        self.changes.bump("github.com", repository);
    }

    /// GitHub has not yet said whether PR `number` can merge.
    fn computing(&self, number: u64) {
        self.answers(number, MergeVerdict::Unknown, MergeState::Computing);
    }

    fn answers(&self, number: u64, verdict: MergeVerdict, state: MergeState) {
        self.merger.verdicts.lock().unwrap().insert(number, Ok(verdict));
        if let Some(Ok(status)) = self.merger.statuses.lock().unwrap().get_mut(&number) {
            status.merge_state = state;
        }
    }

    fn can_now_merge(&self, number: u64) {
        self.answers(number, MergeVerdict::mergeable(), MergeState::Clean);
    }

    fn asked(&self) -> usize {
        self.grouped.lock().unwrap().len()
    }

    /// The seconds between each grouped read and the one before it.
    fn gaps(&self) -> Vec<u64> {
        self.grouped.lock().unwrap().windows(2).map(|pair| pair[1].duration_since(pair[0]).as_secs()).collect()
    }

    fn reads(&self) -> u64 {
        self.reads.load(Ordering::Relaxed)
    }
}

impl PrObserver for Counting {
    fn observe<'a>(&'a self, host: &'a str, repository: &'a str, number: u64) -> Observed<'a> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.read.lock().unwrap().push(number);
        self.gate("read", || self.github.observe(host, repository, number))
    }
    fn observe_many<'a>(&'a self, host: &'a str, repository: &'a str, numbers: &'a [u64]) -> ObservedMany<'a> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.read.lock().unwrap().extend(numbers);
        let refusal = self.refusal("read");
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
        self.gate("close", || self.github.close(host, repository, number, expected, comment))
    }
}

impl PrMerger for Counting {
    fn status<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, Status> {
        let answer = self.gate("status", || self.merger.status(pr));
        Box::pin(async move {
            self.group(&pr.repository);
            answer.await
        })
    }
    fn changes(&self, pr: &PullRequest) -> u64 { self.changes.generation("github.com", &pr.repository) }
    fn default_branch<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, String> { self.gate("default branch", || self.merger.default_branch(pr)) }
    fn retarget<'a>(&'a self, pr: &'a PullRequest, expected: &'a ProviderPrKey, base: &'a str) -> Pending<'a, ()> {
        self.gate("retarget", || self.merger.retarget(pr, expected, base))
    }
    fn merge<'a>(&'a self, pr: &'a PullRequest, expected: &'a ProviderPrKey, head: &'a str, method: MergeMethod) -> Pending<'a, ()> {
        self.gate("merge", || self.merger.merge(pr, expected, head, method))
    }
    fn merge_bypassing<'a>(&'a self, pr: &'a PullRequest, expected: &'a ProviderPrKey, head: &'a str, method: MergeMethod) -> Pending<'a, ()> {
        self.gate("merge", || self.merger.merge_bypassing(pr, expected, head, method))
    }
    fn in_queue<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, bool> { self.gate("queue", || self.merger.in_queue(pr)) }
    fn is_draft<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, bool> { self.gate("draft", || self.merger.is_draft(pr)) }
    fn ready<'a>(&'a self, pr: &'a PullRequest, expected: &'a ProviderPrKey) -> Pending<'a, ()> { self.gate("ready", || self.merger.ready(pr, expected)) }
    fn required_checks<'a>(&'a self, pr: &'a PullRequest, base: &'a str) -> Pending<'a, Vec<String>> {
        self.gate("required checks", || self.merger.required_checks(pr, base))
    }
    fn bypassable_checks<'a>(&'a self, pr: &'a PullRequest, base: &'a str) -> Pending<'a, Vec<String>> {
        self.gate("bypassable checks", || self.merger.bypassable_checks(pr, base))
    }
    fn can_merge<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, bool> { self.gate("access", || self.merger.can_merge(pr)) }
    fn verdict<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, MergeVerdict> { self.gate("verdict", || self.merger.verdict(pr)) }
    /// One call for the pull requests of a repository, as the Mac's `gh` reads them.
    fn verdicts<'a>(&'a self, prs: &'a [PullRequest]) -> Pending<'a, Vec<Result<MergeVerdict, GhFailure>>> {
        self.verdict_reads.lock().unwrap().push(prs.iter().map(|pr| pr.number).collect());
        let refusal = self.refusal("verdicts");
        Box::pin(async move {
            if let Some(refusal) = refusal {
                return Err(refusal);
            }
            self.group(&prs[0].repository);
            let mut verdicts = Vec::new();
            for pr in prs {
                verdicts.push(self.merger.verdict(pr).await);
            }
            Ok(verdicts)
        })
    }
}

/// `gh` pull requests and details for the apps, each call counted: a repository's pull requests
/// read together cost one call, as the Mac's `gh` reads them.
#[derive(Default)]
struct CountingViews(AtomicU64);

impl alondra_engine_ports::github::Gh for CountingViews {
    fn view<'a>(&'a self, _: &'a str) -> alondra_engine_ports::github::Read<'a, Option<Value>> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Some(json!({})) })
    }
    fn view_many<'a>(&'a self, _: &'a str, _: &'a str, numbers: &'a [u64]) -> alondra_engine_ports::github::Read<'a, Vec<(u64, Option<Value>)>> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Box::pin(async move { numbers.iter().map(|number| (*number, Some(json!({})))).collect() })
    }
}

/// A `gh` in `directory` that logs every call to `calls`, prints `answer` for `gh api` and fails
/// any other command printing `stderr`, or succeeds when `stderr` is empty.
fn scripted_gh(directory: &Path, answer: &str, stderr: &str) -> PathBuf {
    std::fs::create_dir_all(directory).unwrap();
    std::fs::write(directory.join("answer"), answer).unwrap();
    std::fs::write(directory.join("stderr"), stderr).unwrap();
    let file = |name: &str| directory.join(name).display().to_string();
    let other = if stderr.is_empty() { "exit 0".to_owned() } else { format!("cat {} >&2; exit 1", file("stderr")) };
    let program = directory.join("gh");
    std::fs::write(&program, format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\ncase \"$1\" in api) cat {};; *) {other};; esac\n",
        file("calls"), file("answer"))).unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    program
}

fn calls_of(directory: &Path, command: &str) -> usize {
    std::fs::read_to_string(directory.join("calls")).unwrap_or_default().lines().filter(|call| call.starts_with(command)).count()
}

fn pr_id(number: u64) -> PrId {
    if number == 7 { "pr".into() } else { format!("pr-{number}").into() }
}

/// PR `number` confirmed as the fake GitHub's pull request of that number, at `repository`.
fn verified_at(domain: &DomainRuntime, repository: &str, number: u64) {
    let read = crate::domain_github::fake_identity(repository, number);
    command(domain, Actor::System, &format!("verify-{number}"), Command::ObservePrAddress {
        pr_id: pr_id(number), read: PrRead::Address { repository: repository.into() }, read_started_at: crate::pr_identity::read_start(),
        verdict: PrAddressVerdict::Confirmed { key: read.key, locator: read.locator, current_repository: read.repository, branch: None },
    });
}

/// Registers more pull requests of task `t`, each `(repository, number)`.
fn more_prs(domain: &DomainRuntime, prs: &[(&str, u64)]) {
    prs_of(domain, "t", "a", prs);
}

fn prs_of(domain: &DomainRuntime, task: &str, agent: &str, prs: &[(&str, u64)]) {
    for (repository, number) in prs {
        command(domain, Actor::Agent { agent_id: agent.into() }, &format!("pr-{repository}-{number}"), Command::RegisterPr {
            task_id: task.into(), pr_id: format!("pr-{number}").into(), host: "github.com".into(), repository: (*repository).into(),
            number: *number, head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
        });
    }
}

/// A live task `task` of its own request, worked on by the node `agent`.
fn live_task(domain: &DomainRuntime, task: &str, agent: &str) {
    command(domain, Actor::System, &format!("agent-{agent}"), Command::RegisterAgent { agent_id: agent.into(), name: agent.to_uppercase(), at: 0 });
    command(domain, Actor::User { user_id: "u".into() }, &format!("request-{task}"), Command::CreateRequest {
        request_id: format!("request-{task}").into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false });
    command(domain, Actor::Orchestrator { generation: 0 }, &format!("task-{task}"), Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: task.into(), request_id: format!("request-{task}").into(), title: "Task".into(), agent_id: Some(agent.into()),
        review_prs: true, dependencies: Default::default(), stack: None, launch: Some(LaunchPlan::new("node", "/tmp")),
    });
}

/// Lets every task the virtual clock woke run before the test looks.
async fn settle() {
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
}

/// Moves the virtual clock through `duration` a second at a time, so each timer inside it fires
/// on its own second and every loop runs as it would in that time.
async fn pass(duration: Duration) {
    let mut left = duration;
    while !left.is_zero() {
        let step = left.min(Duration::from_secs(1));
        clock::advance(step).await;
        settle().await;
        left -= step;
    }
}

fn problems(domain: &DomainRuntime) -> Vec<Interaction> {
    domain.state().unwrap().interactions.values().filter(|card| card.card.kind == CardKind::Problem && !card.withdrawn).cloned().collect()
}

fn feedback(domain: &DomainRuntime) -> Vec<String> {
    match &domain.state().unwrap().interactions[&InteractionId::from("d")].payload {
        InteractionPayload::Delivery { feedback, .. } => feedback.iter().map(|feedback| feedback.body.clone()).collect(),
        _ => vec![],
    }
}

// spec: github-reads/no-card/no-card-while-limited [unit]
#[test]
fn forty_minutes_of_spent_budget_open_no_card_hand_nothing_back_and_count_no_failure() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let (_fixture, domain) = open("limited-forty-minutes");
        authorized(&domain);
        live_task(&domain, "u", "b");
        prs_of(&domain, "u", "b", &[("owner/repo", 8), ("owner/repo", 9), ("owner/repo", 10), ("owner/repo", 11), ("owner/repo", 12), ("owner/repo", 13)]);
        let github = Counting::new();
        for number in 7..=13 {
            github.github.set(number, Ok(facts(HEAD, PrState::Open)));
        }
        github.merger.open(7, HEAD, Checks::Passed);
        github.trip(Trip::AnyCall, Duration::from_secs(40 * 60));
        let before = domain.state().unwrap().tasks[&"t".into()].state;
        let (mut failures, mut merger) = (ObservationFailures::default(), Merger::default());
        for _ in 0..40 {
            reconcile(&domain, &github, &mut failures).await.unwrap();
            merger.merge_due(&domain, &github).await.unwrap();
            clock::advance(Duration::from_secs(60)).await;
        }
        let refused = github.refused.lock().unwrap().clone();
        assert!(refused.contains(&"read") && refused.contains(&"status"), "GitHub refused the PR watcher and the merger: {refused:?}");
        assert_eq!(problems(&domain), vec![], "no card about reading, merging or closing a pull request");
        assert_eq!((domain.state().unwrap().tasks[&"t".into()].state, feedback(&domain)), (before, vec![]), "no delivery goes back to its node");
        for number in 7..=13 {
            assert_eq!(failures.counted(&pr_id(number)), (0, 0), "no failed read or close of #{number}");
        }
        assert_eq!(merger.spent(&pr_id(7)), (0, 0), "nor a failed merge or read of the presented one");
        assert!(github.merger.merged.lock().unwrap().is_empty());
    });
}

// spec: github-reads/no-card/merge-after-the-reset [unit]
#[test]
fn a_merge_refused_for_the_limit_spends_none_of_its_tries_and_merges_after_the_reset() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let (_fixture, domain) = open("merge-after-the-reset");
        authorized(&domain);
        let github = Counting::new();
        github.merger.open(7, HEAD, Checks::Passed);
        github.trip(Trip::Merge, Duration::from_secs(40 * 60));
        let mut merger = Merger::default();
        for _ in 0..40 {
            merger.merge_due(&domain, &github).await.unwrap();
            assert_eq!(merger.spent(&pr_id(7)), (0, 0), "the limit spends none of the merge's tries");
            clock::advance(Duration::from_secs(60)).await;
        }
        assert_eq!(github.refused.lock().unwrap().first(), Some(&"merge"), "the merge itself was the call GitHub refused");
        assert!(github.merger.merged.lock().unwrap().is_empty(), "nothing merges while GitHub refuses");
        merger.merge_due(&domain, &github).await.unwrap();
        assert_eq!(*github.merger.merged.lock().unwrap(), vec![(7, HEAD.to_owned(), MergeMethod::Squash)]);
        assert_eq!(domain.state().unwrap().pull_requests[&pr_id(7)].state, PrState::Merged, "merged into its base");
        assert_eq!((merger.spent(&pr_id(7)), feedback(&domain)), ((0, 0), vec![]));
    });
}

// spec: github-reads/no-card/real-failures-still-count [unit]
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

// spec: github-reads/no-card/open-card-closes-on-a-read [unit]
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

// spec: github-reads/budget/one-call-per-repository [unit]
#[tokio::test]
async fn one_round_costs_one_call_per_repository_and_records_each_pull_request_as_github_reported_it() {
    let (_fixture, domain) = open("one-call-per-repository");
    registered(&domain);
    let site: Vec<(&str, u64)> = (8..=31).map(|number| ("owner/repo", number)).collect();
    more_prs(&domain, &site);
    let app = [("owner/app", 41), ("owner/app", 42), ("owner/app", 43)];
    more_prs(&domain, &app);
    for (repository, number) in site.iter().chain(&app).copied().chain([("owner/repo", 7)]) {
        verified_at(&domain, repository, number);
    }
    let methods = |number: u64| if number > 40 { vec![MergeMethod::Merge] } else { vec![MergeMethod::Squash, MergeMethod::Rebase] };
    let observer = Counting::new();
    for number in (7..=31).chain(41..=43) {
        observer.github.set(number, Ok(PrFacts { allowed_methods: methods(number), ..facts(&format!("{number:040x}"), PrState::Open) }));
    }
    reconcile(&domain, &observer, &mut ObservationFailures::default()).await.unwrap();
    assert_eq!(observer.reads(), 2, "one call for owner/repo and one for owner/app");
    let state = domain.state().unwrap();
    assert_eq!(state.pull_requests.len(), 28);
    for number in (7..=31).chain(41..=43) {
        let pr = &state.pull_requests[&pr_id(number)];
        assert_eq!((pr.head.clone(), pr.state, pr.allowed_methods.clone()), (format!("{number:040x}"), PrState::Open, methods(number)),
            "#{number} recorded as GitHub reported it, with its repository's merge methods");
    }
}

// spec: github-reads/budget/an-hour-of-following [unit]
#[test]
fn an_hour_of_following_25_pull_requests_with_the_apps_showing_their_details_stays_within_120_calls() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let (_fixture, domain) = open("an-hour");
        registered(&domain);
        let site: Vec<(&str, u64)> = (8..=31).map(|number| ("owner/repo", number)).collect();
        more_prs(&domain, &site);
        let observer = Arc::new(Counting::new());
        for number in 7..=31 {
            observer.github.set(number, Ok(facts(HEAD, PrState::Open)));
        }
        let domain = Arc::new(domain);
        let watcher = tokio::spawn(run(domain.clone(), observer.clone(), alondra_engine_ports::github::PR_POLL));
        let views = Arc::new(CountingViews::default());
        let details = tokio::spawn({
            let (domain, source) = (domain.clone(), ViaGh(views.clone()));
            async move {
                loop {
                    alondra_engine_ports::github::refresh_details(&domain.state().unwrap(), &source, |_| (), |_, (), _| ()).await;
                    clock::sleep(alondra_engine_ports::github::DETAILS_INTERVAL).await;
                }
            }
        });
        settle().await;
        pass(Duration::from_secs(3600) - Duration::from_millis(1)).await;
        watcher.abort();
        details.abort();
        let (watcher_calls, details_calls) = (observer.reads(), views.0.load(Ordering::Relaxed));
        assert!(details_calls > 0 && details_calls <= 60, "the details of the apps made {details_calls} calls in an hour");
        assert!(watcher_calls + details_calls <= 120, "the PR watcher made {watcher_calls} calls and the details {details_calls}");
    });
}

fn note_opened(domain: &DomainRuntime, number: u64) {
    command(domain, Actor::System, &format!("opened-{number}"), Command::NotePrOpened {
        task_id: "t".into(), host: "github.com".into(), repository: "owner/site".into(), number,
    });
}

/// Task `t`, which a node saw open PR #6 of owner/site, ended as `ended` through the domain.
async fn ended(domain: &DomainRuntime, github: &Counting, ended: TaskState) {
    match ended {
        TaskState::Done => {
            authorized(domain);
            note_opened(domain, 6);
            github.github.set(7, Ok(facts(HEAD, PrState::Merged)));
            reconcile(domain, github, &mut ObservationFailures::default()).await.unwrap();
        }
        _ => {
            registered(domain);
            note_opened(domain, 6);
            command(domain, Actor::User { user_id: "u".into() }, "cancel", Command::CancelTask { task_id: "t".into(), reason: None });
            github.github.set(7, Ok(facts(HEAD, PrState::Open)));
            reconcile(domain, github, &mut ObservationFailures::default()).await.unwrap();
            assert_eq!(*github.github.1.lock().unwrap(), vec![(7, "Cancelled in Alondra: Task".to_owned())], "Alondra closed the PR it owed a close");
            command(domain, Actor::System, "reopened", Command::ObservePrState { pr_id: "pr".into(),
                head: HEAD.into(), base: "main".into(), state: PrState::Open, merged_head: None });
        }
    }
    command(domain, Actor::System, "node-end", Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: None });
}
// spec: github-reads/budget/ended-task-not-read [unit]
#[test]
fn a_pull_request_of_an_ended_task_is_not_read_for_an_hour() {
    for end in [TaskState::Done, TaskState::Cancelled] {
        VirtualRuntime::new(EPOCH).unwrap().block_on(async {
            let (_fixture, domain) = open("ended-task");
            let github = Arc::new(Counting::new());
            ended(&domain, &github, end).await;
            let task = domain.state().unwrap().tasks[&"t".into()].clone();
            assert_eq!((task.state, task.open_pr), (end, None), "the task ended owing its pull requests nothing");
            if end == TaskState::Cancelled {
                assert_eq!(domain.state().unwrap().pull_requests[&"pr".into()].state, PrState::Open, "its registered PR was reopened on GitHub");
            }
            github.github.set(6, Ok(PrFacts { allowed_methods: vec![MergeMethod::Squash], ..facts(HEAD, PrState::Open) }));
            github.github.set(7, Ok(facts(HEAD, PrState::Open)));
            github.read.lock().unwrap().clear();
            let watcher = tokio::spawn(run(Arc::new(domain), github.clone(), Duration::from_secs(60)));
            settle().await;
            pass(Duration::from_secs(3600)).await;
            watcher.abort();
            assert_eq!(*github.read.lock().unwrap(), Vec::<u64>::new(), "no pull request of the task {end:?} is read");
        });
    }
}

// spec: github-reads/budget/owed-close-still-read [unit]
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

// spec: github-reads/budget/hourly-line [unit]
#[test]
fn every_hour_the_log_says_what_github_cost_by_part_of_the_daemon_and_by_pull_request() {
    assert_eq!(crate::github_calls::hourly_line(&Default::default(), 0), "GitHub calls in the last hour: 0; 0 pull requests followed");
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let (_fixture, domain) = open("hourly-line");
        registered(&domain);
        let site: Vec<(&str, u64)> = (8..=31).map(|number| ("owner/repo", number)).collect();
        more_prs(&domain, &site);
        let directory = crate::test_support::Directory::new();
        let calls: &'static GithubCalls = Box::leak(Box::default());
        let gh = GhCli::at(scripted_gh(&directory, "HTTP/2.0 200 OK\r\n\r\n{\"data\":{\"repository\":{}}}", "")).without_limits().counted_in(calls);
        let site: Vec<u64> = (1..=25).collect();
        for _ in 0..60 {
            alondra_engine_ports::github_reads::ReadChanges::invalidate(&gh, "github.com", "owner/site");
            let _ = counted_as(Origin::Watcher, gh.observe_many("github.com", "owner/site", &site)).await;
        }
        for _ in 0..2 {
            counted_as(Origin::Merger, gh.run(&["pr", "view", "https://github.com/owner/site/pull/7"], None, Duration::from_secs(30))).await.unwrap();
        }
        assert_eq!(calls_of(&directory, ""), 62);
        let lines = Arc::new(Mutex::new(Vec::new()));
        let writer = tokio::spawn(crate::github_calls::write_hourly(Arc::new(domain), calls, {
            let lines = lines.clone();
            move |line| lines.lock().unwrap().push(line)
        }));
        settle().await;
        pass(Duration::from_secs(3600) - Duration::from_millis(1)).await;
        assert_eq!(*lines.lock().unwrap(), Vec::<String>::new(), "nothing before the hour ends");
        clock::advance(Duration::from_millis(1)).await;
        settle().await;
        writer.abort();
        assert_eq!(*lines.lock().unwrap(),
            ["GitHub calls in the last hour: 62 (PR watcher 60, merger 2); 25 pull requests followed, 2.5 calls per pull request; \
              most asked about: owner/site#7 62, owner/site#1 60, owner/site#2 60"]);
    });
}

// spec: github-reads/budget/hourly-line [unit]
#[test]
fn each_loop_of_the_daemon_counts_its_calls_to_github_as_its_own() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let (_fixture, domain) = open("origins");
        authorized(&domain);
        let github = Arc::new(Counting::new());
        github.github.set(7, Ok(facts(HEAD, PrState::Open)));
        github.merger.open(7, HEAD, Checks::Passed);
        let domain = Arc::new(domain);
        let loops = [
            tokio::spawn({
                let (domain, github) = (domain.clone(), github.clone());
                async move { let _ = run(domain, github, alondra_engine_ports::github::PR_POLL).await; }
            }),
            tokio::spawn(crate::domain_verdicts::run(domain.clone(), github.clone(), alondra_engine_ports::github::PR_POLL)),
            tokio::spawn(crate::domain_merges::run(domain.clone(), github.clone(), Merger::default())),
        ];
        settle().await;
        pass(Duration::from_secs(120)).await;
        for handle in loops {
            handle.abort();
        }
        let origins = github.origins.lock().unwrap().clone();
        let only = |call: &str, origin: Origin| assert_eq!(origins.get(call), Some(&BTreeSet::from([origin])), "{call}: {origins:?}");
        only("read", Origin::Watcher);
        only("verdicts", Origin::Verdicts);
        only("status", Origin::Merger);
    });
}

// spec: github-reads/rate-limit/refused-only-in-words [unit]
#[test]
fn a_close_gh_refuses_only_in_words_counts_no_failure_of_the_pull_request() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let (_fixture, domain) = open("close-refused-in-words");
        cancelled_with_its_pr_open(&domain);
        let open = json!({"data": {"repository": {"squashMergeAllowed": true, "p7": {"state": "OPEN", "headRefOid": HEAD, "baseRefName": "main",
            "fullDatabaseId": "7", "id": "PR_7", "url": "https://github.com/owner/repo/pull/7", "headRefName": "work"}}}});
        let directory = crate::test_support::Directory::new();
        let gh = GhCli::at(scripted_gh(&directory, &format!("HTTP/2.0 200 OK\r\n\r\n{open}"), &format!("GraphQL: {PRIMARY}"))).without_limits();
        let mut failures = ObservationFailures::default();
        for _ in 0..40 {
            reconcile(&domain, &gh, &mut failures).await.unwrap();
            clock::advance(Duration::from_secs(60)).await;
        }
        assert!(calls_of(&directory, "pr close") >= 5, "gh refused the close in words round after round");
        assert_eq!(failures.counted(&pr_id(7)), (0, 0), "no failed read or close of the pull request");
        assert_eq!(problems(&domain), vec![], "no card to close it by hand");
        assert_eq!(domain.state().unwrap().pull_requests[&pr_id(7)].state, PrState::Open);
    });
}

// spec: github-reads/budget/missing-pr-in-a-batch [unit]
#[tokio::test]
async fn a_pull_request_github_no_longer_has_is_recorded_missing_and_the_others_as_github_reported_them() {
    let (_fixture, domain) = open("missing-in-a-batch");
    registered(&domain);
    more_prs(&domain, &[("owner/repo", 8), ("owner/repo", 9)]);
    verified(&domain, 7);
    verified(&domain, 8);
    let (seven, eight) = (format!("{:040x}", 7), format!("{:040x}", 8));
    let pr = |number: u64, state: &str, head: &str| json!({"state": state, "headRefOid": head, "baseRefName": "main", "fullDatabaseId": number.to_string(),
        "id": format!("PR_{number}"), "url": format!("https://github.com/owner/repo/pull/{number}"), "headRefName": format!("branch-{number}")});
    let answer = json!({
        "data": {"repository": {"mergeCommitAllowed": true, "squashMergeAllowed": false, "rebaseMergeAllowed": false,
            "p7": pr(7, "OPEN", &seven), "p8": pr(8, "CLOSED", &eight), "p9": null}},
        "errors": [{"type": "NOT_FOUND", "path": ["repository", "p9"], "message": "Could not resolve to a PullRequest with the number of 9."}]});
    let directory = crate::test_support::Directory::new();
    let gh = GhCli::at(scripted_gh(&directory, &format!("HTTP/2.0 200 OK\r\n\r\n{answer}"), "")).without_limits();
    reconcile(&domain, &gh, &mut ObservationFailures::default()).await.unwrap();
    assert_eq!(calls_of(&directory, "api"), 1, "one call for the repository");
    let state = domain.state().unwrap();
    let recorded = |number| {
        let pr = &state.pull_requests[&pr_id(number)];
        (pr.state, pr.head.clone(), pr.missing.as_ref().map(|missing| missing.strikes))
    };
    assert_eq!(recorded(7), (PrState::Open, seven, None), "7 as GitHub reported it");
    assert_eq!(state.pull_requests[&pr_id(7)].allowed_methods, [MergeMethod::Merge]);
    assert_eq!(recorded(8), (PrState::Closed, eight, None), "8 as GitHub reported it");
    assert_eq!(recorded(9), (PrState::Open, HEAD.to_owned(), Some(1)), "9 recorded as missing");
}

// spec: github-reads/rate-limit/no-call-while-held [unit]
#[test]
fn the_pr_watcher_reads_again_at_the_reset_github_gave_not_at_its_next_round() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let (_fixture, domain) = open("reads-at-the-reset");
        registered(&domain);
        let github = Arc::new(Counting::new());
        github.github.set(7, Ok(facts(HEAD, PrState::Open)));
        github.trip(Trip::AnyCall, Duration::from_secs(126));
        let watcher = tokio::spawn(run(Arc::new(domain), github.clone(), Duration::from_secs(60)));
        settle().await;
        assert_eq!(github.refused.lock().unwrap().len(), 1, "GitHub refused the first read at 15:18:11");
        pass(Duration::from_millis(125_999)).await;
        assert_eq!(github.reads(), 1, "refused at 15:18:11, no read before 15:20:17");
        pass(Duration::from_millis(500)).await;
        assert_eq!(github.reads(), 2, "read again at 15:20:17, not at the next minute");
        watcher.abort();
    });
}

/// Task `t` presents the pull requests `prs`, each `(repository, number)`, at `HEAD`.
fn presenting(domain: &DomainRuntime, prs: &[(&str, u64)]) {
    live_task(domain, "t", "a");
    prs_of(domain, "t", "a", prs);
    for (repository, number) in prs {
        let read = crate::domain_github::fake_identity(repository, *number);
        command(domain, Actor::System, &format!("verify-{repository}-{number}"), Command::ObservePrAddress {
            pr_id: format!("pr-{number}").into(), read: PrRead::Address { repository: (*repository).into() }, read_started_at: crate::pr_identity::read_start(),
            verdict: PrAddressVerdict::Confirmed { key: read.key, locator: read.locator, current_repository: read.repository, branch: None },
        });
    }
    present_at(domain, "d", prs.iter().map(|(_, number)| (*number, HEAD)).collect());
}

/// Task `t` presents its pull requests at the heads in `heads`, each `(number, head)`.
fn present_at(domain: &DomainRuntime, id: &str, heads: Vec<(u64, &str)>) {
    command(domain, Actor::Agent { agent_id: "a".into() }, &format!("present-{id}"), Command::PresentResult {
        checklist: Vec::new(), attachments: vec![], task_id: "t".into(), interaction_id: id.into(), body: "Ready".into(),
        targets: heads.into_iter().map(|(number, head)| DeliveryTarget::PullRequest { pr_id: format!("pr-{number}").into(), head: head.into() }).collect(),
        is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the result", &[], true),
    });
}

/// Something else changes in the domain, as it does every few seconds while nodes work.
fn change(domain: &DomainRuntime, n: u32) {
    command(domain, Actor::System, &format!("change-{n}"), Command::RegisterAgent { agent_id: format!("other-{n}").into(), name: "Other".into(), at: 0 });
}

fn verdicts(domain: &DomainRuntime) -> Vec<(PrId, String, MergeVerdict)> {
    domain.state().unwrap().merge_verdicts.iter().map(|(id, observed)| (id.clone(), observed.head.clone(), observed.verdict.clone())).collect()
}

// spec: github-reads/budget/verdicts-one-call-per-repository [unit]
#[tokio::test]
async fn the_merge_verdicts_of_presented_pull_requests_cost_one_call_per_repository() {
    let (_fixture, domain) = open("verdicts-per-repository");
    let site: Vec<(&str, u64)> = (1..=6).map(|number| ("owner/site", number)).collect();
    let app = [("owner/app", 41), ("owner/app", 42)];
    presenting(&domain, &site.iter().chain(&app).copied().collect::<Vec<_>>());
    let moved = "9".repeat(40);
    let pr = |number: u64| {
        let (head, mergeable, state) = match number {
            3 => (HEAD, "CONFLICTING", "DIRTY"),
            42 => (moved.as_str(), "MERGEABLE", "CLEAN"),
            _ => (HEAD, "MERGEABLE", "CLEAN"),
        };
        json!({"state": "OPEN", "headRefOid": head, "baseRefName": "main", "fullDatabaseId": number.to_string(),
            "id": format!("PR_{number}"), "url": format!("https://github.com/owner/x/pull/{number}"), "headRefName": format!("branch-{number}"),
            "mergeable": mergeable, "mergeStateStatus": state, "reviewDecision": "APPROVED", "isDraft": false})
    };
    let mut repository = serde_json::Map::new();
    for number in (1..=6).chain(41..=42) {
        repository.insert(format!("p{number}"), pr(number));
    }
    let answer = json!({"data": {"repository": repository}});
    let directory = crate::test_support::Directory::new();
    let gh = GhCli::at(scripted_gh(&directory, &format!("HTTP/2.0 200 OK\r\n\r\n{answer}"), "")).without_limits();
    crate::domain_verdicts::refresh(&domain, &gh, false, &mut Default::default()).await.unwrap();
    assert_eq!(calls_of(&directory, ""), 2, "one call for owner/site and one for owner/app");
    let expected: Vec<(PrId, String, MergeVerdict)> = (1..=6).chain(41..=42)
        .map(|number| (PrId::from(format!("pr-{number}")), HEAD.to_owned(), match number {
            3 => MergeVerdict::Blocked { blockers: vec![MergeBlocker::Conflicts] },
            42 => MergeVerdict::Unknown,
            _ => MergeVerdict::mergeable(),
        })).collect();
    let mut recorded = verdicts(&domain);
    recorded.sort_by_key(|(id, _, _)| domain.state().unwrap().pull_requests[id].number);
    assert_eq!(recorded, expected, "GitHub's verdict of each of the 8 for its head: #3 in conflict, #42 unknown as GitHub has another head");
}

// spec: github-reads/budget/unknown-verdict-not-asked-on-every-change [unit]
#[test]
fn a_verdict_github_cannot_give_is_not_asked_again_on_every_change_of_the_domain() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let (_fixture, domain) = open("unknown-verdict");
        presenting(&domain, &[("owner/site", 7)]);
        let domain = Arc::new(domain);
        let github = Arc::new(Counting::new());
        github.merger.verdicts.lock().unwrap().insert(7, Err(GhFailure::Unreadable("GitHub has another head".into())));
        let verdicts_loop = tokio::spawn(crate::domain_verdicts::run(domain.clone(), github.clone(), Duration::from_secs(60)));
        settle().await;
        let asked = |github: &Counting| github.verdict_reads.lock().unwrap().iter().filter(|read| read.contains(&7)).count();
        for n in 0..50 {
            change(&domain, n);
            pass(Duration::from_millis(1100)).await;
        }
        assert_eq!(asked(&github), 1, "asked about #7 once for its head in 55 s of 50 changes");
        for n in 50..55 {
            change(&domain, n);
            pass(Duration::from_millis(1100)).await;
        }
        assert_eq!(asked(&github), 2, "the minute's round asks about #7 again while the domain keeps changing");
        let before = asked(&github);
        let new_head = "2".repeat(40);
        crate::domain_github::observe(&*domain, &"pr-7".into(), &facts(&new_head, PrState::Open)).unwrap();
        present_at(&domain, "d2", vec![(7, &new_head)]);
        settle().await;
        assert_eq!(asked(&github), before + 1, "a new presented head is asked about on the next change");
        verdicts_loop.abort();
    });
}

#[test]
fn the_verdicts_loop_sets_no_timer_while_no_pull_request_is_presented() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let (_fixture, domain) = open("verdicts-idle");
        let domain = Arc::new(domain);
        let github = Arc::new(Counting::new());
        github.merger.verdicts.lock().unwrap().insert(7, Ok(MergeVerdict::mergeable()));
        let verdicts_loop = tokio::spawn(crate::domain_verdicts::run(domain.clone(), github.clone(), Duration::from_secs(60)));
        settle().await;
        let two_days = Duration::from_secs(48 * 3600);
        assert_eq!(clock::next_deadline_within(two_days), None, "nothing is presented, so nothing waits on a timer");
        pass(Duration::from_secs(300)).await;
        assert!(github.verdict_reads.lock().unwrap().is_empty(), "and nothing is asked of GitHub");
        presenting(&domain, &[("owner/site", 7)]);
        settle().await;
        assert_eq!(verdicts(&domain).len(), 1, "a presented pull request wakes the loop, which reads its verdict");
        assert_eq!(clock::next_deadline_within(two_days), Some(Duration::from_secs(60)), "and the minute's rounds start from then");
        verdicts_loop.abort();
    });
}

// spec: github-reads/rate-limit/verdicts-wait-for-the-reset [unit]
#[test]
fn a_merge_verdict_refused_for_the_limit_asks_github_nothing_more_until_the_reset() {
    VirtualRuntime::new(EPOCH - 60_000).unwrap().block_on(async {
        let (_fixture, domain) = open("verdicts-wait");
        presenting(&domain, &[("owner/site", 1), ("owner/site", 2), ("owner/site", 3)]);
        let domain = Arc::new(domain);
        let github = Arc::new(Counting::new());
        let verdicts_loop = tokio::spawn(crate::domain_verdicts::run(domain.clone(), github.clone(), Duration::from_secs(60)));
        settle().await;
        let before = verdicts(&domain);
        assert_eq!(before.len(), 3, "each has GitHub's verdict for its head at 15:17:11");
        github.trip(Trip::AnyCall, Duration::from_secs(126));
        for number in 1..=3 {
            github.merger.verdicts.lock().unwrap().insert(number, Ok(MergeVerdict::Blocked { blockers: vec![MergeBlocker::ReviewRequired] }));
        }
        pass(Duration::from_secs(60)).await;
        assert_eq!(github.refused.lock().unwrap().clone(), ["verdicts"], "GitHub refused the minute's read at 15:18:11");
        let reads = github.verdict_reads.lock().unwrap().len();
        let mut n = 0;
        while clock::now_millis() < EPOCH + 126_000 - 2_000 {
            change(&domain, n);
            n += 1;
            pass(Duration::from_secs(2)).await;
        }
        assert_eq!(github.verdict_reads.lock().unwrap().len(), reads, "nothing asked of GitHub while it holds the calls");
        assert_eq!(verdicts(&domain), before, "the verdicts stay as they were before the refusal");
        pass(Duration::from_secs(3)).await;
        change(&domain, n);
        settle().await;
        let after: Vec<Vec<u64>> = github.verdict_reads.lock().unwrap()[reads..].to_vec();
        assert_eq!(after, [vec![1, 2, 3]], "the first change after 15:20:17 reads the 3 in one call");
        assert!(verdicts(&domain).iter().all(|(_, _, verdict)| matches!(verdict, MergeVerdict::Blocked { .. })));
        verdicts_loop.abort();
    });
}

/// GitHub's answer to "did it change?": never, with the interval it asks to wait, remembering
/// when each repository was asked and which ones were told their reads are out of date.
struct Signal {
    polls: Mutex<Vec<(String, clock::Instant)>>,
    invalidated: Mutex<Vec<String>>,
    next_after: Duration,
}

impl Signal {
    fn new(next_after: Duration) -> Self {
        Self { polls: Mutex::default(), invalidated: Mutex::default(), next_after }
    }

    fn asked(&self, repository: &str) -> Vec<clock::Instant> {
        self.polls.lock().unwrap().iter().filter(|(asked, _)| asked == repository).map(|(_, at)| *at).collect()
    }
}

impl alondra_engine_ports::github_reads::ReadChanges for Signal {
    fn poll<'a>(&'a self, _: &'a str, repository: &'a str) -> Pending<'a, alondra_engine_ports::github_reads::Polled> {
        self.polls.lock().unwrap().push((repository.to_owned(), clock::instant()));
        let next_after = self.next_after;
        Box::pin(async move { Ok(alondra_engine_ports::github_reads::Polled { changed: false, next_after }) })
    }

    fn invalidate(&self, _: &str, repository: &str) {
        self.invalidated.lock().unwrap().push(repository.to_owned());
    }
}

// spec: github-reads/events/github-sets-the-pace [unit]
#[test]
fn each_followed_repository_is_asked_no_sooner_than_the_interval_github_gave() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let (_fixture, domain) = open("signal-pace");
        registered(&domain);
        more_prs(&domain, &[("owner/app", 41)]);
        let (signal, github) = (Arc::new(Signal::new(Duration::from_secs(90))), Arc::new(Counting::new()));
        let asking = tokio::spawn(crate::pr_snapshots::run(Arc::new(domain), signal.clone(), github));
        settle().await;
        pass(Duration::from_secs(3600)).await;
        asking.abort();
        for repository in ["owner/repo", "owner/app"] {
            let asked = signal.asked(repository);
            assert!((40..=41).contains(&asked.len()), "{repository} was asked {} times in an hour", asked.len());
            assert!(asked.windows(2).all(|pair| pair[1].duration_since(pair[0]) >= Duration::from_secs(90)), "{repository} is never asked within 90 s of the last answer");
        }
    });
}

// spec: github-reads/events/no-signal-while-limited [unit]
#[test]
fn nothing_is_asked_of_github_while_a_limit_holds_and_every_repository_is_read_again_when_it_ends() {
    VirtualRuntime::new(EPOCH).unwrap().block_on(async {
        let (_fixture, domain) = open("signal-limited");
        registered(&domain);
        more_prs(&domain, &[("owner/app", 41)]);
        let (signal, github) = (Arc::new(Signal::new(Duration::from_secs(60))), Arc::new(Counting::new()));
        *github.limit.lock().unwrap() = Some(RateLimit { resumes: Some(clock::now_millis() + 600_000), ..RateLimit::primary(PRIMARY) });
        let asking = tokio::spawn(crate::pr_snapshots::run(Arc::new(domain), signal.clone(), github));
        settle().await;
        pass(Duration::from_secs(599)).await;
        assert_eq!(signal.polls.lock().unwrap().len(), 0, "no request while GitHub holds the calls");
        assert!(signal.invalidated.lock().unwrap().is_empty());
        pass(Duration::from_secs(2)).await;
        asking.abort();
        let mut invalidated = signal.invalidated.lock().unwrap().clone();
        invalidated.sort();
        assert_eq!(invalidated, ["owner/app", "owner/repo"], "each repository is read again once, when the limit ends");
        assert!(!signal.polls.lock().unwrap().is_empty(), "and asked about again after it");
    });
}

// spec: github-reads/events/hourly-line-counts-not-modified-apart [unit]
#[test]
fn the_hourly_line_counts_the_answers_that_cost_nothing_apart() {
    let calls = alondra_engine_ports::github_limit::CallCount {
        by_origin: BTreeMap::from([(Origin::Watcher, 4), (Origin::Merger, 1)]), by_pr: BTreeMap::new(), not_modified: 36 };
    assert_eq!(crate::github_calls::hourly_line(&calls, 40),
        "GitHub calls in the last hour: 5 (PR watcher 4, merger 1), 36 more answered 304 at no cost; 40 pull requests followed, 0.1 calls per pull request");
}

/// A GitHub that notes what it is asked and never answers.
#[derive(Default)]
struct Unanswered(Mutex<BTreeSet<String>>);

impl PrObserver for Unanswered {
    fn observe<'a>(&'a self, _: &'a str, repository: &'a str, number: u64) -> Observed<'a> {
        self.0.lock().unwrap().insert(format!("{repository}#{number}"));
        Box::pin(std::future::pending())
    }
}

impl alondra_engine_ports::github::Gh for Unanswered {
    fn view<'a>(&'a self, _: &'a str) -> alondra_engine_ports::github::Read<'a, Option<Value>> {
        Box::pin(std::future::pending())
    }
    fn branch_pr<'a>(&'a self, dir: &'a Path) -> alondra_engine_ports::github::Read<'a, Option<(String, String, u64)>> {
        self.0.lock().unwrap().insert(dir.display().to_string());
        Box::pin(std::future::pending())
    }
}

/// A final delivery of a task with two worktrees asks for the pull request of each branch while it
/// reads the registered one, without waiting for any of the answers.
#[tokio::test]
async fn a_final_delivery_looks_for_the_pull_request_of_every_branch_while_it_reads_the_registered_one() {
    let (_fixture, domain) = open("branches-alongside");
    registered(&domain);
    let checkouts = [crate::test_support::Directory::new(), crate::test_support::Directory::new()];
    for (checkout, branch) in checkouts.iter().zip(["one", "two"]) {
        let path = alondra_engine_doubles::worktrees::testing::task_worktree(checkout, branch).display().to_string();
        command(&domain, Actor::System, branch, Command::RecordTaskWorktree {
            task_id: "t".into(), path, origin: WorktreeOrigin::Task, branch: Some(branch.into()),
        });
    }
    let github = Arc::new(Unanswered::default());
    let world = Arc::new(crate::github_world::GithubWorld::new());
    let ports = alondra_engine_ports::github::GitHub { reads: github.clone(), ..alondra_engine_ports::github::GitHub::of(world) };
    let task = TaskId::from("t");

    tokio::select! {
        biased;
        _ = crate::domain_github::catch_up_task_using(&domain, &ports, &*github, &task, true) => panic!("GitHub never answers"),
        () = settle() => {}
    }

    let worktrees = domain.state().unwrap().tasks[&task].worktrees.keys().cloned().collect::<Vec<_>>();
    assert_eq!(worktrees.len(), 2);
    assert_eq!(*github.0.lock().unwrap(), worktrees.into_iter().chain(["owner/repo#7".to_owned()]).collect::<BTreeSet<_>>());
}

/// Task `t` presents `numbers` of owner/site, GitHub not yet saying whether they merge, and the
/// verdicts' and the merger's loops run.
struct Waiting {
    fixture: crate::domain_github::tests::Fixture,
    domain: Arc<DomainRuntime>,
    github: Arc<Counting>,
    loops: Vec<tokio::task::JoinHandle<()>>,
}

impl Waiting {
    async fn on(numbers: &[u64]) -> Self {
        let (fixture, domain) = open("waiting");
        let prs: Vec<(&str, u64)> = numbers.iter().map(|number| ("owner/site", *number)).collect();
        presenting(&domain, &prs);
        let github = Arc::new(Counting::new());
        github.cached.store(true, Ordering::Relaxed);
        for &number in numbers {
            github.merger.open(number, HEAD, Checks::Passed);
            github.computing(number);
        }
        let mut waiting = Self { fixture, domain: Arc::new(domain), github, loops: vec![] };
        waiting.start().await;
        waiting
    }

    async fn start(&mut self) {
        self.loops = vec![
            tokio::spawn(crate::domain_verdicts::run(self.domain.clone(), self.github.clone(), Duration::from_secs(60))),
            tokio::spawn(crate::domain_merges::run(self.domain.clone(), self.github.clone(), Merger::default())),
        ];
        settle().await;
    }

    async fn press(&self, id: &str) -> bool {
        let state = self.domain.state().unwrap();
        let pressed = self.domain.execute(&Actor::User { user_id: "u".into() }, &CommandEnvelope {
            protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: id.into(), expected_revision: state.revision,
            command: Command::AcceptDelivery { presentation_id: "d".into(), targets: vec![DeliveryTarget::PullRequest { pr_id: "pr-7".into(), head: HEAD.into() }] },
        }, None, || Ok(())).is_ok();
        settle().await;
        pressed
    }

    fn merges(&self) -> Vec<(u64, String)> {
        self.github.merger.merge_requests.lock().unwrap().clone()
    }

    fn stop(&mut self) {
        for handle in self.loops.drain(..) {
            handle.abort();
        }
    }
}

fn run_virtual<F: std::future::Future>(test: F) -> F::Output {
    VirtualRuntime::new(EPOCH).unwrap().block_on(test)
}

// spec: github-reads/settling/asked-until-github-answers [unit]
#[test]
fn the_series_ends_with_githubs_answer() {
    run_virtual(async {
        let mut world = Waiting::on(&[7, 8, 9, 10, 11, 12]).await;
        pass(Duration::from_secs(3)).await;
        for number in 7..=12 {
            world.github.can_now_merge(number);
        }
        pass(Duration::from_secs(600)).await;
        assert_eq!(world.github.gaps(), [2, 4]);
        assert!(verdicts(&world.domain).iter().all(|(_, _, verdict)| matches!(verdict, MergeVerdict::Mergeable { .. })));
        world.stop();
    });
}

// spec: github-reads/settling/gives-up-after-five [unit]
#[test]
fn the_series_ends_after_five_questions_without_an_answer() {
    run_virtual(async {
        let mut world = Waiting::on(&[7]).await;
        pass(Duration::from_secs(3600)).await;
        assert_eq!(world.github.gaps(), [2, 4, 8, 16, 30]);
        world.stop();
    });
}

// spec: github-reads/settling/nobody-waits-nobody-asks [unit]
#[test]
fn nothing_is_asked_when_no_delivered_pull_request_waits() {
    run_virtual(async {
        let (_fixture, domain) = open("nobody-waits");
        live_task(&domain, "t", "a");
        more_prs(&domain, &(1..=10).map(|number| ("owner/site", number)).collect::<Vec<_>>());
        let github = Arc::new(Counting::new());
        github.cached.store(true, Ordering::Relaxed);
        let asking = tokio::spawn(crate::domain_verdicts::run(Arc::new(domain), github.clone(), Duration::from_secs(60)));
        settle().await;
        pass(Duration::from_secs(600)).await;
        assert_eq!(github.asked(), 0);
        asking.abort();
    });
}

// spec: github-reads/settling/a-change-starts-the-series-again [unit]
#[test]
fn another_merge_during_the_series_starts_it_again() {
    run_virtual(async {
        let mut world = Waiting::on(&[7]).await;
        pass(Duration::from_secs(7)).await;
        assert_eq!(world.github.gaps(), [2, 4]);
        world.github.changed("owner/site");
        change(&world.domain, 1);
        settle().await;
        pass(Duration::from_secs(600)).await;
        assert_eq!(world.github.gaps()[3..], [2, 4, 8, 16, 30]);
        world.stop();
    });
}

// spec: github-reads/settling/an-order-keeps-asking [unit]
#[test]
fn a_pressed_merge_is_asked_about_each_minute_after_the_series() {
    run_virtual(async {
        let mut world = Waiting::on(&[7]).await;
        assert!(world.press("press").await);
        pass(Duration::from_secs(70)).await;
        let after_series = world.github.asked();
        pass(Duration::from_secs(600)).await;
        assert!(world.github.asked() - after_series <= 10, "at most once a minute: {:?}", world.github.gaps());
        world.github.can_now_merge(7);
        pass(Duration::from_secs(61)).await;
        assert_eq!(world.merges(), [(7, HEAD.to_owned())]);
        world.stop();
    });
}

// spec: github-reads/merge-order/pressed-while-github-works-it-out [unit]
#[test]
fn a_merge_pressed_while_github_works_it_out_is_done_without_another_press() {
    run_virtual(async {
        let mut world = Waiting::on(&[7]).await;
        assert!(world.press("press").await, "accepted without waiting for GitHub");
        assert_eq!(world.merges(), vec![]);
        world.github.can_now_merge(7);
        pass(Duration::from_secs(3)).await;
        assert_eq!(world.merges(), [(7, HEAD.to_owned())]);
        assert_eq!(problems(&world.domain), vec![]);
        world.stop();
    });
}

// spec: github-reads/merge-order/out-of-date-answer-is-asked-at-once [unit]
#[test]
fn an_answer_that_went_out_of_date_is_asked_again_at_the_press() {
    run_virtual(async {
        let mut world = Waiting::on(&[7]).await;
        pass(Duration::from_secs(2410)).await;
        world.github.can_now_merge(7);
        let asked = world.github.asked();
        assert!(world.press("press").await);
        assert!(world.github.asked() > asked, "read with no wait after the press");
        assert_eq!(world.merges(), [(7, HEAD.to_owned())], "merged before any periodic round");
        world.stop();
    });
}

// spec: github-reads/merge-order/never-merged-before-github-answers [unit]
#[test]
fn github_is_asked_to_merge_only_after_it_says_the_pull_request_can_merge() {
    for auto_merge in [false, true] {
        run_virtual(async {
            let (_home, domain, fake) = crate::domain_merges::tests::presented_unread("never-before", auto_merge);
            let github = Arc::new(Counting { merger: fake, ..Counting::new() });
            github.cached.store(true, Ordering::Relaxed);
            github.computing(7);
            let loops = [
                tokio::spawn(crate::domain_verdicts::run(domain.clone(), github.clone(), Duration::from_secs(60))),
                tokio::spawn(crate::domain_merges::run(domain.clone(), github.clone(), Merger::default())),
            ];
            settle().await;
            if !auto_merge {
                let state = domain.state().unwrap();
                domain.execute(&Actor::User { user_id: "u".into() }, &CommandEnvelope {
                    protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: "press".into(), expected_revision: state.revision,
                    command: Command::AcceptDelivery { presentation_id: "d".into(), targets: crate::domain_merges::tests::targets() },
                }, None, || Ok(())).unwrap();
            }
            pass(Duration::from_secs(5)).await;
            assert_eq!(github.merger.merge_requests.lock().unwrap().len(), 0, "auto merge {auto_merge}");
            github.can_now_merge(7);
            pass(Duration::from_secs(70)).await;
            assert_eq!(github.merger.merge_requests.lock().unwrap().len(), 1, "auto merge {auto_merge}");
            for handle in loops {
                handle.abort();
            }
        });
    }
}

// spec: github-reads/merge-order/conflict-found-after-the-press [unit]
#[test]
fn a_conflict_github_finds_after_the_press_goes_back_to_the_node() {
    run_virtual(async {
        let mut world = Waiting::on(&[7]).await;
        assert!(world.press("press").await);
        world.github.answers(7, MergeVerdict::Blocked { blockers: vec![MergeBlocker::Conflicts] }, MergeState::Conflicting);
        pass(Duration::from_secs(70)).await;
        assert!(feedback(&world.domain).iter().any(|text| text.contains("conflicts with main")), "{:?}", feedback(&world.domain));
        assert_eq!(world.merges(), vec![]);
        world.stop();
    });
}

// spec: github-reads/merge-order/order-survives-a-restart [unit]
#[test]
fn a_waiting_order_survives_a_restart() {
    run_virtual(async {
        let mut world = Waiting::on(&[7]).await;
        assert!(world.press("press").await);
        world.stop();
        settle().await;
        world.github.can_now_merge(7);
        let home = world.fixture.0.to_path_buf();
        let Waiting { domain, github, fixture, loops } = world;
        drop(domain);
        let mut restarted = Waiting { domain: Arc::new(crate::unwired(&home).unwrap()), github, fixture, loops };
        restarted.start().await;
        pass(Duration::from_secs(70)).await;
        assert_eq!(restarted.merges(), [(7, HEAD.to_owned())]);
        restarted.stop();
    });
}

// spec: github-reads/merge-order/two-presses-one-merge [unit]
#[test]
fn two_presses_while_github_works_it_out_make_one_merge() {
    run_virtual(async {
        let mut world = Waiting::on(&[7]).await;
        assert!(world.press("iphone").await);
        world.press("mac").await;
        world.github.can_now_merge(7);
        pass(Duration::from_secs(130)).await;
        assert_eq!(world.merges(), [(7, HEAD.to_owned())]);
        world.stop();
    });
}

/// The Mac's `gh` over a scripted GitHub that answers every command the daemon runs about
/// `owner/site`: each pull request from its file, the listing and the rules with ETags, and a merge
/// that moves the base and leaves GitHub working out again whether the rest can merge.
struct HourOfGithub {
    directory: crate::test_support::Directory,
    gh: Arc<GhCli>,
    calls: &'static GithubCalls,
}

impl HourOfGithub {
    fn new(numbers: std::ops::RangeInclusive<u64>) -> Self {
        let directory = crate::test_support::Directory::new();
        std::fs::create_dir_all(&*directory).unwrap();
        let program = directory.join("gh");
        std::fs::write(&program, format!(r#"#!/bin/sh
cd {root}
echo "start $*" >> calls
if [ -e limited ] && [ ! -e tripped ]; then
  : > tripped; echo "end $*" >> calls
  printf 'HTTP/2.0 403 Forbidden\r\nretry-after: 600\r\n\r\n{{"message":"You have exceeded a secondary rate limit."}}'; exit 1
fi
reply() {{ printf 'HTTP/2.0 %s\r\nETag: "%s"\r\n\r\n%s' "$1" "$2" "$3"; }}
conditional() {{ case "$args" in *"If-None-Match: \"$1\""*) reply '304 Not Modified' "$1" '';; *) reply '200 OK' "$1" "$2";; esac; }}
args="$*"
case "$args" in
*graphql*)
  prs=""
  for n in {numbers}; do case "$args" in *"p$n:pullRequest"*) prs="$prs,\"p$n\":$(cat batch-$n)";; esac; done
  reply '200 OK' read "{{\"data\":{{\"repository\":{{\"squashMergeAllowed\":true,\"viewerPermission\":\"ADMIN\",\"defaultBranchRef\":{{\"name\":\"main\"}}$prs}}}}}}";;
*"pr merge"*)
  for arg in "$@"; do case "$arg" in https://*) n=${{arg##*/}};; esac; done
  cat merged-batch-$n > batch-$n; cat merged-view-$n > view-$n; echo "$n" >> merged; : > done-$n
  for m in {numbers}; do
    if [ ! -e done-$m ]; then cat computing-$m > batch-$m; cat computing-view-$m > view-$m; fi
  done;;
*"--jq .isDraft"*) echo false;;
*"pr view"*) for arg in "$@"; do case "$arg" in https://*) n=${{arg##*/}};; esac; done; cat view-$n;;
*"repo view"*) echo '{{"defaultBranchRef":{{"name":"main"}},"viewerPermission":"ADMIN"}}';;
*"search prs"*) echo '[]';;
*git/ref/*) reply '200 OK' ref "{{\"object\":{{\"sha\":\"{HEAD}\"}}}}";;
*check-runs*) conditional runs '{{"check_runs":[]}}';;
*rules/branches*) conditional rules '[]';;
*protection*) reply '404 Not Found' none '{{"message":"Not Found"}}';;
*"pulls?"*) v=merge-$(($(wc -l < merged))); conditional $v "[{{\"number\":1,\"updated_at\":\"$v\"}}]";;
*) echo "$args" >> unknown; false;;
esac
status=$?
echo "end $args" >> calls
exit $status
"#, root = directory.display(), numbers = numbers.clone().map(|number| number.to_string()).collect::<Vec<_>>().join(" "))).unwrap();
        std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        std::fs::write(directory.join("merged"), "").unwrap();
        let calls: &'static GithubCalls = Box::leak(Box::default());
        let gh = Arc::new(GhCli::at(program).without_limits().counted_in(calls));
        let world = Self { directory, gh, calls };
        for number in numbers {
            world.answers(number, "", "OPEN", "MERGEABLE", "CLEAN");
            world.answers(number, "computing-", "OPEN", "UNKNOWN", "UNKNOWN");
            world.answers(number, "merged-", "MERGED", "UNKNOWN", "UNKNOWN");
        }
        world
    }

    /// Writes what GitHub says of pull request `number`, in the shape of the grouped read and in
    /// the shape of `gh pr view`, under `prefix`.
    fn answers(&self, number: u64, prefix: &str, state: &str, mergeable: &str, merge_state: &str) {
        let checks = json!([{"__typename": "CheckRun", "name": "build", "status": "COMPLETED", "conclusion": "SUCCESS"}]);
        let mut view = json!({"state": state, "headRefOid": HEAD, "headRefName": format!("branch-{number}"), "baseRefName": "main", "baseRefOid": HEAD,
            "mergeable": mergeable, "mergeStateStatus": merge_state, "fullDatabaseId": number.to_string(), "id": format!("PR_{number}"),
            "url": format!("https://github.com/owner/site/pull/{number}"), "isDraft": false, "isInMergeQueue": false, "statusCheckRollup": checks});
        let (batch, plain) = match prefix {
            "" => ("batch-".to_owned(), "view-".to_owned()),
            prefix => (format!("{prefix}{}", if prefix == "merged-" { "batch-" } else { "" }), format!("{prefix}view-")),
        };
        std::fs::write(self.directory.join(format!("{plain}{number}")), view.to_string()).unwrap();
        view.as_object_mut().unwrap().remove("statusCheckRollup");
        view["commits"] = json!({"nodes": [{"commit": {"statusCheckRollup": {"contexts": {"nodes": checks}}}}]});
        std::fs::write(self.directory.join(format!("{batch}{number}")), view.to_string()).unwrap();
    }

    fn file(&self, name: &str) -> String {
        std::fs::read_to_string(self.directory.join(name)).unwrap_or_default()
    }

    /// Lets the daemon run until no `gh` runs and none starts any more.
    async fn settle(&self) {
        let (mut seen, mut quiet) = (0, 0);
        while quiet < 5 {
            settle().await;
            clock::spawn_blocking(|| std::thread::sleep(Duration::from_millis(5))).await.unwrap();
            let log = self.file("calls");
            let started = log.lines().filter(|line| line.starts_with("start ")).count();
            let ended = log.lines().filter(|line| line.starts_with("end ")).count();
            quiet = if started == ended && log.len() == seen { quiet + 1 } else { 0 };
            seen = log.len();
        }
    }

    async fn pass(&self, seconds: u64) {
        for _ in 0..seconds {
            clock::advance(Duration::from_secs(1)).await;
            settle().await;
            let log = self.file("calls");
            if log.lines().filter(|line| line.starts_with("start ")).count() != log.lines().filter(|line| line.starts_with("end ")).count() {
                self.settle().await;
            }
        }
        self.settle().await;
    }
}

// spec: github-reads/settling/an-hour-with-merges [unit]
#[test]
fn an_hour_with_five_merges_stays_within_sixty_calls() {
    run_virtual(async {
        let (fixture, domain) = open("hour-with-merges");
        let world = HourOfGithub::new(1..=12);
        for number in 1..=12u64 {
            let task = if number <= 6 { format!("t{number}") } else { "t7".to_owned() };
            let agent = format!("a-{task}");
            if number <= 7 {
                live_task(&domain, &task, &agent);
            }
            prs_of(&domain, &task, &agent, &[("owner/site", number)]);
            let read = crate::domain_github::fake_identity("owner/site", number);
            command(&domain, Actor::System, &format!("verify-{number}"), Command::ObservePrAddress {
                pr_id: format!("pr-{number}").into(), read: PrRead::Address { repository: "owner/site".into() }, read_started_at: crate::pr_identity::read_start(),
                verdict: PrAddressVerdict::Confirmed { key: read.key, locator: read.locator, current_repository: read.repository, branch: None },
            });
            if number <= 6 {
                command(&domain, Actor::Agent { agent_id: agent.as_str().into() }, &format!("present-{number}"), Command::PresentResult {
                    checklist: Vec::new(), attachments: vec![], task_id: task.as_str().into(), interaction_id: format!("d{number}").into(), body: "Ready".into(),
                    targets: vec![DeliveryTarget::PullRequest { pr_id: format!("pr-{number}").into(), head: HEAD.into() }],
                    is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the result", &[], true),
                });
            }
        }
        let domain = Arc::new(domain);
        let (release, held) = std::sync::mpsc::channel::<()>();
        let hold = clock::spawn_blocking(move || held.recv());
        let gh = world.gh.clone();
        let loops = [
            tokio::spawn({
                let watching = run(domain.clone(), gh.clone(), alondra_engine_ports::github::PR_POLL);
                async move { watching.await.unwrap() }
            }),
            tokio::spawn(crate::pr_snapshots::run(domain.clone(), gh.clone(), gh.clone())),
            tokio::spawn(crate::domain_verdicts::run(domain.clone(), gh.clone(), alondra_engine_ports::github::PR_POLL)),
            tokio::spawn(crate::domain_merges::run(domain.clone(), gh.clone(), Merger::default())),
            tokio::spawn(counted_as(Origin::Details, {
                let (domain, source) = (domain.clone(), ViaGh(gh.clone()));
                async move {
                    loop {
                        alondra_engine_ports::github::refresh_details(&domain.state().unwrap(), &source, |_| (), |_, (), _| ()).await;
                        clock::sleep(alondra_engine_ports::github::DETAILS_INTERVAL).await;
                    }
                }
            })),
        ];
        world.settle().await;
        counted_as(Origin::Sweep, crate::open_pr_sweep::sweep(&*domain, &alondra_engine_ports::github::GitHub::of(gh.clone()), &Default::default(), &fixture.0)).await.unwrap();
        for merged in 1..=5u64 {
            world.pass(600).await;
            let state = domain.state().unwrap();
            domain.execute(&Actor::User { user_id: "u".into() }, &CommandEnvelope {
                protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: format!("press-{merged}").into(), expected_revision: state.revision,
                command: Command::AcceptDelivery { presentation_id: format!("d{merged}").into(), targets: vec![DeliveryTarget::PullRequest { pr_id: format!("pr-{merged}").into(), head: HEAD.into() }] },
            }, None, || Ok(())).unwrap();
            world.settle().await;
            world.pass(3).await;
            for waiting in merged + 1..=6 {
                world.answers(waiting, "", "OPEN", "MERGEABLE", "CLEAN");
            }
            world.pass(117).await;
        }
        for handle in loops {
            handle.abort();
        }
        drop(release);
        let _ = hold.await;

        let merged = world.file("merged");
        assert_eq!(merged.lines().collect::<Vec<_>>().len(), 5, "every merge the user pressed was done: {merged}");
        assert_eq!(world.file("unknown"), "", "the scripted GitHub answered every call");
        assert!(matches!(verdicts(&domain).iter().find(|(pr, _, _)| *pr == PrId::from("pr-6")), Some((_, _, MergeVerdict::Mergeable { .. }))));
        let spent = world.calls.take();
        let charged: u64 = spent.by_origin.values().sum();
        eprintln!("an hour with five merges: {charged} calls {:?}", spent.by_origin);
        assert!(charged <= 60, "{charged} calls in the hour: {:?}\n{}", spent.by_origin,
            world.file("calls").lines().filter(|line| line.starts_with("start ")).collect::<Vec<_>>().join("\n"));
    });
}

// spec: github-reads/pace/a-press-is-first-after-a-limit [unit]
#[test]
fn the_merger_reads_a_pressed_pull_request_first_when_the_limit_ends() {
    run_virtual(async {
        let (_fixture, domain) = open("press-after-limit");
        let world = HourOfGithub::new(1..=7);
        presenting(&domain, &[("owner/site", 7)]);
        let domain = Arc::new(domain);
        let (release, held) = std::sync::mpsc::channel::<()>();
        let hold = clock::spawn_blocking(move || held.recv());
        let merger = tokio::spawn(crate::domain_merges::run(domain.clone(), world.gh.clone(), Merger::default()));
        std::fs::write(world.directory.join("limited"), "").unwrap();
        let tripped = counted_as(Origin::Watcher, world.gh.read_prs("github.com", "owner/a", &[1])).await;
        assert!(tripped.is_err());
        let background = [("a", 1), ("b", 2), ("c", 3), ("d", 4)].map(|(name, number)| {
            let gh = world.gh.clone();
            tokio::spawn(counted_as(Origin::Watcher, async move {
                clock::sleep(gh.holding(Budget::Graphql).and_then(|limit| limit.left()).unwrap()).await;
                gh.read_prs("github.com", &format!("owner/{name}"), &[number]).await.map(|_| ())
            }))
        });
        world.pass(23).await;
        let state = domain.state().unwrap();
        domain.execute(&Actor::User { user_id: "u".into() }, &CommandEnvelope {
            protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: "press".into(), expected_revision: state.revision,
            command: Command::AcceptDelivery { presentation_id: "d".into(), targets: vec![DeliveryTarget::PullRequest { pr_id: "pr-7".into(), head: HEAD.into() }] },
        }, None, || Ok(())).unwrap();
        world.settle().await;
        let started = || world.file("calls").lines().filter(|line| line.starts_with("start ")).map(str::to_owned).collect::<Vec<_>>();

        world.pass(576).await;
        assert_eq!(started().len(), 1, "no gh starts before GitHub's time: {:?}", started());
        world.pass(30).await;
        for read in background {
            assert!(read.is_finished(), "every repository is read after GitHub's time: {:?}", started());
            read.await.unwrap().unwrap();
        }
        merger.abort();
        drop(release);
        let _ = hold.await;

        let first = &started()[1];
        assert!(first.contains("https://github.com/owner/site/pull/7 "), "{first}");
        assert_eq!(world.file("merged"), "7\n");
        assert_eq!(world.file("unknown"), "");
    });
}
