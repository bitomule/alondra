//! The views suite of the component `github-reads`: the line the apps show while GitHub limits reads.
use super::*;

fn home_status(live: &LiveSnapshot, lang: Lang) -> alondra_view_model::Status {
    render(&fixture(), live, Client::Ios, lang, "home", "").status
}

// spec: github-reads.status-line/line-during-the-limit
#[test]
fn the_header_says_until_when_github_limits_reads_and_no_card_comes_with_it() {
    let limited = LiveSnapshot { github_limited_until: Some("16:20".into()), ..LiveSnapshot::default() };
    let line = |lang| home_status(&limited, lang).github_limit.expect("a line while GitHub limits reads");
    let (es, en) = (line(Lang::Es), line(Lang::En));
    assert_eq!((es.text.as_str(), en.text.as_str()), ("GitHub limita las lecturas hasta las 16:20", "GitHub limits reads until 16:20"));
    assert_eq!((es.tone, es.action), (Tone::Warning, None));
    let state = fixture();
    let cards = |live: &LiveSnapshot| render(&state, live, Client::Ios, Lang::En, "home", "").status.badge;
    assert_eq!(cards(&limited), cards(&LiveSnapshot::default()), "the limit adds no card to the inbox");
}

// spec: github-reads.status-line/line-goes-at-the-reset
#[test]
fn the_line_goes_once_github_lets_calls_through() {
    for lang in [Lang::Es, Lang::En] {
        let status = home_status(&LiveSnapshot::default(), lang);
        assert_eq!(status.github_limit, None);
        assert!(!serde_json::to_string(&status).unwrap().contains("GitHub"), "the header no longer mentions GitHub");
    }
}
