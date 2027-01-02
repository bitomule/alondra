use super::*;
use alondra_domain_model::{CardKind, CardSpec, QuestionOption, TestParts};

const TITLE: &str = "Does the exported photo keep its date?";
const WHY: &str = "If the date is lost, albums come out in the wrong order. Your answer decides whether the change ships.";
const PLACE: &str = "Your iPhone, app Lumen 2.1, already installed";
const STEPS: [&str; 3] = ["Open Lumen and choose a photo from last year", "Tap Export and then Save", "In Photos, open the copy and swipe up"];
const WORKS: &str = "the copy has the date of the original";
const FAILS: &str = "it has the date of today, or something failed. Say what you saw";

fn parts(steps: &[&str]) -> TestParts {
    TestParts { place: PLACE.into(), steps: steps.iter().map(|step| (*step).into()).collect(), works: WORKS.into(), fails: FAILS.into() }
}

fn asking(card: CardSpec) -> DomainState {
    let mut state = fixture();
    let interaction = state.interactions.get_mut(&"i-1".into()).unwrap();
    interaction.payload = InteractionPayload::Question {
        options: [("works", "Works"), ("fails", "Doesn't work")]
            .map(|(id, label)| QuestionOption { id: id.into(), label: label.into(), description: None }).into(),
        answer: None,
    };
    interaction.body = card.why.clone();
    interaction.card = card;
    state
}

fn test_card(why: &str, steps: &[&str]) -> DomainState {
    let card = CardSpec::new(CardKind::Test, TITLE).needing("Try the exported photo").why(why);
    asking(CardSpec { test: Some(Box::new(parts(steps))), ..card })
}

fn opened(state: &DomainState, client: Client, lang: Lang) -> View {
    render(state, &LiveSnapshot::default(), client, lang, "card:i-1", "2026-09-30T10:00:00Z")
}

fn said<'a>(view: &'a View, id: &str) -> (Option<&'a str>, &'a str) {
    let section = view.sections.iter().find(|section| section.id == id).unwrap_or_else(|| panic!("no {id}: {view:?}"));
    let Item::Markdown(markdown) = &section.items[0] else { panic!("{id} is not text") };
    (section.title.as_deref(), &markdown.text)
}

const CLIENTS: [Client; 3] = [Client::Tui, Client::Ios, Client::Mac];

// spec: card-reading/test-card/the-opened-card-has-one-order-with-headings-in-the-reader-s-language
// spec: card-reading/test-card/each-step-is-a-line-of-its-own
#[test]
fn an_opened_test_card_is_read_in_one_order_under_headings_of_its_language() {
    let state = test_card(WHY, &STEPS);
    for (lang, headings, cases) in [
        (Lang::En, ["Where", "Steps", "What to answer"], ["Works", "Doesn't work"]),
        (Lang::Es, ["Dónde", "Pasos", "Qué responder"], ["Funciona", "No funciona"]),
    ] {
        for client in CLIENTS {
            let view = opened(&state, client, lang);
            let card = card_of(&view);
            assert_eq!((card.title.as_str(), card.why.as_deref()), (TITLE, Some(WHY)), "{client:?}");
            let order: Vec<&str> = view.sections.iter().map(|section| section.id.as_str()).collect();
            assert_eq!(order[..4], ["card", "test_where", "test_steps", "test_answers"], "{client:?}");
            assert_eq!(said(&view, "test_where"), (Some(headings[0]), PLACE));
            let numbered = STEPS.iter().enumerate().map(|(at, step)| format!("{}. {step}", at + 1)).collect::<Vec<_>>().join("\n");
            assert_eq!(said(&view, "test_steps"), (Some(headings[1]), numbered.as_str()));
            let answers = format!("- **{}**: {WORKS}\n- **{}**: {FAILS}", cases[0], cases[1]);
            assert_eq!(said(&view, "test_answers"), (Some(headings[2]), answers.as_str()));
            let buttons: Vec<&str> = answers_of(card).iter().map(|action| action.label.as_str()).collect();
            assert_eq!(buttons, cases, "{client:?}");
        }
    }
}

fn answers_of(card: &Card) -> Vec<&CardAction> {
    card.actions.iter().filter(|action| action.id.starts_with("ans:i-1@")).collect()
}

// spec: card-reading/test-card/nothing-on-the-opened-card-is-said-twice
#[test]
fn an_opened_test_card_says_each_thing_once() {
    let state = test_card(WHY, &STEPS);
    for client in CLIENTS {
        let view = opened(&state, client, Lang::En);
        let card = card_of(&view);
        let mut text: Vec<String> = [Some(&card.title), card.need.as_ref(), card.why.as_ref(), card.chosen.as_ref()]
            .into_iter().flatten().cloned().collect();
        text.extend(view.sections.iter().flat_map(|section| &section.items).filter_map(|item| match item {
            Item::Markdown(markdown) => Some(markdown.text.clone()),
            _ => None,
        }));
        let text = text.join("\n");
        for once in [TITLE, WHY, PLACE, STEPS[0], STEPS[1], STEPS[2], WORKS, FAILS] {
            assert_eq!(text.matches(once).count(), 1, "{client:?} «{once}»:\n{text}");
        }
        assert!(card.chosen.is_none() || client == Client::Ios, "{client:?}");
    }
}

// spec: card-reading/test-card/a-step-that-comes-with-its-own-number-shows-it-once
#[test]
fn a_numbered_step_keeps_one_number() {
    let state = test_card(WHY, &["1. Open Lumen", "2. Tap Export"]);
    let view = opened(&state, Client::Ios, Lang::En);
    assert_eq!(said(&view, "test_steps").1, "1. Open Lumen\n2. Tap Export");
}

// spec: card-reading/test-card/the-closed-card-says-why-and-how-many-steps-there-are
#[test]
fn a_closed_test_card_says_why_and_how_many_steps_there_are() {
    let why = "w".repeat(240);
    for (steps, lang, line) in [
        (&STEPS[..1], Lang::En, "1 step"), (&STEPS[..], Lang::En, "3 steps"),
        (&STEPS[..1], Lang::Es, "1 paso"), (&STEPS[..], Lang::Es, "3 pasos"),
    ] {
        let state = test_card(&why, steps);
        // The iPhone draws the card itself while it is closed; the terminal draws the one of its list.
        let face = opened(&state, Client::Ios, lang);
        let listed = render(&state, &LiveSnapshot::default(), Client::Tui, lang, "home", "2026-09-30T10:00:00Z");
        let row = listed.sections.iter().flat_map(|section| &section.items)
            .find_map(|item| match item { Item::Card(card) if card.id == "i-1" => Some(card), _ => None }).expect("the card");
        for card in [card_of(&face), row] {
            assert_eq!((card.why.as_deref(), card.chosen.as_deref()), (Some(why.as_str()), Some(line)));
        }
    }
}

// spec: card-reading/test-card/the-field-to-write-asks-what-the-user-saw
#[test]
fn the_field_of_a_test_card_asks_what_the_user_saw() {
    let state = test_card(WHY, &STEPS);
    for (lang, hint) in [(Lang::En, "Say what you saw…"), (Lang::Es, "Cuenta qué viste…")] {
        let view = opened(&state, Client::Ios, lang);
        let reply = card_of(&view).reply.as_ref().expect("the field");
        assert!(matches!(&reply.input, Input::Text { placeholder, .. } if placeholder == hint), "{reply:?}");
    }
}

// spec: card-reading/test-card/a-test-card-sent-before-this-change-is-shown-as-it-was-sent
#[test]
fn a_test_card_stored_without_parts_is_shown_as_it_was_sent() {
    let body = "Where: Build 41\nWhat to look at: Sign in twice";
    let state = asking(CardSpec::new(CardKind::Test, TITLE).needing("Try the login").why("Build 41: Sign in twice")
        .content(alondra_domain_model::ContentKind::Steps, body));
    let view = opened(&state, Client::Ios, Lang::Es);
    assert_eq!(said(&view, "content").1, body);
    assert!(view.sections.iter().all(|section| !section.id.starts_with("test_")));
    let labels: Vec<&str> = answers_of(card_of(&view)).iter().map(|action| action.label.as_str()).collect();
    assert_eq!(labels, ["Funciona", "No funciona"]);
}

#[test]
fn the_opened_test_card_the_apps_draw_is_the_daemons() {
    let state = test_card(WHY, &STEPS);
    for (client, lang, filename, expected) in [
        (Client::Ios, Lang::En, "card-test-steps.json", include_str!("../../../fixtures/views/cards/card-test-steps.json")),
        (Client::Ios, Lang::Es, "card-test-steps-es.json", include_str!("../../../fixtures/views/cards/card-test-steps-es.json")),
        (Client::Mac, Lang::En, "card-test-steps-mac.json", include_str!("../../../fixtures/views/cards/card-test-steps-mac.json")),
        (Client::Mac, Lang::Es, "card-test-steps-es-mac.json", include_str!("../../../fixtures/views/cards/card-test-steps-es-mac.json")),
        (Client::Tui, Lang::Es, "card-test-steps-es-tui.json", include_str!("../../../fixtures/views/cards/card-test-steps-es-tui.json")),
        (Client::Tui, Lang::En, "card-test-steps-tui.json", include_str!("../../../fixtures/views/cards/card-test-steps-tui.json")),
    ] {
        assert_golden(filename, &opened(&state, client, lang), expected);
    }
}
