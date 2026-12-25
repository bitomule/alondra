// implements: antigravity
use alondra_core::clock::{self, Instant};
use alondra_scenarios::checkpoint::{Files, SentPush, compare, normalize, settled};
use serde_json::json;
use std::time::Duration;

#[test]
fn what_changes_from_run_to_run_is_masked_and_the_instants_are_kept() {
    let mut view = json!({"data_epoch": "abc", "sections": [{"version": "v1", "title": "Inbox", "at": "2026-11-15T09:00:25.000+00:00"}]});
    normalize(&mut view, "/tmp/sc-x");
    assert_eq!(view, json!({"data_epoch": "<data_epoch>", "sections": [{"version": "<version>", "title": "Inbox", "at": "2026-11-15T09:00:25.000+00:00"}]}));
}

#[test]
fn the_ids_the_daemon_draws_and_the_revision_of_a_row_are_masked() {
    let mut view = json!({"id": "pause:sdk-acee27f00e56b821@19~t1", "next": "clear_completed:view@25", "mail": "ana@example.com"});
    normalize(&mut view, "/tmp/sc-x");
    assert_eq!(view, json!({"id": "pause:<node>@<revision>~t1", "next": "clear_completed:view@<revision>", "mail": "ana@example.com"}));
}

#[test]
fn the_revision_that_ends_the_id_of_a_host_lost_card_is_masked() {
    let mut view = json!({"id": "ans:host-lost-t1-46@19", "card": "host-lost-t1-44", "ask": "host-lost-t1"});
    normalize(&mut view, "/tmp/sc-x");
    assert_eq!(view, json!({"id": "ans:host-lost-t1-<revision>@<revision>", "card": "host-lost-t1-<revision>", "ask": "host-lost-t1"}));
}

#[test]
fn the_folder_a_scenario_runs_in_is_masked_in_the_paths_inside_it() {
    let mut view = json!({"worktrees": ["/private/tmp/ac.51558/sc-76HnHk/repos/t1/.claude/worktrees/t1"]});
    normalize(&mut view, "/private/tmp/ac.51558/sc-76HnHk");
    assert_eq!(view, json!({"worktrees": ["<scenario>/repos/t1/.claude/worktrees/t1"]}));
}

#[test]
fn a_difference_names_the_file_and_the_lines() {
    let accepted = Files::from([("home.ios.es.json".to_owned(), "a\nb\n".to_owned())]);
    let found = Files::from([("home.ios.es.json".to_owned(), "a\nc\n".to_owned())]);
    let differences = compare(&accepted, &found);
    assert_eq!(differences["home.ios.es.json"], "line 2:\n- b\n+ c\n");
    assert!(compare(&accepted, &accepted).is_empty());
}

fn card(at: Instant, id: &str) -> SentPush {
    SentPush { at, device: "phone".into(), delivery: "alert", with_sound: true, payload: json!({"alondra": {"card": id}, "aps": {"alert": {"title": id}}}) }
}

fn notice(at: Instant, body: &str) -> SentPush {
    SentPush { payload: json!({"alondra": {}, "aps": {"alert": {"title": "Alondra", "body": body}}}), ..card(at, "") }
}

#[test]
fn a_card_and_a_notice_sent_at_one_instant_read_the_same_whichever_went_first() {
    let now = clock::instant();
    let (sign_in, no_account) = (card(now, "sign-in"), notice(now, "no account"));
    let expected = vec![&sign_in, &no_account];
    assert_eq!(settled(&[sign_in.clone(), no_account.clone()]), expected);
    assert_eq!(settled(&[no_account.clone(), sign_in.clone()]), expected);
    assert_eq!(settled(std::slice::from_ref(&no_account)), [&no_account], "a missing alert is still missed");
}

#[test]
fn alerts_sent_at_different_instants_keep_their_order() {
    let now = clock::instant();
    let sent = [notice(now, "no account"), card(now + Duration::from_secs(1), "sign-in")];
    assert_eq!(settled(&sent), [&sent[0], &sent[1]]);
}

#[test]
fn the_cards_and_the_notices_of_one_instant_each_keep_their_own_order() {
    let now = clock::instant();
    let sent = [notice(now, "z"), card(now, "z"), notice(now, "a"), card(now, "a")];
    assert_eq!(settled(&sent), [&sent[1], &sent[3], &sent[0], &sent[2]]);
}
