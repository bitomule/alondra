// implements: program-updates
use std::collections::VecDeque;

use super::super::{from_source, programs_after, Waited};
use super::*;

fn row(program: &str, version: &str, state: &str) -> Value {
    json!({"program": program, "version": version, "state": state})
}

fn with(mut row: Value, fields: Value) -> Value {
    row.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
    row
}

/// Runs the command against a daemon that answers `answers` in order, and gives the lines it printed
/// and what it asked.
fn run(check: bool, lang: Lang, answers: Vec<Vec<Value>>) -> (Vec<String>, Vec<Value>) {
    let mut answers: VecDeque<Value> = answers.into_iter().map(|rows| json!({"programs": {"programs": rows}})).collect();
    let (mut said, mut asked) = (vec![], vec![]);
    Daemon { ask: |action: Value| { asked.push(action); answers.pop_front() }, pause: |_: Duration| {} }.bring(check, lang, &mut |line| said.push(line));
    assert!(answers.is_empty(), "every answer is read: {answers:?}");
    (said, asked)
}

fn actions(asked: &[Value]) -> Vec<String> {
    asked.iter().filter(|action| action["action"] != "status")
        .map(|action| format!("{} {}", action["action"].as_str().unwrap(), action["program"].as_str().unwrap_or_default()).trim().to_owned())
        .collect()
}

// spec: program-updates/command/one-line-each [unit]
#[test]
fn every_installed_program_has_its_line() {
    let claude = || with(row("claude", "2.1.354", "available"), json!({"available": "2.1.358"}));
    let codex = || row("codex", "0.180.0", "up_to_date");
    let done = with(row("claude", "2.1.358", "up_to_date"), json!({"outcome": {"kind": "updated", "from": "2.1.354", "to": "2.1.358"}}));
    let (said, asked) = run(false, Lang::Es, vec![
        vec![claude(), codex()],
        vec![with(claude(), json!({"state": "installing"})), codex()],
        vec![done, codex()],
    ]);
    assert_eq!(said, ["Claude Code: actualizado de la 2.1.354 a la 2.1.358", "Codex: la 0.180.0 está al día"]);
    assert_eq!(actions(&asked), ["check_now", "update claude"]);
}

// spec: program-updates/command/alondra-first [unit]
#[test]
fn the_programs_are_left_to_the_daemon_that_runs_the_new_alondra() {
    for (outcome, brought) in [
        (Waited::Running, true),
        (Waited::Stale("0.1.0".into()), false),
        (Waited::Unreachable, false),
    ] {
        let (mut ran, mut said) = (false, vec![]);
        programs_after(&outcome, || ran = true, &mut |line| said.push(line));
        assert_eq!((ran, said.is_empty()), (brought, brought), "{outcome:?}");
    }
}

// spec: program-updates/command/alondra-from-source [unit]
#[test]
fn an_alondra_from_its_source_still_updates_the_programs() {
    let (mut said, mut brought) = (vec![], false);
    from_source(std::path::Path::new("/Users/ana/alondra"), || brought = true, &mut |line| said.push(line));
    assert!(brought && said[0].contains("make install"), "{said:?}");
}

// spec: program-updates/command/does-not-wait-for-turns [unit]
#[test]
fn an_update_that_waits_for_turns_is_left_waiting() {
    let codex = || with(row("codex", "0.163.0", "available"), json!({"available": "0.180.0"}));
    let waiting = with(codex(), json!({"state": "waiting", "turns": 2}));
    let (said, asked) = run(false, Lang::En, vec![vec![codex()], vec![waiting]]);
    assert_eq!(said, ["Codex: 0.180.0 will be installed when 2 turns end"]);
    assert_eq!(asked.len(), 2, "nothing is looked at again while the turns go on");
}

// spec: program-updates/command/one-fails-the-others-go-on [unit]
#[test]
fn a_program_that_fails_does_not_stop_the_others() {
    let claude = || with(row("claude", "2.1.354", "available"), json!({"available": "2.1.358"}));
    let codex = || with(row("codex", "0.163.0", "available"), json!({"available": "0.180.0"}));
    let failed = with(claude(), json!({"outcome": {"kind": "updater_failed", "line": "Updates are disabled"}}));
    let updated = with(row("codex", "0.180.0", "up_to_date"), json!({"outcome": {"kind": "updated", "from": "0.163.0", "to": "0.180.0"}}));
    let (said, asked) = run(false, Lang::En, vec![vec![claude(), codex()], vec![failed.clone(), codex()], vec![failed, updated]]);
    assert_eq!(said, ["Claude Code: not updated: Updates are disabled", "Codex: updated from 0.163.0 to 0.180.0"]);
    assert_eq!(actions(&asked), ["check_now", "update claude", "update codex"]);
}

// spec: program-updates/command/check-installs-nothing [unit]
// spec: program-updates/copies/minimum-is-not-up-to-date [unit]
#[test]
fn only_looking_installs_nothing() {
    let rows = || vec![
        with(row("claude", "2.1.333", "available"), json!({"available": "2.1.358"})),
        with(row("codex", "0.163.0", "available"), json!({"available": "0.180.0"})),
    ];
    let (said, asked) = run(true, Lang::En, vec![rows()]);
    assert_eq!(said, ["Claude Code: 2.1.333; 2.1.358 is available", "Codex: 0.163.0; 0.180.0 is available"]);
    assert_eq!(actions(&asked), ["check_now"]);
    let (said, _) = run(true, Lang::Es, vec![rows()]);
    assert!(said.iter().all(|line| !line.contains("al día")), "{said:?}");
}

// spec: program-updates/copies/unknown-newest-is-not-up-to-date [unit]
#[test]
fn an_unknown_newest_version_is_said_as_such() {
    for (lang, line) in [
        (Lang::En, "Codex: 0.163.0; can't tell the newest version"),
        (Lang::Es, "Codex: 0.163.0; no se puede saber la última versión"),
    ] {
        let (said, asked) = run(false, lang, vec![vec![row("codex", "0.163.0", "unknown_newest")]]);
        assert_eq!(said, [line]);
        assert_eq!(actions(&asked), ["check_now"]);
    }
}

// spec: program-updates/command/service-does-not-answer [unit]
#[test]
fn a_daemon_that_does_not_answer_leaves_the_programs_alone() {
    let (said, asked) = run(false, Lang::En, vec![]);
    assert_eq!(actions(&asked), ["check_now"]);
    assert_eq!(said, ["The programs were not updated because Alondra's service does not answer: run \"alondra doctor\""]);
}
