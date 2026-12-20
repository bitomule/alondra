// implements: github-reads
//! What following pull requests costs: every hour the daemon log says how many calls GitHub got,
//! from which part of the daemon, how many per pull request it follows, and which pull requests
//! the calls named most.
use alondra_core::clock;
use alondra_engine_ports::Runtime;
use alondra_engine_ports::github_limit::{CallCount, GithubCalls};
use std::sync::Arc;
use std::time::Duration;

const HOUR: Duration = Duration::from_secs(3600);

const MOST_ASKED: usize = 3;

/// The line of one hour: the calls by part of the daemon, busiest first, the pull requests
/// followed, and the pull requests the calls named most.
pub fn hourly_line(calls: &CallCount, followed: usize) -> String {
    let total: u64 = calls.by_origin.values().sum();
    let mut parts: Vec<_> = calls.by_origin.iter().filter(|(_, count)| **count > 0).collect();
    parts.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    let parts: Vec<String> = parts.iter().map(|(origin, count)| format!("{} {count}", origin.name())).collect();
    let parts = if parts.is_empty() { String::new() } else { format!(" ({})", parts.join(", ")) };
    let free = if calls.not_modified == 0 { String::new() } else { format!(", {} more answered 304 at no cost", calls.not_modified) };
    let each = if followed == 0 { String::new() } else { format!(", {:.1} calls per pull request", total as f64 / followed as f64) };
    let noun = if followed == 1 { "pull request" } else { "pull requests" };
    let mut asked: Vec<_> = calls.by_pr.iter().collect();
    asked.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    let asked: Vec<String> = asked.iter().take(MOST_ASKED).map(|((repository, number), count)| format!("{repository}#{number} {count}")).collect();
    let asked = if asked.is_empty() { String::new() } else { format!("; most asked about: {}", asked.join(", ")) };
    format!("GitHub calls in the last hour: {total}{parts}{free}; {followed} {noun} followed{each}{asked}")
}

/// Writes the hour's line to the daemon log every hour, until the daemon stops.
pub async fn run(domain: Arc<dyn Runtime>, calls: &'static GithubCalls) {
    write_hourly(domain, calls, |line| log!("{line}")).await;
}

/// Gives `write` the line of each hour that ends.
pub async fn write_hourly(domain: Arc<dyn Runtime>, calls: &GithubCalls, write: impl Fn(String)) {
    let mut hour = clock::interval(HOUR);
    hour.set_missed_tick_behavior(clock::MissedTickBehavior::Delay);
    hour.tick().await;
    loop {
        hour.tick().await;
        let followed = alondra_engine_ports::github::followed(&domain.state()).len();
        write(hourly_line(&calls.take(), followed));
    }
}
