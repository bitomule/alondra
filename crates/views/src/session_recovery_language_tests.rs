//! The views suite of the component `session-recovery`: what a task whose session cannot start
//! says, in each client and each language, what the cards an earlier release left about it say, and
//! how its task says why a new session took it over.
use super::*;
use super::presented_pr;
use alondra_domain_model::{Actor, CardKind, CardSpec, Command, FreshSessionCause, HostEnd, HostOutcome, InteractionPayload, QuestionOption, SystemCard};

/// The card an earlier release left on a task it could not give a host, which clients still show in
/// the task's history: its cause, and the account it offered when it offered one.
fn stopped(system_card: SystemCard, detail: &str, offers: Option<&str>) -> (DomainState, String) {
    let mut state = presented_pr();
    execute(&mut state, Actor::System, Command::RecordHostLost { task_id: "t".into(), reason: "Claude did not start".into(), quiet: false, signed_out: true, node: None, cause: None, release: String::new() });
    let id = state.interactions.keys().find(|id| id.0.starts_with(alondra_domain_model::HOST_LOST_PREFIX)).unwrap().clone();
    let mut card = state.interactions[&id].clone();
    let InteractionPayload::Question { options, .. } = &mut card.payload else { panic!("a question") };
    options.retain(|option| option.id == alondra_domain_model::CANCEL_TASK);
    if let Some(name) = offers {
        options.insert(0, QuestionOption { id: format!("{}claude/personal", alondra_domain_model::MOVE_TO_PREFIX), label: format!("Move to “{name}”"), description: None });
    }
    let recommended = options[0].id.clone();
    card.card = CardSpec::new(CardKind::Problem, "“Task” stopped").why("Alondra could not give it a host.").content(alondra_domain_model::ContentKind::Diagnosis, detail);
    card.card.recommended = Some(recommended);
    card.body = detail.into();
    card.system_card = Some(system_card);
    state.interactions.insert(id.clone(), card);
    (state, id.0)
}

fn never_starts() -> SystemCard {
    SystemCard::SessionNeverStarts { account: "Work".into() }
}

fn labels(card: &Card) -> Vec<String> {
    card.actions.iter().chain(&card.more).map(|action| action.label.trim_start_matches("★ ").to_owned()).collect()
}

/// The title a client shows, which the terminal shortens with an ellipsis inside the task's name
/// when it does not fit: what follows the name is always whole.
fn shows_title(shown: &str, whole: &str) -> bool {
    let after_name = |title: &str| title.rfind(['»', '”']).map(|at| title[at..].to_owned());
    shown == whole || (after_name(shown) == after_name(whole) && whole.starts_with(shown.split('…').next().unwrap_or_default()))
}

#[test]
fn a_session_that_never_starts_says_so_and_offers_another_account_or_to_cancel_in_each_language() {
    let (mut state, id) = stopped(never_starts(), "Claude did not start", Some("Personal"));
    state.tasks.get_mut(&"t".into()).unwrap().title = "Publicar la versión".into();
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        let spanish = render(&state, &LiveSnapshot::default(), client, Lang::Es, &format!("card:{id}"), "");
        let english = render(&state, &LiveSnapshot::default(), client, Lang::En, &format!("card:{id}"), "");
        let (spanish, english) = (card_of(&spanish), card_of(&english));
        assert!(shows_title(&spanish.title, "«Publicar la versión» se paró: Claude no arranca ni en una sesión nueva"), "{client:?}: {}", spanish.title);
        assert!(shows_title(&english.title, "“Publicar la versión” stopped: Claude does not start even in a new session"), "{client:?}: {}", english.title);
        assert_eq!(spanish.why.as_deref(), Some("Alondra empezó una sesión nueva con todo su contexto y Claude tampoco arrancó en 4 intentos seguidos en la cuenta «Work»."), "{client:?}");
        assert_eq!(labels(spanish), ["Pasar a «Personal»", "Cancelar la tarea"], "{client:?}");
        assert_eq!(labels(english), ["Move to “Personal”", "Cancel the task"], "{client:?}");
        for label in labels(spanish).into_iter().chain(labels(english)) {
            assert!(!label.contains("Reintentar") && !label.contains("Try again"), "{client:?}: {label}");
        }
    }
}

#[test]
fn without_another_signed_in_account_the_card_offers_only_to_cancel_and_says_how_to_get_one() {
    let (mut state, id) = stopped(never_starts(), "Claude did not start", None);
    state.tasks.get_mut(&"t".into()).unwrap().title = "Publicar la versión".into();
    let spanish = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::Es, &format!("card:{id}"), "");
    let english = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::En, &format!("card:{id}"), "");
    assert_eq!(labels(card_of(&spanish)), ["Cancelar la tarea"]);
    assert_eq!(labels(card_of(&english)), ["Cancel the task"]);
    assert!(card_of(&spanish).why.as_deref().unwrap().ends_with("Inicia sesión en otra cuenta de Claude para poder pasarla a ella."), "{:?}", card_of(&spanish).why);
    assert!(card_of(&english).why.as_deref().unwrap().ends_with("Sign in to another Claude account to be able to move it to it."), "{:?}", card_of(&english).why);
}

#[test]
fn a_cancelled_new_session_says_so_with_its_cause_and_offers_another_account_or_to_cancel_in_each_language() {
    let (mut state, id) = stopped(SystemCard::NewSessionCancelled, "could not prepare the handover", Some("Personal"));
    state.tasks.get_mut(&"t".into()).unwrap().title = "Publicar la versión".into();
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        let spanish = render(&state, &LiveSnapshot::default(), client, Lang::Es, &format!("card:{id}"), "");
        let english = render(&state, &LiveSnapshot::default(), client, Lang::En, &format!("card:{id}"), "");
        let (spanish, english) = (card_of(&spanish), card_of(&english));
        assert!(shows_title(&spanish.title, "«Publicar la versión» se paró: no se pudo empezar una sesión nueva"), "{client:?}: {}", spanish.title);
        assert!(shows_title(&english.title, "“Publicar la versión” stopped: a new session could not be started"), "{client:?}: {}", english.title);
        assert_eq!(labels(spanish), ["Pasar a «Personal»", "Cancelar la tarea"], "{client:?}");
        assert_eq!(labels(english), ["Move to “Personal”", "Cancel the task"], "{client:?}");
        for label in labels(spanish).into_iter().chain(labels(english)) {
            assert!(!label.contains("Reintentar") && !label.contains("Try again"), "{client:?}: {label}");
        }
        let shown = serde_json::to_string(spanish).unwrap();
        assert!(shown.contains("could not prepare the handover"), "{client:?}: the details hold the cause: {shown}");
    }
}

#[test]
fn without_another_signed_in_account_the_card_of_a_cancelled_new_session_offers_only_to_cancel_and_says_how_to_get_one() {
    let (mut state, id) = stopped(SystemCard::NewSessionCancelled, "could not prepare the handover", None);
    state.tasks.get_mut(&"t".into()).unwrap().title = "Publicar la versión".into();
    let spanish = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::Es, &format!("card:{id}"), "");
    let english = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::En, &format!("card:{id}"), "");
    assert_eq!(labels(card_of(&spanish)), ["Cancelar la tarea"]);
    assert_eq!(labels(card_of(&english)), ["Cancel the task"]);
    assert!(card_of(&spanish).why.as_deref().unwrap().ends_with("Inicia sesión en otra cuenta de Claude para poder pasarla a ella."), "{:?}", card_of(&spanish).why);
    assert!(card_of(&english).why.as_deref().unwrap().ends_with("Sign in to another Claude account to be able to move it to it."), "{:?}", card_of(&english).why);
}

#[test]
fn a_folder_git_cannot_recreate_has_a_card_of_its_own_in_each_language() {
    let (mut state, id) = stopped(SystemCard::WorktreeUnrecoverable, "Fatal: invalid reference: worktree-t", None);
    state.tasks.get_mut(&"t".into()).unwrap().title = "Publicar la versión".into();
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        let spanish = render(&state, &LiveSnapshot::default(), client, Lang::Es, &format!("card:{id}"), "");
        let english = render(&state, &LiveSnapshot::default(), client, Lang::En, &format!("card:{id}"), "");
        let (spanish, english) = (card_of(&spanish), card_of(&english));
        assert!(shows_title(&spanish.title, "«Publicar la versión» se paró: su carpeta de trabajo se borró y no se pudo recrear"), "{client:?}: {}", spanish.title);
        assert!(shows_title(&english.title, "“Publicar la versión” stopped: its work folder was deleted and could not be recreated"), "{client:?}: {}", english.title);
        assert_eq!(labels(spanish), ["Cancelar la tarea"], "{client:?}");
        assert_eq!(labels(english), ["Cancel the task"], "{client:?}");
        let shown = serde_json::to_string(spanish).unwrap();
        assert!(shown.contains("fatal: invalid reference: worktree-t") || shown.contains("Fatal: invalid reference: worktree-t"), "the details say what git said: {shown}");
    }
}

// spec: session-recovery/launch-check/folder-missing-recreated-from-branch [unit]
// spec: session-recovery/launch-check/folder-missing-no-branch-uses-base [unit]
// spec: session-recovery/never-starts/resumed-never-starts-goes-anew [unit]
#[test]
fn a_task_that_went_on_in_a_new_session_says_why_in_each_language_for_every_new_cause() {
    for (cause, english, spanish) in [
        (FreshSessionCause::WorktreeRecreatedFromBranch, "New session: its work folder was deleted and Alondra recreated it from its branch",
            "Sesión nueva: su carpeta de trabajo se borró y Alondra la recreó desde su rama"),
        (FreshSessionCause::WorktreeRecreatedFromBase { base: "main".into() }, "New session: its work folder and its branch were deleted; Alondra recreated it from main",
            "Sesión nueva: su carpeta de trabajo y su rama se borraron; Alondra la recreó desde main"),
        (FreshSessionCause::ResumedSessionNeverStarted, "New session: Claude did not start in the earlier one", "Sesión nueva: Claude no arrancaba en la anterior"),
        (FreshSessionCause::TranscriptDeleted, "New session: the history of the earlier one was deleted", "Sesión nueva: el historial de la anterior se borró"),
    ] {
        let mut state = presented_pr();
        state.tasks.get_mut(&"t".into()).unwrap().fresh_session = Some(cause);
        for client in [Client::Tui, Client::Ios, Client::Mac] {
            let shown_en = serde_json::to_string(&render(&state, &LiveSnapshot::default(), client, Lang::En, "task:t", "")).unwrap();
            let shown_es = serde_json::to_string(&render(&state, &LiveSnapshot::default(), client, Lang::Es, "task:t", "")).unwrap();
            assert!(shown_en.contains(english), "{client:?}: {shown_en}");
            assert!(shown_es.contains(spanish), "{client:?}: {shown_es}");
        }
    }
}

#[test]
fn the_terminal_cards_of_a_task_that_cannot_start_match_their_goldens() {
    for (cause, detail, offers, filename, spanish, expected) in [
        (never_starts(), "Claude did not start", Some("Personal"), "card-session-never-starts-tui.json", false, include_str!("../../../fixtures/views/cards/card-session-never-starts-tui.json")),
        (never_starts(), "Claude did not start", Some("Personal"), "card-session-never-starts-es-tui.json", true, include_str!("../../../fixtures/views/cards/card-session-never-starts-es-tui.json")),
        (SystemCard::WorktreeUnrecoverable, "Fatal: invalid reference: worktree-publish-release", None, "card-folder-unrecoverable-tui.json", false, include_str!("../../../fixtures/views/cards/card-folder-unrecoverable-tui.json")),
        (SystemCard::WorktreeUnrecoverable, "Fatal: invalid reference: worktree-publish-release", None, "card-folder-unrecoverable-es-tui.json", true, include_str!("../../../fixtures/views/cards/card-folder-unrecoverable-es-tui.json")),
    ] {
        let (mut state, id) = stopped(cause, detail, offers);
        state.tasks.get_mut(&"t".into()).unwrap().title = "Publish the release".into();
        let lang = if spanish { Lang::Es } else { Lang::En };
        assert_golden(filename, &render(&state, &LiveSnapshot::default(), Client::Tui, lang, &format!("card:{id}"), "2026-09-30T10:00:00Z"), expected);
    }
}

// spec: session-recovery/never-starts/new-session-never-starts-cannot-start [unit]
#[test]
fn a_task_that_cannot_start_says_so_in_each_language_and_puts_nothing_in_the_inbox() {
    let mut state = presented_pr();
    let inbox = state.interactions.len();
    let end = HostEnd { outcome: HostOutcome::EndedWithoutResult, error: "it said nothing".into(), session: None, release: "1.0.0".into(), counted_before: false };
    let generation = state.lifecycle_of(&"t".into()).unwrap().generation();
    for _ in 0..6 {
        execute(&mut state, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation, resumes: true, ended_work: vec![], by_alondra: false, end: Some(end.clone()) });
    }
    assert!(state.cannot_start(&"t".into()));
    assert_eq!(state.interactions.len(), inbox + 1, "only the orchestrator's case is new");
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        for (lang, line) in [(Lang::En, "Cannot start · Alondra is looking into it"), (Lang::Es, "No arranca · Alondra lo revisa")] {
            let task = serde_json::to_string(&render(&state, &LiveSnapshot::default(), client, lang, "task:t", "")).unwrap();
            assert!(task.contains(line), "{client:?}: {task}");
            let home = serde_json::to_string(&render(&state, &LiveSnapshot::default(), client, lang, if client == Client::Mac { "sidebar" } else { "home" }, "")).unwrap();
            assert!(!home.contains("cannot start: find why"), "{client:?}: the case is not the user's: {home}");
        }
    }
}
