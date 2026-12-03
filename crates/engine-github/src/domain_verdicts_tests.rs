use super::*;
use crate::domain_merges::tests::{command, presented_unread, user};
use alondra_engine_ports::github::GhFailure;

const EVERY: Duration = Duration::from_secs(60);

fn verdict_reads(github: &crate::domain_merges::FakeGithub) -> usize {
    github.calls.lock().unwrap().iter().filter(|call| call.starts_with("verdict")).count()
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
        github.verdicts.lock().unwrap().insert(7, Ok(MergeVerdict::Unknown));
        let mut reads = Reads::default();
        refresh(&*domain, &github, false, EVERY, &mut reads).await.unwrap();
        assert_eq!(verdict_reads(&github), 1, "a head nobody asked GitHub about is read at once");
        for n in 0..20 {
            change_elsewhere(&domain, n);
            alondra_core::clock::advance(Duration::from_secs(2)).await;
            refresh(&*domain, &github, false, EVERY, &mut reads).await.unwrap();
        }
        assert_eq!(verdict_reads(&github), 1, "forty seconds of changes read nothing again");
        alondra_core::clock::advance(Duration::from_secs(20)).await;
        change_elsewhere(&domain, 99);
        refresh(&*domain, &github, false, EVERY, &mut reads).await.unwrap();
        assert_eq!(verdict_reads(&github), 2, "a minute after, the unknown verdict is read again");
        github.verdicts.lock().unwrap().insert(7, Ok(MergeVerdict::mergeable()));
        refresh(&*domain, &github, true, EVERY, &mut reads).await.unwrap();
        assert_eq!(domain.state().unwrap().merge_verdicts[&alondra_domain_model::PrId::from("pr")].verdict, MergeVerdict::mergeable());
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
