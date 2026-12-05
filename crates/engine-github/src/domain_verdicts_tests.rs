use super::*;
use crate::domain_merges::tests::{command, presented_unread, user};
use alondra_engine_ports::github::{GhFailure, read_start};

const EVERY: Duration = Duration::from_secs(60);

/// The rounds that read verdicts from GitHub, each one call for every PR it reads.
fn verdict_reads(github: &crate::domain_merges::FakeGithub) -> usize {
    let calls = github.calls.lock().unwrap();
    assert!(!calls.iter().any(|call| call.starts_with("verdict ")), "a round reads its verdicts together, never one by one: {calls:?}");
    calls.iter().filter(|call| call.starts_with("verdicts ")).count()
}

/// Something elsewhere in the domain changes, as nodes do all the time.
fn change_elsewhere(domain: &crate::domain_runtime::DomainRuntime, n: usize) {
    command(domain, user(), &format!("elsewhere-{n}"), alondra_domain_model::Command::CreateRequest {
        request_id: format!("other-{n}").as_str().into(), body: "Other work".into(), auto_merge: false, maintenance: false, message: false,
    });
}

// spec: legacy.github-api-limit/one-query-per-repository
/// GitHub answers "unknown" for a while after another pull request of the repository merges. Such
/// a verdict is read again at most once a minute however often the domain changes, and a PR whose
/// head was never read is read at once.
#[test]
fn an_unknown_verdict_is_read_again_at_most_once_a_minute_however_often_the_domain_changes() {
    alondra_core::clock::VirtualRuntime::new(1_000_000).unwrap().block_on(async {
        let (_home, domain, github) = presented_unread("unknown-once-a-minute", false);
        let github = Arc::new(github);
        let merger: Arc<dyn PrMerger> = github.clone();
        github.verdicts.lock().unwrap().insert(7, Ok(MergeVerdict::Unknown));
        let mut reads = Reads::default();
        refresh(&*domain, &merger, false, EVERY, &mut reads).await.unwrap();
        assert_eq!(verdict_reads(&github), 1, "a head nobody asked GitHub about is read at once");
        for n in 0..20 {
            change_elsewhere(&domain, n);
            alondra_core::clock::advance(Duration::from_secs(2)).await;
            refresh(&*domain, &merger, false, EVERY, &mut reads).await.unwrap();
        }
        assert_eq!(verdict_reads(&github), 1, "forty seconds of changes read nothing again");
        alondra_core::clock::advance(Duration::from_secs(20)).await;
        change_elsewhere(&domain, 99);
        refresh(&*domain, &merger, false, EVERY, &mut reads).await.unwrap();
        assert_eq!(verdict_reads(&github), 2, "a minute after, the unknown verdict is read again");
        github.verdicts.lock().unwrap().insert(7, Ok(MergeVerdict::mergeable()));
        refresh(&*domain, &merger, true, EVERY, &mut reads).await.unwrap();
        assert_eq!(domain.state().unwrap().merge_verdicts[&alondra_domain_model::PrId::from("pr")].verdict, MergeVerdict::mergeable());
    });
}

// spec: legacy.github-api-limit/one-query-per-repository
/// The loop that keeps the verdicts current reads an unknown verdict again at most once a minute
/// while the domain keeps changing: a change reads only what has no answer for its head.
#[test]
fn the_verdict_loop_reads_an_unknown_verdict_at_most_once_a_minute_while_the_domain_keeps_changing() {
    alondra_core::clock::VirtualRuntime::new(1_000_000).unwrap().block_on(async {
        let (_home, domain, github) = presented_unread("unknown-loop", false);
        let github = Arc::new(github);
        github.verdicts.lock().unwrap().insert(7, Ok(MergeVerdict::Unknown));
        let runtime: Arc<dyn Runtime> = domain.clone();
        let worker = tokio::spawn(run(runtime, github.clone(), EVERY));
        let settle = || async {
            for _ in 0..20 {
                tokio::task::yield_now().await;
            }
        };
        settle().await;
        assert_eq!(verdict_reads(&github), 1, "the loop reads every verdict when it starts");
        for n in 0..25 {
            change_elsewhere(&domain, n);
            settle().await;
            alondra_core::clock::advance(Duration::from_secs(2)).await;
            settle().await;
        }
        assert_eq!(verdict_reads(&github), 1, "fifty seconds of changes read nothing again");
        alondra_core::clock::advance(Duration::from_secs(11)).await;
        change_elsewhere(&domain, 99);
        settle().await;
        assert_eq!(verdict_reads(&github), 2, "a minute after, a change reads the unknown verdict again");
        worker.abort();
    });
}

// spec: legacy.github-api-limit/one-query-per-repository
/// While GitHub's API limit is spent, no verdict is read, not even on the minute, until it resets.
#[test]
fn no_verdict_is_read_while_the_limit_is_spent() {
    alondra_core::clock::VirtualRuntime::new(1_000_000).unwrap().block_on(async {
        let (_home, domain, github) = presented_unread("verdicts-wait-for-the-reset", false);
        let resets = alondra_engine_ports::github::now_secs() + 10 * 60;
        github.verdicts.lock().unwrap().insert(7, Err(GhFailure::RateLimited("API rate limit already exceeded for user ID 1.".into(), Some(resets))));
        let mut reads = Reads::default();
        refresh(&*domain, &github, true, EVERY, &mut reads).await.unwrap();
        assert_eq!(verdict_reads(&github), 1);
        for _ in 0..9 {
            alondra_core::clock::advance(EVERY).await;
            refresh(&*domain, &github, true, EVERY, &mut reads).await.unwrap();
        }
        assert_eq!(verdict_reads(&github), 1, "ten minutes of rounds read nothing while the limit is spent");
        github.verdicts.lock().unwrap().insert(7, Ok(MergeVerdict::mergeable()));
        alondra_core::clock::advance(EVERY + Duration::from_secs(1)).await;
        refresh(&*domain, &github, true, EVERY, &mut reads).await.unwrap();
        assert_eq!(verdict_reads(&github), 2, "once it resets the verdict is read again");
    });
}

/// A limit one GitHub host spent holds only the verdicts of that host's pull requests.
#[test]
fn a_spent_limit_holds_only_the_verdicts_of_its_host() {
    alondra_core::clock::VirtualRuntime::new(1_000_000).unwrap().block_on(async {
        let (_home, domain, github) = presented_unread("verdicts-per-host", false);
        command(&domain, alondra_domain_model::Actor::Agent { agent_id: "a".into() }, "pr-8", alondra_domain_model::Command::RegisterPr {
            task_id: "t".into(), pr_id: "pr-8".into(), host: "git.example.com".into(), repository: "owner/repo".into(),
            number: 8, head: "8".repeat(40), base: "main".into(), allowed_methods: vec![alondra_domain_model::MergeMethod::Squash], branch: None,
        });
        command(&domain, alondra_domain_model::Actor::System, "checked-8", alondra_domain_model::Command::ObservePrAddress { pr_id: "pr-8".into(),
            read: alondra_domain_model::PrRead::Address { repository: "owner/repo".into() }, read_started_at: 1_000,
            verdict: alondra_domain_model::PrAddressVerdict::Confirmed { key: crate::domain_merges::fake_key(8),
                locator: alondra_domain_model::ProviderLocator("PR_8".into()), current_repository: "owner/repo".into(), branch: None } });
        let targets = vec![crate::domain_merges::tests::targets()[0].clone(),
            alondra_domain_model::DeliveryTarget::PullRequest { pr_id: "pr-8".into(), head: "8".repeat(40) }];
        command(&domain, alondra_domain_model::Actor::Agent { agent_id: "a".into() }, "present-both", alondra_domain_model::Command::PresentResult {
            checklist: Vec::new(), attachments: vec![], task_id: "t".into(), interaction_id: "d2".into(), body: "Ready".into(),
            card: alondra_domain_model::CardSpec::delivery("Review the result", &targets, true), targets, is_final: true, nothing_to_review: false,
        });
        let resets = alondra_engine_ports::github::now_secs() + 10 * 60;
        github.verdicts.lock().unwrap().insert(7, Err(GhFailure::RateLimited("API rate limit already exceeded for user ID 1.".into(), Some(resets))));
        let mut reads = Reads::default();
        refresh(&*domain, &github, true, EVERY, &mut reads).await.unwrap();
        alondra_core::clock::advance(EVERY).await;
        refresh(&*domain, &github, true, EVERY, &mut reads).await.unwrap();
        let calls = github.calls.lock().unwrap().clone();
        assert_eq!(calls.iter().filter(|call| call.starts_with("verdicts ")).cloned().collect::<Vec<_>>(), ["verdicts 7 8", "verdicts 8"],
            "the other host's pull request is still read");
    });
}

/// GitHub for the watcher: it says which pull requests each read asked for, alone or together.
#[derive(Default)]
struct Watched {
    alone: std::sync::Mutex<Vec<u64>>,
    together: std::sync::Mutex<Vec<(String, Vec<u64>)>>,
}

impl alondra_engine_ports::github::PrObserver for Watched {
    fn observe<'a>(&'a self, _host: &'a str, _repository: &'a str, number: u64) -> alondra_engine_ports::github::Observed<'a> {
        self.alone.lock().unwrap().push(number);
        Box::pin(async { Err(GhFailure::Unreadable("read alone".into())) })
    }
    fn observe_many<'a>(&'a self, _host: &'a str, repository: &'a str, numbers: &'a [u64]) -> alondra_engine_ports::github::ObservedMany<'a> {
        self.together.lock().unwrap().push((repository.to_owned(), numbers.to_vec()));
        let read = numbers.iter().map(|number| (*number, read_start(), Err(GhFailure::RateLimited("API rate limit already exceeded for user ID 1.".into(), None)))).collect();
        Box::pin(async move { read })
    }
}

// spec: legacy.github-api-limit/one-query-per-repository
/// The watcher's round reads every open pull request of a repository with one read, never one by one.
#[tokio::test]
async fn the_watchers_round_reads_a_repositorys_pull_requests_together() {
    let (_home, domain, _github) = presented_unread("watcher-together", false);
    command(&domain, alondra_domain_model::Actor::Agent { agent_id: "a".into() }, "pr-8", alondra_domain_model::Command::RegisterPr {
        task_id: "t".into(), pr_id: "pr-8".into(), host: "github.com".into(), repository: "owner/repo".into(),
        number: 8, head: "8".repeat(40), base: "main".into(), allowed_methods: vec![alondra_domain_model::MergeMethod::Squash], branch: None,
    });
    let observer = Arc::new(Watched::default());
    let dynamic: Arc<dyn alondra_engine_ports::github::PrObserver> = observer.clone();
    crate::domain_github::reconcile(&*domain, &dynamic, &mut Default::default()).await.unwrap();
    assert_eq!(*observer.together.lock().unwrap(), [("owner/repo".to_owned(), vec![7, 8])]);
    assert!(observer.alone.lock().unwrap().is_empty(), "{:?}", observer.alone.lock().unwrap());
}
