//! The views suite of the component `session-recovery`: what the cards of a task whose session
//! cannot start say, in each client and each language, and how its task says why a new session
//! took it over.
use super::*;
use super::presented_pr;
use alondra_core::accounts::{AccountBilling, AccountId, AccountState, AccountStatus, Provider};
use alondra_domain_model::{Actor, Command, FreshSessionCause, HostLostCause};

fn account(id: &str, name: &str, state: AccountState) -> AccountStatus {
    AccountStatus { antigravity: None, provider: Provider::Claude, id: AccountId::parse(id).unwrap(), name: name.into(), state, native_identity: None, email: None, plan: None,
        billing: AccountBilling::default(), sign_ins: 0, profile: None }
}

fn stopped(cause: HostLostCause, accounts: Vec<AccountStatus>) -> (DomainState, String) {
    let mut state = presented_pr();
    state.accounts = accounts;
    execute(&mut state, Actor::System, Command::RecordHostLost { task_id: "t".into(), reason: "Claude did not start".into(), quiet: false, signed_out: false, node: None, cause: Some(cause) });
    let id = state.interactions.values().find(|card| card.system_card.is_some() && card.author == alondra_domain_model::Author::System && card.id.0.starts_with(alondra_domain_model::HOST_LOST_PREFIX)).unwrap().id.0.clone();
    (state, id)
}

fn both_accounts() -> Vec<AccountStatus> {
    vec![account("default", "Work", AccountState::SignedIn), account("personal", "Personal", AccountState::SignedIn)]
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

// spec: session-recovery.old-cards/old-never-starts-card-reads-back
#[test]
fn a_session_that_never_starts_says_so_and_offers_another_account_or_to_cancel_in_each_language() {
    let (mut state, id) = stopped(HostLostCause::SessionNeverStarts { account: "Work".into() }, both_accounts());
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

fn without_cause(cause: alondra_domain_model::StartupCause) -> HostLostCause {
    HostLostCause::NewSessionEndedWithoutCause { account: "Work".into(), cause }
}

// spec: session-recovery.never-starts/new-session-without-cause-card
// spec: session-recovery.lost-conversation/card-after-two-failed-starts
#[test]
fn a_new_session_that_ended_without_a_cause_says_so_with_its_exit_status_and_offers_another_account_or_to_cancel_in_each_language() {
    let (mut state, id) = stopped(without_cause(alondra_domain_model::StartupCause::ExitStatus { code: 1 }), both_accounts());
    state.tasks.get_mut(&"t".into()).unwrap().title = "Publicar la versión".into();
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        let spanish = render(&state, &LiveSnapshot::default(), client, Lang::Es, &format!("card:{id}"), "");
        let english = render(&state, &LiveSnapshot::default(), client, Lang::En, &format!("card:{id}"), "");
        let (spanish, english) = (card_of(&spanish), card_of(&english));
        assert!(shows_title(&spanish.title, "«Publicar la versión» se paró: su sesión nueva terminó sin que Claude diera una causa"), "{client:?}: {}", spanish.title);
        assert!(shows_title(&english.title, "“Publicar la versión” stopped: its new session ended without Claude giving a cause"), "{client:?}: {}", english.title);
        assert_eq!(spanish.why.as_deref(), Some("El proceso de Claude terminó con el código de salida 1 en la cuenta «Work»."), "{client:?}");
        assert_eq!(labels(spanish), ["Pasar a «Personal»", "Cancelar la tarea"], "{client:?}");
        assert_eq!(labels(english), ["Move to “Personal”", "Cancel the task"], "{client:?}");
        for label in labels(spanish).into_iter().chain(labels(english)) {
            assert!(!label.contains("Reintentar") && !label.contains("Try again"), "{client:?}: {label}");
        }
    }
}

// spec: session-recovery.never-starts/new-session-signal-card
#[test]
fn a_new_session_ended_by_a_signal_names_the_signal_in_each_language() {
    let (state, id) = stopped(without_cause(alondra_domain_model::StartupCause::Signal { signal: 9 }), both_accounts());
    let spanish = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::Es, &format!("card:{id}"), "");
    let english = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::En, &format!("card:{id}"), "");
    assert_eq!(card_of(&spanish).why.as_deref(), Some("El proceso de Claude terminó por la señal 9 en la cuenta «Work»."));
    assert_eq!(card_of(&english).why.as_deref(), Some("Claude's process was ended by signal 9 on the account “Work”."));
}

// spec: session-recovery.never-starts/external-causes-keep-try-again
#[test]
fn a_cause_fixed_outside_alondra_names_it_and_keeps_try_again_in_each_language() {
    for reason in ["cli_version_too_old", "org_pin_mismatch"] {
        let (mut state, id) = stopped(HostLostCause::DoesNotStart { reason: reason.into() }, both_accounts());
        state.tasks.get_mut(&"t".into()).unwrap().title = "Publicar la versión".into();
        for client in [Client::Tui, Client::Ios, Client::Mac] {
            let spanish = render(&state, &LiveSnapshot::default(), client, Lang::Es, &format!("card:{id}"), "");
            let english = render(&state, &LiveSnapshot::default(), client, Lang::En, &format!("card:{id}"), "");
            let (spanish, english) = (card_of(&spanish), card_of(&english));
            assert!(shows_title(&spanish.title, &format!("«Publicar la versión» se paró: Claude no arranca ({reason})")), "{client:?}: {}", spanish.title);
            assert!(shows_title(&english.title, &format!("“Publicar la versión” stopped: Claude does not start ({reason})")), "{client:?}: {}", english.title);
            assert_eq!(labels(spanish), ["Reintentar", "Cancelar la tarea"], "{client:?}");
            assert_eq!(labels(english), ["Try again", "Cancel the task"], "{client:?}");
        }
    }
}

// spec: session-recovery.never-starts/card-without-other-account
#[test]
fn without_another_signed_in_account_the_card_offers_only_to_cancel_and_says_how_to_get_one() {
    let (mut state, id) = stopped(without_cause(alondra_domain_model::StartupCause::ExitStatus { code: 1 }), vec![account("default", "Work", AccountState::SignedIn), account("personal", "Personal", AccountState::SignedOut)]);
    state.tasks.get_mut(&"t".into()).unwrap().title = "Publicar la versión".into();
    let spanish = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::Es, &format!("card:{id}"), "");
    let english = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::En, &format!("card:{id}"), "");
    assert_eq!(labels(card_of(&spanish)), ["Cancelar la tarea"]);
    assert_eq!(labels(card_of(&english)), ["Cancel the task"]);
    assert!(card_of(&spanish).why.as_deref().unwrap().ends_with("Inicia sesión en otra cuenta de Claude para poder pasarla a ella."), "{:?}", card_of(&spanish).why);
    assert!(card_of(&english).why.as_deref().unwrap().ends_with("Sign in to another Claude account to be able to move it to it."), "{:?}", card_of(&english).why);
}

// spec: session-recovery.never-starts/new-session-cancelled-card
#[test]
fn a_cancelled_new_session_says_so_with_its_cause_and_offers_another_account_or_to_cancel_in_each_language() {
    let mut state = presented_pr();
    state.accounts = both_accounts();
    execute(&mut state, Actor::System, Command::RecordHostLost { task_id: "t".into(), reason: "could not prepare the handover".into(), quiet: false, signed_out: false, node: None, cause: Some(HostLostCause::NewSessionCancelled) });
    let id = state.interactions.values().find(|card| card.id.0.starts_with(alondra_domain_model::HOST_LOST_PREFIX)).unwrap().id.0.clone();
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

// spec: session-recovery.never-starts/new-session-cancelled-without-other-account
#[test]
fn without_another_signed_in_account_the_card_of_a_cancelled_new_session_offers_only_to_cancel_and_says_how_to_get_one() {
    let (mut state, id) = stopped(HostLostCause::NewSessionCancelled, vec![account("default", "Work", AccountState::SignedIn)]);
    state.tasks.get_mut(&"t".into()).unwrap().title = "Publicar la versión".into();
    let spanish = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::Es, &format!("card:{id}"), "");
    let english = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::En, &format!("card:{id}"), "");
    assert_eq!(labels(card_of(&spanish)), ["Cancelar la tarea"]);
    assert_eq!(labels(card_of(&english)), ["Cancel the task"]);
    assert!(card_of(&spanish).why.as_deref().unwrap().ends_with("Inicia sesión en otra cuenta de Claude para poder pasarla a ella."), "{:?}", card_of(&spanish).why);
    assert!(card_of(&english).why.as_deref().unwrap().ends_with("Sign in to another Claude account to be able to move it to it."), "{:?}", card_of(&english).why);
}

// spec: session-recovery.never-starts/folder-cannot-be-recreated-card
#[test]
fn a_folder_git_cannot_recreate_has_a_card_of_its_own_in_each_language() {
    let (mut state, id) = stopped(HostLostCause::WorktreeUnrecoverable { git: "fatal: invalid reference: worktree-t".into() }, both_accounts());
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

// spec: session-recovery.launch-check/folder-missing-recreated-from-branch
// spec: session-recovery.launch-check/folder-missing-no-branch-uses-base
// spec: session-recovery.never-starts/resumed-without-cause-goes-anew
// spec: session-recovery.never-starts/refused-session-goes-anew
#[test]
fn a_task_that_went_on_in_a_new_session_says_why_in_each_language_for_every_new_cause() {
    for (cause, english, spanish) in [
        (FreshSessionCause::WorktreeRecreatedFromBranch, "New session: its work folder was deleted and Alondra recreated it from its branch",
            "Sesión nueva: su carpeta de trabajo se borró y Alondra la recreó desde su rama"),
        (FreshSessionCause::WorktreeRecreatedFromBase { base: "main".into() }, "New session: its work folder and its branch were deleted; Alondra recreated it from main",
            "Sesión nueva: su carpeta de trabajo y su rama se borraron; Alondra la recreó desde main"),
        (FreshSessionCause::ResumedSessionNeverStarted, "New session: Claude did not start in the earlier one", "Sesión nueva: Claude no arrancaba en la anterior"),
        (FreshSessionCause::TranscriptDeleted, "New session: the history of the earlier one was deleted", "Sesión nueva: el historial de la anterior se borró"),
        (FreshSessionCause::SessionRefused { cause: alondra_domain_model::StartupCause::ProviderReason { reason: "worktree_resume_refused".into() } },
            "New session: Claude refused to resume the earlier one (worktree_resume_refused)", "Sesión nueva: Claude no aceptó reanudar la anterior (worktree_resume_refused)"),
        (FreshSessionCause::ResumedSessionEndedWithoutCause { cause: alondra_domain_model::StartupCause::ExitStatus { code: 1 } },
            "New session: the earlier one ended without Claude giving a cause (exit status 1)", "Sesión nueva: la anterior terminó sin que Claude diera una causa (código de salida 1)"),
        (FreshSessionCause::ConversationGone, "New session: Claude no longer had the conversation of the earlier one", "Sesión nueva: Claude ya no tenía la conversación de la anterior"),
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
    for (cause, filename, spanish, expected) in [
        (HostLostCause::SessionNeverStarts { account: "Work".into() }, "card-session-never-starts-tui.json", false, include_str!("../../../fixtures/views/cards/card-session-never-starts-tui.json")),
        (HostLostCause::SessionNeverStarts { account: "Work".into() }, "card-session-never-starts-es-tui.json", true, include_str!("../../../fixtures/views/cards/card-session-never-starts-es-tui.json")),
        (HostLostCause::WorktreeUnrecoverable { git: "fatal: invalid reference: worktree-publish-release".into() }, "card-folder-unrecoverable-tui.json", false, include_str!("../../../fixtures/views/cards/card-folder-unrecoverable-tui.json")),
        (HostLostCause::WorktreeUnrecoverable { git: "fatal: invalid reference: worktree-publish-release".into() }, "card-folder-unrecoverable-es-tui.json", true, include_str!("../../../fixtures/views/cards/card-folder-unrecoverable-es-tui.json")),
    ] {
        let (mut state, id) = stopped(cause, both_accounts());
        state.tasks.get_mut(&"t".into()).unwrap().title = "Publish the release".into();
        let lang = if spanish { Lang::Es } else { Lang::En };
        assert_golden(filename, &render(&state, &LiveSnapshot::default(), Client::Tui, lang, &format!("card:{id}"), "2026-09-30T10:00:00Z"), expected);
    }
}
