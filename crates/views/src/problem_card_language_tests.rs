use super::client_language_tests::system_fixture;
use super::*;
use alondra_domain_model::{ExecutionRole, InteractionPayload, StartProblem, SystemCard, SystemCardKind};

pub(super) fn every_start_problem() -> Vec<StartProblem> {
    let account = alondra_core::accounts::AccountKey::new(alondra_core::accounts::Provider::Claude, alondra_core::accounts::AccountId::parse("claude-2").unwrap());
    vec![
        StartProblem::LaunchFailed { error: "spawn failed".into() },
        StartProblem::PlanRefused { error: "unknown model".into() },
        StartProblem::Untrusted { folder: "/work/app".into(), error: None },
        StartProblem::NodeClosed,
        StartProblem::DependencyCancelled { dependency: "t-2".into() },
        StartProblem::ApiFailed { error: "overloaded".into(), detail: None, attempts: 3 },
        StartProblem::MoveStartRefused { account, error: "refused".into() },
        StartProblem::StageStartRefused { role: ExecutionRole::Validator, error: String::new() },
        StartProblem::StageStartRefused { role: ExecutionRole::Implementer, error: "connection refused".into() },
    ]
}

pub(super) fn state_with(problem: &StartProblem) -> DomainState {
    let mut state = system_fixture(SystemCardKind::StartProblem);
    let interaction = state.interactions.get_mut(&"i-1".into()).unwrap();
    interaction.system_card = Some(SystemCard::StartProblem);
    interaction.body = serde_json::to_string(problem).unwrap();
    interaction.card = alondra_domain_model::CardSpec { system: Some(SystemCard::StartProblem),
        ..alondra_domain_model::start_problem::card("Publicar la versión", problem, None, Lang::En) };
    interaction.payload = InteractionPayload::Question { options: alondra_domain_model::start_problem::options(problem, Lang::En), answer: None };
    state
}

// spec: problem-cards/language/no-surface-keeps-english [unit]
#[test]
fn a_start_problem_reads_in_spanish_on_every_surface() {
    let mut failures = vec![];
    for problem in every_start_problem() {
        let state = state_with(&problem);
        for client in [Client::Tui, Client::Ios, Client::Mac] {
            let english = render(&state, &LiveSnapshot::default(), client, Lang::En, "card:i-1", "");
            let spanish = render(&state, &LiveSnapshot::default(), client, Lang::Es, "card:i-1", "");
            let (english, spanish) = (card_of(&english), card_of(&spanish));
            let seen = format!("{problem:?} {client:?}");
            for (what, en, es) in [("title", Some(&english.title), Some(&spanish.title)), ("need", english.need.as_ref(), spanish.need.as_ref()), ("why", english.why.as_ref(), spanish.why.as_ref())] {
                if en == es && en.is_some_and(|text| !text.is_empty()) {
                    failures.push(format!("{seen}: {what} stays English: {es:?}"));
                }
            }
            for action in english.actions.iter().chain(&english.more).filter(|action| action.option_id.is_some()) {
                let translated = spanish.actions.iter().chain(&spanish.more).find(|other| other.option_id == action.option_id);
                if translated.is_none_or(|other| other.label == action.label || (action.description.is_some() && other.description == action.description)) {
                    failures.push(format!("{seen}: button {} stays English", action.label));
                }
            }
        }
        let pushed = |lang| push_content(&state, "i-1", lang).unwrap().alert.map(|alert| (alert.title, alert.body));
        if pushed(Lang::En) == pushed(Lang::Es) {
            failures.push(format!("{problem:?}: the push stays English: {:?}", pushed(Lang::Es)));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// spec: problem-cards/language/no-surface-keeps-english [unit]
#[test]
fn no_screen_shows_the_english_words_of_a_start_problem_in_spanish() {
    let mut failures = vec![];
    for problem in every_start_problem() {
        let state = state_with(&problem);
        let english_card = render(&state, &LiveSnapshot::default(), Client::Tui, Lang::En, "card:i-1", "");
        let english = card_of(&english_card);
        let words = [english.title.clone(), english.why.clone().unwrap_or_default()];
        for client in [Client::Tui, Client::Ios, Client::Mac] {
            for key in ["tasks", "task:t-1", "card:i-1"] {
                let seen = serde_json::to_string(&render(&state, &LiveSnapshot::default(), client, Lang::Es, key, "")).unwrap();
                for word in words.iter().filter(|word| !word.is_empty()) {
                    if seen.contains(&word.replace('"', "\\\"")) {
                        failures.push(format!("{problem:?} {client:?} {key}: shows “{word}”"));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// spec: problem-cards/language/stopped-session-card [unit]
#[test]
fn a_task_whose_session_could_not_be_resumed_reads_in_the_readers_language() {
    let state = system_fixture(SystemCardKind::HostLost);
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        let spanish = render(&state, &LiveSnapshot::default(), client, Lang::Es, "card:i-1", "");
        let english = render(&state, &LiveSnapshot::default(), client, Lang::En, "card:i-1", "");
        let (spanish, english) = (card_of(&spanish), card_of(&english));
        assert_eq!(spanish.title, "Alondra no pudo retomar su sesión");
        assert!(!spanish.title_is_separate && spanish.need == Some(spanish.title.clone()), "{:?}", spanish.need);
        assert_eq!(english.title, "Alondra could not resume its session");
        assert!(!english.title_is_separate && english.need == Some(english.title.clone()), "{:?}", english.need);
    }
}

// spec: problem-cards/language/validator-does-not-start-card [unit]
#[test]
fn a_validator_that_does_not_start_reads_in_the_readers_language() {
    let state = state_with(&StartProblem::StageStartRefused { role: ExecutionRole::Validator, error: "connection refused".into() });
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        for (lang, title, plain, heading) in [
            (Lang::Es, "El validador no arranca", "El validador no pudo arrancar.", "Detalle técnico"),
            (Lang::En, "The validator does not start", "The validator could not start.", "Technical detail"),
        ] {
            let view = render(&state, &LiveSnapshot::default(), client, lang, "card:i-1", "");
            let card = card_of(&view);
            assert_eq!((card.title.as_str(), card.need.as_deref()), (title, Some(title)), "{client:?}");
            assert_eq!(card.content_row.as_ref().map(|row| row.summary.as_str()), Some(plain), "{client:?}");
            let shown = serde_json::to_string(&view.sections).unwrap();
            assert!(shown.contains(plain) && shown.contains(heading) && shown.contains("connection refused"), "{client:?}: {shown}");
        }
    }
}

// spec: problem-cards/language/title-never-names-its-task [unit]
#[test]
fn no_problem_or_stopped_node_card_names_its_task_in_the_title() {
    const LONG: &str = "Publicar la versión nueva de la app de reservas, con sus capturas y sus textos ya";
    assert!(LONG.chars().count() >= 80);
    let mut checked = 0;
    for mut entry in super::card_catalog_tests::catalog() {
        let tasks: Vec<_> = entry.state.tasks.keys().cloned().collect();
        for id in tasks {
            entry.state.tasks.get_mut(&id).unwrap().title = LONG.into();
        }
        for lang in [Lang::Es, Lang::En] {
            let view = super::card_catalog_tests::detail(&entry, Client::Ios, lang);
            let card = card_of(&view);
            let permission = entry.name.starts_with("permission");
            if permission || !matches!(card.kind, Some(alondra_domain_model::CardKind::Problem | alondra_domain_model::CardKind::Decide)) || card.meta.is_none() {
                continue;
            }
            checked += 1;
            assert!(!card.title.contains(LONG), "{} {lang:?}: {}", entry.name, card.title);
            assert!(card.meta.as_deref().is_some_and(|meta| meta.contains(LONG)), "{} {lang:?}: {:?}", entry.name, card.meta);
        }
    }
    assert!(checked > 40, "{checked}");
}

// spec: problem-cards/language/notification-names-the-task [unit]
#[test]
fn the_notification_of_a_problem_card_starts_with_its_task() {
    let state = state_with(&StartProblem::StageStartRefused { role: ExecutionRole::Validator, error: String::new() });
    let alert = push_content(&state, "i-1", Lang::Es).unwrap().alert.expect("it notifies");
    assert_eq!(alert.title, "El validador no arranca");
    assert!(alert.body.as_deref().unwrap().starts_with("Publicar la versión"), "{:?}", alert.body);
}
