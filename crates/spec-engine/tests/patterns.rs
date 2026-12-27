use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use alondra_spec_engine::matches;

fn answers(pattern: &str, rows: &[(&str, bool)]) {
    for &(path, answer) in rows {
        assert_eq!(matches(pattern, path), answer, "{pattern} against {path}");
    }
}

// spec: spec-engine/patterns/star-stays-in-one-segment [unit]
#[test]
fn a_single_star_matches_inside_one_segment_only() {
    answers(
        "crates/*/Cargo.toml",
        &[("crates/billing/Cargo.toml", true), ("crates/billing/sub/Cargo.toml", false), ("crates/Cargo.toml", false)],
    );
}

// spec: spec-engine/patterns/double-star-crosses-segments [unit]
#[test]
fn a_double_star_matches_any_number_of_whole_segments() {
    answers(
        "crates/billing/**/*.rs",
        &[
            ("crates/billing/lib.rs", true),
            ("crates/billing/src/tax/rates.rs", true),
            ("crates/billing/src/tax/rates.txt", false),
            ("crates/ledger/src/lib.rs", false),
        ],
    );
}

// spec: spec-engine/patterns/trailing-double-star-takes-everything-below [unit]
#[test]
fn a_trailing_double_star_matches_everything_below_the_folder() {
    answers(
        "specs/**",
        &[("specs/billing/boundary.toml", true), ("specs/a", true), ("specs", false), ("specsheet/a", false)],
    );
}

// spec: spec-engine/patterns/literal-pattern-matches-itself [unit]
#[test]
fn a_pattern_without_stars_matches_only_that_path() {
    answers("Cargo.toml", &[("Cargo.toml", true), ("crates/billing/Cargo.toml", false)]);
}

// spec: spec-engine/patterns/literal-pattern-is-compared-whole [unit]
#[test]
fn a_pattern_or_segment_without_stars_is_compared_whole() {
    let path = vec!["a".repeat(1000); 20].join("/");
    let below = format!("**/{path}");
    let (sender, receiver) = mpsc::channel();
    let matched = path.clone();
    thread::spawn(move || {
        let all = (0..100).all(|_| matches(&matched, &matched) && matches(&below, &matched));
        let _ = sender.send(all);
    });
    let answered = receiver.recv_timeout(Duration::from_secs(1)).expect("matching took more than one second");
    assert!(answered, "both patterns match {} letters of path", path.len());
}

// spec: spec-engine/patterns/matching-is-case-sensitive [unit]
#[test]
fn matching_tells_upper_from_lower_case() {
    answers("docs/*.md", &[("docs/README.md", true), ("docs/README.MD", false)]);
}

// spec: spec-engine/patterns/repeated-double-stars-are-one [unit]
#[test]
fn consecutive_double_stars_match_what_one_matches() {
    let rows = [("a/x", true), ("a/b/c/x", true), ("a/b", false)];
    answers("a/**/**/x", &rows);
    answers("a/**/x", &rows);
    let below = [("specs", false), ("specs/a", true), ("specs/a/b", true)];
    answers("specs/**/**", &below);
    answers("specs/**", &below);
}
