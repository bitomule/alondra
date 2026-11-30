//! Every case of `cases/`, each one a test of its own: `--test_arg=<case>` runs the ones whose name
//! contains it, and the shards Bazel asks for split the rest by the seconds `cases/seconds.tsv`
//! measured for each case.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn cases_root() -> PathBuf {
    let runfiles = PathBuf::from(std::env::var_os("TEST_SRCDIR").expect("Bazel runfiles root"));
    let workspace = std::env::var_os("TEST_WORKSPACE").expect("Bazel workspace");
    runfiles.join(workspace).join(env!("SCENARIO_CASES"))
}

fn measured(root: &Path) -> BTreeMap<String, f64> {
    let text = std::fs::read_to_string(root.join("seconds.tsv")).expect("cases/seconds.tsv is readable");
    text.lines()
        .filter(|line| !line.is_empty())
        .map(|line| {
            let (name, seconds) = line.split_once('\t').unwrap_or_else(|| panic!("cases/seconds.tsv: `{line}` is not `case<TAB>seconds`"));
            (name.to_owned(), seconds.parse().unwrap_or_else(|_| panic!("cases/seconds.tsv: `{seconds}` is not a number of seconds")))
        })
        .collect()
}

/// The shard each case runs in: the longest first, each to the shard with the fewest seconds so far.
/// `Err` says what to change when the table and the cases differ, or when a shard would wait longer
/// than the longest case.
fn shards_of(names: &[String], seconds: &BTreeMap<String, f64>, shards: usize) -> Result<BTreeMap<String, usize>, String> {
    let missing: Vec<&str> = names.iter().filter(|name| !seconds.contains_key(*name)).map(String::as_str).collect();
    let stale: Vec<&str> = seconds.keys().filter(|name| !names.contains(name)).map(String::as_str).collect();
    if !missing.is_empty() || !stale.is_empty() {
        return Err(format!(
            "crates/scenarios/cases/seconds.tsv does not list the cases: add {missing:?} with the seconds of their `ok (N s)` line, remove {stale:?}"
        ));
    }
    let mut longest_first: Vec<(&String, f64)> = names.iter().map(|name| (name, seconds[name])).collect();
    longest_first.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let mut load = vec![0.0_f64; shards];
    let mut placed = BTreeMap::new();
    for (name, took) in &longest_first {
        let lightest = (0..shards).min_by(|a, b| load[*a].total_cmp(&load[*b]).then(a.cmp(b))).expect("at least one shard");
        load[lightest] += took;
        placed.insert((*name).clone(), lightest);
    }
    let longest_case = longest_first.first().map_or(0.0, |case| case.1);
    let heaviest = load.iter().copied().fold(0.0, f64::max);
    if heaviest > longest_case {
        return Err(format!(
            "{shards} shards put {heaviest:.1} s in one shard, more than the longest case ({longest_case:.1} s): raise shard_count in crates/scenarios/BUILD.bazel"
        ));
    }
    if load.iter().any(|seconds| *seconds == 0.0) {
        return Err(format!("{shards} shards leave one with no case: lower shard_count in crates/scenarios/BUILD.bazel"));
    }
    Ok(placed)
}

fn main() {
    let filters: Vec<String> = std::env::args().skip(1).filter(|argument| !argument.starts_with("--")).collect();
    let shard: usize = std::env::var("TEST_SHARD_INDEX").ok().and_then(|value| value.parse().ok()).unwrap_or(0);
    let shards: usize = std::env::var("TEST_TOTAL_SHARDS").ok().and_then(|value| value.parse().ok()).unwrap_or(1);
    if let Some(status) = std::env::var_os("TEST_SHARD_STATUS_FILE") {
        let _ = std::fs::write(status, "");
    }
    let root = cases_root();
    let cases = alondra_scenarios::cases(&root).expect("the cases folder is readable");
    assert!(!cases.is_empty(), "there is no scenario in {}", root.display());
    let names: Vec<String> = cases.iter().map(|case| case.file_name().expect("a case has a name").to_string_lossy().into_owned()).collect();
    let placed = if filters.is_empty() && shards > 1 {
        match shards_of(&names, &measured(&root), shards) {
            Ok(placed) => Some(placed),
            Err(problem) => {
                println!("{problem}");
                std::process::exit(1);
            }
        }
    } else {
        None
    };
    let mut failed = Vec::new();
    for (index, (case, name)) in cases.iter().zip(&names).enumerate() {
        let mine = match &placed {
            Some(placed) => placed[name] == shard,
            None => index % shards == shard && (filters.is_empty() || filters.iter().any(|filter| name.contains(filter.as_str()))),
        };
        if !mine {
            continue;
        }
        let started = std::time::Instant::now();
        match alondra_scenarios::check(case) {
            Ok(outcome) => println!("scenario {name} ... ok ({:.2} s)\n{}", started.elapsed().as_secs_f64(), outcome.timings.line()),
            Err(error) => {
                println!("scenario {name} ... FAILED ({:.2} s)\n{error}", started.elapsed().as_secs_f64());
                failed.push(name.clone());
            }
        }
    }
    if !failed.is_empty() {
        println!("\nfailed: {}", failed.join(", "));
        std::process::exit(1);
    }
}
