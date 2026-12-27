//! The views suite of the component `github-reads`: the line the apps show while GitHub limits reads.
use super::*;
use alondra_engine_ports::github_limit::{Budget, GithubPause, RateLimit, resumes_at};
use alondra_foundation::clock::{self, VirtualRuntime};
use std::time::Duration;

/// Tue, 01 Dec 2026 10:30:00 GMT, when GitHub refused a call for its primary limit.
const REFUSED_AT: i64 = 1_796_121_000_000;
/// 10:50 GMT, GitHub's reset: 16:20 on the clock of a Mac in India.
const RESET: i64 = REFUSED_AT + 20 * 60_000;
const MAC_ZONE: &str = "Asia/Kolkata";

fn home_status(live: &LiveSnapshot, lang: Lang) -> alondra_view_model::Status {
    render(&fixture(), live, Client::Ios, lang, "home", "").status
}

/// The pause every call to GitHub keeps, after GitHub refused one for its primary limit until `RESET`.
fn refused() -> GithubPause {
    let pause = GithubPause::default();
    pause.refused(RateLimit { resumes: Some(RESET), ..RateLimit::primary("API rate limit already exceeded for user ID 1.") }, Budget::Graphql);
    pause
}

/// The home header as the daemon builds it from `pause` now.
fn header(pause: &GithubPause, lang: Lang) -> alondra_view_model::Status {
    let live = LiveSnapshot { github_limited_until: resumes_at(pause.current(), clock::now_millis(), lang == Lang::Es), ..LiveSnapshot::default() };
    home_status(&live, lang)
}

/// Runs the test `name` of this module again in a process whose clock is on `MAC_ZONE`.
fn on_the_macs_zone(name: &str) {
    let module = module_path!().split_once("::").map_or(module_path!(), |(_, module)| module);
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([&format!("{module}::{name}"), "--exact", "--test-threads=1"]).env("TZ", MAC_ZONE).output().unwrap();
    let out = String::from_utf8_lossy(&child.stdout);
    assert!(child.status.success() && out.contains("1 passed"), "{out}{}", String::from_utf8_lossy(&child.stderr));
}

// spec: github-reads/status-line/line-during-the-limit [unit]
#[test]
fn the_header_says_until_when_github_limits_reads_on_the_macs_clock_and_no_card_comes_with_it() {
    if std::env::var("TZ").as_deref() != Ok(MAC_ZONE) {
        return on_the_macs_zone("the_header_says_until_when_github_limits_reads_on_the_macs_clock_and_no_card_comes_with_it");
    }
    VirtualRuntime::new(REFUSED_AT).unwrap().block_on(async {
        let pause = refused();
        let line = |lang| header(&pause, lang).github_limit.expect("a line while GitHub limits reads");
        let (es, en) = (line(Lang::Es), line(Lang::En));
        assert_eq!((es.text.as_str(), en.text.as_str()), ("GitHub limita las lecturas hasta las 16:20", "GitHub limits reads until 16:20"));
        assert_eq!((es.tone, es.action), (Tone::Warning, None));
        assert_eq!(header(&pause, Lang::En).badge, home_status(&LiveSnapshot::default(), Lang::En).badge, "the limit adds no card to the inbox");
    });
}

// spec: github-reads/status-line/line-goes-at-the-reset [unit]
#[test]
fn the_line_goes_once_github_lets_calls_through() {
    VirtualRuntime::new(REFUSED_AT).unwrap().block_on(async {
        let pause = refused();
        assert!(header(&pause, Lang::En).github_limit.is_some(), "the line while GitHub limits reads");
        clock::advance(Duration::from_millis((RESET - REFUSED_AT) as u64)).await;
        for lang in [Lang::Es, Lang::En] {
            let status = header(&pause, lang);
            assert_eq!(status.github_limit, None);
            assert!(!serde_json::to_string(&status).unwrap().contains("GitHub"), "the header no longer mentions GitHub");
        }
    });
}
