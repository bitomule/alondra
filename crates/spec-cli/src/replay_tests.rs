use std::collections::BTreeMap;
use std::path::Path;

use alondra_spec_engine::{Files, load};
use anyhow::{Result, bail};
use serde_json::Value;

use super::history::{Commit, History};
use super::{CLEAN, PENDING, SpecCmd, run_with};
use crate::i18n::{Lang, set_for_this_thread};
use crate::test_support::Directory;

const SETTINGS: &str = "format = 1\n\n[specs]\nenabled = true\n";
const BOUNDARY: &str = "id = \"billing\"\nowns = [\"crates/billing/**\"]\n\n[[suite]]\nid = \"unit\"\nrun = [\"true\"]\ntests = [\"crates/billing/tests/*.rs\"]\n";
const REFUNDS: &str = "@spec:billing.refunds
Feature: Refunds return the money

  @id:full @boundary:dependencies
  Scenario: Full refund
    Given a paid order of 30 EUR
    When the order is refunded
    Then the customer receives 30 EUR

  @id:looks-right @judged
  Scenario: The receipt reads well
    Given a refunded order
    Then its receipt reads well
";
const LIB: &str = "crates/billing/src/lib.rs";
const TEST: &str = "crates/billing/tests/full.rs";

#[derive(Clone)]
struct Memory(BTreeMap<String, Vec<u8>>);

impl Files for Memory {
    fn paths(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.0.get(path).cloned()
    }
}

fn base() -> Memory {
    Memory(
        [
            ("alondra.toml", SETTINGS),
            ("specs/billing/boundary.toml", BOUNDARY),
            ("specs/billing/refunds.feature", REFUNDS),
            (LIB, "pub fn refund() {}\n"),
            (TEST, "// spec: billing.refunds/full\n#[test]\nfn refunds_in_full() {\n    assert!(true);\n}\n"),
        ]
        .into_iter()
        .map(|(path, text)| (path.to_owned(), text.as_bytes().to_vec()))
        .collect(),
    )
}

fn edited(from: &Memory, path: &str, text: &str) -> Memory {
    let mut files = from.clone();
    files.0.insert(path.to_owned(), text.as_bytes().to_vec());
    files
}

/// A history held in memory: revisions by name, the commits of the only range it knows, the
/// merge it gives for any two revisions and the commits it says changed any path.
#[derive(Default)]
struct Kept {
    revisions: BTreeMap<String, Memory>,
    commits: Vec<Commit>,
    merged: String,
    changed: Vec<String>,
}

impl History for Kept {
    fn first_parents(&self, _range: &str) -> Result<Vec<Commit>> {
        Ok(self.commits.clone())
    }

    fn resolve(&self, revision: &str) -> Result<String> {
        Ok(revision.to_owned())
    }

    fn files(&self, revision: &str) -> Result<Box<dyn Files>> {
        match self.revisions.get(revision) {
            Some(files) => Ok(Box::new(files.clone())),
            None => bail!("no revision {revision}"),
        }
    }

    fn merged(&self, _ours: &str, _theirs: &str) -> Result<String> {
        Ok(self.merged.clone())
    }

    fn changed(&self, _path: &str, _limit: usize) -> Result<Vec<String>> {
        Ok(self.changed.clone())
    }
}

fn commit(id: &str, parent: &str, title: &str) -> Commit {
    Commit { id: id.to_owned(), parent: parent.to_owned(), title: title.to_owned() }
}

fn three_commits() -> Kept {
    let first = base();
    let second = edited(&first, LIB, "pub fn refund() { todo!() }\n");
    let third = edited(&second, TEST, "// spec: billing.refunds/full\n#[test]\nfn refunds_in_full() {\n    assert!(false);\n}\n");
    Kept {
        revisions: [("c0".to_owned(), first), ("c1".to_owned(), second), ("c2".to_owned(), third)].into(),
        commits: vec![commit("c1", "c0", "Refund for real"), commit("c2", "c1", "Expect a failure")],
        ..Kept::default()
    }
}

fn run(root: &Path, paths: Vec<String>, command: SpecCmd, json: bool, history: &dyn History) -> (i32, String) {
    set_for_this_thread(Lang::En);
    let mut out = vec![];
    let code = run_with(root, paths, command, json, &mut out, history).unwrap();
    (code, String::from_utf8(out).unwrap())
}

fn replayed(json: bool) -> (i32, String) {
    let root = Directory::new();
    run(&root, vec![], SpecCmd::Replay { range: Some("c0..c2".to_owned()), merge: None }, json, &three_commits())
}

// spec: spec-cli/replay/replay-counts-each-commit
#[test]
fn a_replay_counts_direct_and_collateral_re_opens_of_each_commit() {
    let (code, out) = replayed(false);

    assert_eq!(code, CLEAN);
    assert!(out.contains("c1  direct 0, collateral 3  Refund for real"), "{out}");
    assert!(out.contains("c2  direct 3, collateral 1  Expect a failure"), "{out}");
    assert!(out.contains("Re-opened: 7 (direct 3, collateral 4)"), "{out}");
    let after = |title: &str| -> Vec<String> { out.lines().skip_while(|line| !line.starts_with(title)).skip(1).take_while(|line| line.starts_with("  ")).map(|line| line.split_whitespace().collect::<Vec<_>>().join(" ")).collect() };
    let mut kinds = after("Re-opened:");
    kinds.sort();
    assert_eq!(kinds, ["adequate direct 1, collateral 0", "judged direct 0, collateral 2", "passes direct 1, collateral 1", "reference direct 0, collateral 0", "suite direct 1, collateral 1"], "{out}");
    let causes = after("Collateral re-opens by what changed:");
    assert_eq!(causes[0], "owned 3", "{out}");
    assert!(causes.iter().all(|line| line.split(' ').nth(1).is_some_and(|count| count.parse::<usize>().is_ok())), "{out}");
}

// spec: spec-cli/replay/replay-counts-each-commit
#[test]
fn a_replay_as_json_lists_each_re_open_with_what_changed() {
    let (_, out) = replayed(true);
    let replay: Value = serde_json::from_str(&out).unwrap();

    assert_eq!(replay["totals"]["direct"], 3);
    assert_eq!(replay["totals"]["collateral"], 4);
    assert_eq!(replay["totals"]["kinds"]["passes"]["collateral"], 1);
    assert_eq!(replay["totals"]["collateral_causes"]["owned"], 3);
    let first = &replay["commits"][0]["reopened"];
    let suite = first.as_array().unwrap().iter().find(|item| item["subject"] == "billing/unit").unwrap();
    assert_eq!(suite["reach"], "collateral");
    assert_eq!(suite["changes"][0]["name"], LIB);
    assert_eq!(suite["changes"][0]["through"], "billing");
}

// spec: spec-cli/replay/replay-a-merge
#[test]
fn a_replayed_merge_lists_what_neither_side_covers() {
    let base = base();
    let ours = edited(&base, LIB, "pub fn refund() { todo!() }\n");
    let theirs = edited(&base, TEST, "// spec: billing.refunds/full\n#[test]\nfn refunds_in_full() {\n    assert!(false);\n}\n");
    let merged = edited(&ours, TEST, "// spec: billing.refunds/full\n#[test]\nfn refunds_in_full() {\n    assert!(false);\n}\n");
    let history = Kept {
        revisions: [("ours".to_owned(), ours), ("theirs".to_owned(), theirs), ("merged".to_owned(), merged)].into(),
        merged: "merged".to_owned(),
        ..Kept::default()
    };
    let root = Directory::new();

    let (code, out) = run(&root, vec![], SpecCmd::Replay { range: None, merge: Some(vec!["ours".to_owned(), "theirs".to_owned()]) }, true, &history);

    assert_eq!(code, CLEAN);
    let replay: Value = serde_json::from_str(&out).unwrap();
    let suite = replay["items"].as_array().unwrap().iter().find(|item| item["subject"] == "billing/unit").unwrap();
    assert_eq!(suite["reopened"], true);
    assert_eq!(suite["ours"]["reach"], "direct");
    assert_eq!(suite["theirs"]["reach"], "collateral");
    assert_eq!(suite["reach"], "collateral");
    assert_eq!(replay["neither"]["kinds"]["suite"]["collateral"], 1);
}

/// A checkout on disk holding `now`, whose ledger recorded the suite at `recorded`.
fn checkout(recorded: &Memory, now: &Memory) -> (Directory, Vec<String>) {
    let root = Directory::new();
    let entry = load(recorded).unwrap().suite_passed("billing", "unit").unwrap();
    let mut files = now.0.clone();
    files.insert(entry.path, entry.bytes);
    for (path, bytes) in &files {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }
    (root, files.keys().cloned().collect())
}

// spec: spec-cli/replay/why-names-the-change
#[test]
fn validate_why_names_the_file_that_made_a_suite_stale() {
    let recorded = base();
    let now = edited(&recorded, LIB, "pub fn refund() { todo!() }\n");
    let (root, paths) = checkout(&recorded, &now);
    let history = Kept { revisions: [("HEAD".to_owned(), now.clone()), ("c7".to_owned(), recorded)].into(), changed: vec!["c7".to_owned()], ..Kept::default() };

    let (code, out) = run(&root, paths, SpecCmd::Validate { junit: None, why: true, base: None }, false, &history);

    assert_eq!(code, PENDING);
    assert!(out.contains("stale      suite      billing/unit\n    why, since c7:\n      changed owned crates/billing/src/lib.rs (through billing)\n"), "{out}");
}

// spec: spec-cli/replay/why-names-the-change
#[test]
fn validate_why_as_json_adds_the_changes_to_the_report() {
    let recorded = base();
    let now = edited(&recorded, LIB, "pub fn refund() { todo!() }\n");
    let (root, paths) = checkout(&recorded, &now);
    let history = Kept { revisions: [("HEAD".to_owned(), now.clone()), ("c7".to_owned(), recorded)].into(), changed: vec!["c7".to_owned()], ..Kept::default() };

    let (_, out) = run(&root, paths, SpecCmd::Validate { junit: None, why: true, base: None }, true, &history);

    let report: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(report["status"], "pending");
    let why = report["why"].as_array().unwrap().iter().find(|why| why["subject"] == "billing/unit").unwrap();
    assert_eq!(why["baseline"], "c7");
    assert_eq!(why["changes"][0]["role"], "owned");
    assert_eq!(why["changes"][0]["name"], LIB);
}

// spec: spec-cli/replay/why-without-a-recorded-state
#[test]
fn validate_why_says_so_when_no_commit_holds_the_recorded_fingerprint() {
    let recorded = base();
    let now = edited(&recorded, LIB, "pub fn refund() { todo!() }\n");
    let (root, paths) = checkout(&recorded, &now);
    let history = Kept { revisions: [("HEAD".to_owned(), now)].into(), ..Kept::default() };

    let (_, out) = run(&root, paths, SpecCmd::Validate { junit: None, why: true, base: None }, false, &history);

    assert!(out.contains("stale      suite      billing/unit\n    why: no commit searched holds a fingerprint the ledger recorded\n"), "{out}");
}
