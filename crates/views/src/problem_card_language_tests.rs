use super::client_language_tests::system_fixture;
use super::*;
use alondra_domain_model::{ExecutionRole, InteractionPayload, StartProblem, SystemCard, SystemCardKind};

fn every_start_problem() -> Vec<StartProblem> {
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

fn state_with(problem: &StartProblem) -> DomainState {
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
        assert_eq!(spanish.title, "«Publicar la versión» se paró: Alondra no pudo retomar su sesión");
        assert_eq!(spanish.need.as_deref(), Some("Resuelve el problema"));
        assert_eq!(english.title, "“Publicar la versión” stopped: Alondra could not resume its session");
        assert_eq!(english.need.as_deref(), Some("Resolve the problem"));
    }
}

// spec: problem-cards/language/validator-does-not-start-card [unit]
#[test]
fn a_validator_that_does_not_start_reads_in_the_readers_language() {
    let state = state_with(&StartProblem::StageStartRefused { role: ExecutionRole::Validator, error: String::new() });
    let spanish = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::Es, "card:i-1", "");
    let english = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::En, "card:i-1", "");
    assert_eq!(card_of(&spanish).title, "El validador de «Publicar la versión» no arranca");
    assert_eq!(card_of(&english).title, "The validator of “Publicar la versión” does not start");
}

const PROBLEM_CARDS_BOUNDARY: &str = include_str!("../../../specs/problem-cards/boundary.toml");

// spec: problem-cards/boundary/depends-on-no-component [unit]
#[test]
fn the_problem_cards_depend_on_no_other_component() {
    let listed: Vec<&str> = PROBLEM_CARDS_BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, ["[]"], "the problem cards");
}
