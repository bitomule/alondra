use crate::start_problem::{card, options};
use crate::{ExecutionRole, StartProblem};
use alondra_core::text::Lang;

fn detail(problem: &StartProblem, lang: Lang) -> String {
    card("Publicar la versión", problem, None, lang).content.expect("the card explains it").body
}

fn validator(error: &str) -> StartProblem {
    StartProblem::StageStartRefused { role: ExecutionRole::Validator, error: error.into() }
}

// spec: problem-cards/start-problem-words/plain-words-first [unit]
#[test]
fn a_start_refused_by_the_tasks_own_records_is_told_in_plain_words() {
    let body = detail(&validator(""), Lang::En);
    assert!(body.starts_with("The task was in a state that did not allow this change. Nothing was lost: try again."), "{body}");
    assert!(!["lifecycle", "InvalidState", "Admitted"].iter().any(|raw| body.contains(raw)), "{body}");
}

// spec: problem-cards/start-problem-words/technical-detail-is-apart [unit]
#[test]
fn the_raw_reason_stays_under_its_own_heading_after_a_plain_sentence() {
    for (lang, plain, heading) in [(Lang::En, "The validator could not start.", "Technical detail"), (Lang::Es, "El validador no pudo arrancar.", "Detalle técnico")] {
        let body = detail(&validator("connection refused"), lang);
        assert!(body.starts_with(plain), "{body}");
        assert!(body.ends_with(&format!("## {heading}\n\nconnection refused")), "{body}");
    }
}

#[test]
fn every_refusal_keeps_its_raw_reason_apart_from_its_plain_words() {
    let account = alondra_core::accounts::AccountKey::new(alondra_core::accounts::Provider::Claude, alondra_core::accounts::AccountId::parse("claude-2").unwrap());
    for problem in [
        StartProblem::LaunchFailed { error: "spawn failed".into() },
        StartProblem::PlanRefused { error: "spawn failed".into() },
        StartProblem::ApiFailed { error: "overloaded".into(), detail: None, attempts: 3 },
        StartProblem::MoveStartRefused { account, error: "spawn failed".into() },
    ] {
        let spec = card("Publicar la versión", &problem, None, Lang::En);
        let body = detail(&problem, Lang::En);
        let raw = body.strip_prefix("## Technical detail\n\n").unwrap_or_else(|| panic!("{problem:?}: {body}"));
        assert!(!spec.why.is_empty() && !spec.why.contains("spawn failed") && !spec.why.contains("overloaded"), "{problem:?}: {}", spec.why);
        assert!(raw == "spawn failed" || raw == "overloaded", "{problem:?}: {raw}");
    }
}

// spec: problem-cards/start-problem-words/buttons-say-what-they-do [unit]
#[test]
fn each_button_says_what_choosing_it_does() {
    let buttons = options(&validator("connection refused"), Lang::En);
    let says = |label: &str| buttons.iter().find(|button| button.label == label).and_then(|button| button.description.clone()).unwrap();
    assert_eq!(says("Try again"), "Alondra starts the validator once more; if it does not start again, this card comes back");
    assert_eq!(says("Cancel the task"), "The task is cancelled and its work stays in its folder until it closes");
}
