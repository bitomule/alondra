//! The views suite of an accepted pull request that could not be brought up to date: what its task says
//! and the button it offers.
use super::*;
use alondra_domain_model::{Actor, Command, MergeMethod, UpdateObstacle};
use alondra_view_model::live::LiveFailedUpdate;

fn accepted() -> DomainState {
    let mut state = presented_pr();
    let command = Command::AuthorizeMerge { authorization_id: "auth".into(), presentation_id: "d".into(), pr_id: "pr".into(),
        expected_head: "head1".into(), method: MergeMethod::Squash, despite_pending_message: false };
    let envelope = alondra_domain_model::CommandEnvelope { protocol_version: 2, data_epoch: state.data_epoch.clone(),
        command_id: "accept".into(), expected_revision: state.revision, command };
    state.seed_mergeable_for_presented(&envelope.command);
    state.execute(&Actor::User { user_id: "u".into() }, &envelope).unwrap();
    state
}

fn failed(why: UpdateObstacle) -> LiveSnapshot {
    let mut live = LiveSnapshot::default();
    live.failed_updates.insert("pr".into(), LiveFailedUpdate { base: "main".into(), tries: 2, of: 6, why });
    live
}

fn git_said() -> UpdateObstacle {
    UpdateObstacle::Said { error: "git fetch failed: could not read from remote".into() }
}

fn notices(view: &View) -> Vec<String> {
    view.sections.iter().flat_map(|section| &section.items).filter_map(|item| match item {
        Item::Notice(notice) => Some(notice.text.clone()),
        _ => None,
    }).collect()
}

fn retry(view: &View) -> Option<Action> {
    view.sections.iter().flat_map(|section| &section.items).filter_map(|item| match item {
        Item::Actions(bar) => Some(&bar.actions),
        _ => None,
    }).flatten().find(|action| action.id.starts_with("merge:")).cloned()
}

// spec: merge-queue/queue/a-task-whose-accepted-pull-request-could-not-be-brought-up-to-date-says-why-and-offers-to-try-again [unit]
#[test]
fn the_task_says_which_try_failed_and_why_and_offers_retry_on_every_client() {
    let (state, live) = (accepted(), failed(git_said()));
    let number = state.pull_requests[&"pr".into()].number;
    for client in [Client::Ios, Client::Mac, Client::Tui] {
        for (lang, said, button) in [
            (Lang::En, format!("PR #{number} could not be brought up to date with main (try 2 of 6): git fetch failed: could not read from remote."), "Retry"),
            (Lang::Es, format!("La PR #{number} no se pudo poner al día con main (intento 2 de 6): git fetch failed: could not read from remote."), "Reintentar"),
        ] {
            let view = render(&state, &live, client, lang, "task:t", "");
            let notices = notices(&view);
            assert!(notices.iter().any(|text| text.starts_with(&said)), "{client:?} {lang:?}: {notices:?}");
            let retry = retry(&view).unwrap_or_else(|| panic!("{client:?} {lang:?}: the task offers to try again"));
            assert_eq!((retry.label.as_str(), retry.enabled, retry.option_id.as_deref()), (button, true, Some("squash")));
        }
    }
}

// spec: merge-queue/queue/a-task-whose-accepted-pull-request-could-not-be-brought-up-to-date-says-why-and-offers-to-try-again [unit]
#[test]
fn a_failed_update_adds_no_card_and_no_failure_leaves_the_task_as_it_was() {
    let state = accepted();
    for client in [Client::Ios, Client::Mac, Client::Tui] {
        let home = |live: &LiveSnapshot| {
            let key = if client == Client::Mac { "sidebar" } else { "home" };
            let view = render(&state, live, client, Lang::Es, key, "");
            let cards = view.sections.into_iter().flat_map(|section| section.items).filter(|item| matches!(item, Item::Card(_))).collect::<Vec<_>>();
            (cards, view.status.badge)
        };
        assert_eq!(home(&failed(git_said())), home(&LiveSnapshot::default()), "{client:?}");
        let quiet = render(&state, &LiveSnapshot::default(), client, Lang::Es, "task:t", "");
        assert!(retry(&quiet).is_none() && notices(&quiet).is_empty(), "{client:?}");
    }
}

#[test]
fn every_reason_of_alondra_itself_is_said_in_the_language_of_the_reader() {
    let state = accepted();
    for (why, said) in [
        (UpdateObstacle::NoWorktree { error: None }, "la tarea no tiene worktree propio"),
        (UpdateObstacle::NoWorktree { error: Some("disk full".into()) }, "no se pudo volver a crear su worktree: disk full"),
        (UpdateObstacle::BaseUnread { error: "down".into() }, "no se pudo leer la rama principal: down"),
        (UpdateObstacle::TooLong, "preparar la actualización tardó demasiado"),
        (UpdateObstacle::LedgerUnread { head: "head1".into(), error: "down".into() }, "no se pudieron leer sus resultados de validación: down"),
    ] {
        let notices = notices(&render(&state, &failed(why), Client::Ios, Lang::Es, "task:t", ""));
        assert!(notices[0].contains(said), "{notices:?}");
    }
}

#[test]
fn the_task_with_a_failed_update_matches_goldens() {
    let (state, live) = (accepted(), failed(git_said()));
    for (client, lang, filename, expected) in [
        (Client::Ios, Lang::En, "task-update-failed-ios.json", include_str!("../../../fixtures/views/cards/task-update-failed-ios.json")),
        (Client::Ios, Lang::Es, "task-update-failed-ios-es.json", include_str!("../../../fixtures/views/cards/task-update-failed-ios-es.json")),
        (Client::Mac, Lang::En, "task-update-failed-mac.json", include_str!("../../../fixtures/views/cards/task-update-failed-mac.json")),
        (Client::Mac, Lang::Es, "task-update-failed-es-mac.json", include_str!("../../../fixtures/views/cards/task-update-failed-es-mac.json")),
        (Client::Tui, Lang::En, "task-update-failed-tui.json", include_str!("../../../fixtures/views/cards/task-update-failed-tui.json")),
        (Client::Tui, Lang::Es, "task-update-failed-es-tui.json", include_str!("../../../fixtures/views/cards/task-update-failed-es-tui.json")),
    ] {
        assert_golden(filename, &render(&state, &live, client, lang, "task:t", "2026-09-30T10:00:00Z"), expected);
    }
}
