use super::*;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const SAME_WORDS: &str = "same words twice";
pub(super) const CUT_TEXT: &str = "cut text";
pub(super) const NO_DESCRIPTION: &str = "option without description";
pub(super) const GENERIC_LINE: &str = "generic line";
const RUN: usize = 4;

/// One part of a card as the detail shows it, and whether Alondra wrote it or its node did.
#[derive(Clone, Debug)]
pub(super) struct Part {
    pub(super) name: String,
    pub(super) text: String,
    pub(super) alondra: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct CardText {
    pub(super) kind: Option<alondra_domain_model::CardKind>,
    pub(super) title: String,
    pub(super) subject: Option<String>,
    pub(super) line: Option<String>,
    pub(super) parts: Vec<Part>,
    pub(super) options: Vec<(String, Option<String>)>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Failure {
    pub(super) rule: &'static str,
    pub(super) detail: String,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.rule, self.detail)
    }
}

fn part(name: &str, text: &str, alondra: bool) -> Part {
    Part { name: name.into(), text: text.into(), alondra }
}

/// The words a part says, lower case, without punctuation or markup.
fn words(text: &str) -> Vec<String> {
    text.split(|character: char| !character.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_lowercase).collect()
}

fn shared_run(first: &str, second: &str) -> Option<String> {
    let (first, second) = (words(first), words(second));
    let theirs: BTreeSet<&[String]> = second.windows(RUN).collect();
    first.windows(RUN).find(|run| theirs.contains(run)).map(|run| run.join(" "))
}

/// What a detail shows of a card, read from the daemon's view: the node's own words are told apart
/// from Alondra's, except on a held prompt, which Alondra words around what the node asked.
pub(super) fn card_text(view: &View, node_wrote: bool) -> CardText {
    let Some(Item::Card(card)) = view.sections.iter().find(|section| section.id == "card").and_then(|section| section.items.first()) else {
        panic!("{} has no card", view.key)
    };
    let mut text = CardText { kind: card.kind, title: card.title.clone(), subject: card.meta.clone(), ..CardText::default() };
    text.parts.push(part("title", &card.title, !node_wrote));
    if let Some(meta) = &card.meta {
        text.parts.push(part("subject", meta, true));
    }
    if card.title_is_separate && let Some(need) = card.need.as_ref().filter(|need| !need.trim().is_empty()) {
        text.line = Some(need.clone());
        text.parts.push(part("need", need, true));
    }
    if let Some(why) = card.why.as_ref().filter(|why| !why.trim().is_empty()) {
        text.parts.push(part("message", why, !node_wrote));
    }
    let mut body = card.body.as_ref().map(|body| body.text.clone()).into_iter().collect::<Vec<_>>();
    let mut context = vec![];
    for section in view.sections.iter().filter(|section| !matches!(section.id.as_str(), "card" | "history")) {
        for item in &section.items {
            let said = match item {
                Item::Markdown(markdown) => vec![markdown.text.clone()],
                Item::Facts(facts) => facts.items.iter().map(|fact| fact.value.clone()).collect(),
                _ => vec![],
            };
            if section.id == "context" { context.extend(said) } else { body.extend(said) }
        }
    }
    if !body.is_empty() {
        text.parts.push(part("body", &body.join("\n\n"), !node_wrote));
    }
    if !context.is_empty() {
        text.parts.push(part("context", &context.join("\n"), true));
    }
    for action in card.actions.iter().chain(&card.more).filter(|action| action.option_id.is_some()) {
        text.options.push((action.label.clone(), action.description.clone()));
        if let Some(description) = &action.description {
            text.parts.push(part(&format!("option {}", action.label), description, true));
        }
    }
    text
}

/// What breaks the order of one card: the same words in two of its parts, a cut title or subject,
/// an option that does not say what choosing it does.
pub(super) fn check(card: &CardText) -> Vec<Failure> {
    let mut failures = vec![];
    for (index, first) in card.parts.iter().enumerate() {
        for second in &card.parts[index + 1..] {
            if !(first.alondra || second.alondra) {
                continue;
            }
            if let Some(run) = shared_run(&first.text, &second.text) {
                failures.push(Failure { rule: SAME_WORDS, detail: format!("{} and {}: {run}", first.name, second.name) });
            }
        }
    }
    for (name, text) in [("title", Some(&card.title)), ("subject", card.subject.as_ref())] {
        if text.is_some_and(|text| text.trim_end().ends_with('…')) {
            failures.push(Failure { rule: CUT_TEXT, detail: name.into() });
        }
    }
    for (label, description) in &card.options {
        let said = description.as_deref().map(str::trim).filter(|said| !said.is_empty());
        if said.is_none_or(|said| said.eq_ignore_ascii_case(label.trim())) {
            failures.push(Failure { rule: NO_DESCRIPTION, detail: label.clone() });
        }
    }
    failures
}

/// The lines under the title that read the same on every card of their kind, by the card types
/// that show them: a line two types of one kind share says nothing about either.
pub(super) fn generic_lines<'a>(cards: impl IntoIterator<Item = (&'a str, &'a CardText)>) -> BTreeMap<String, Vec<Failure>> {
    let mut seen: BTreeMap<(String, String), BTreeSet<&str>> = BTreeMap::new();
    for (name, card) in cards {
        if let Some(line) = &card.line {
            seen.entry((format!("{:?}", card.kind), line.clone())).or_default().insert(name);
        }
    }
    let mut failures: BTreeMap<String, Vec<Failure>> = BTreeMap::new();
    for ((_, line), names) in seen.into_iter().filter(|(_, names)| names.len() > 1) {
        for name in names {
            failures.entry(name.into()).or_default().push(Failure { rule: GENERIC_LINE, detail: line.clone() });
        }
    }
    failures
}

/// What the check finds against the list of known failures: each new failure, and each listed one
/// the cards no longer have.
pub(super) fn against_known(found: &BTreeMap<String, Vec<Failure>>, known: &str) -> Vec<String> {
    let listed: BTreeSet<&str> = known.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')).collect();
    let mut keys: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (card, failures) in found {
        for failure in failures {
            keys.entry(format!("{card}: {}", failure.rule)).or_default().push(failure.detail.clone());
        }
    }
    let mut problems = vec![];
    for (key, details) in &keys {
        if !listed.contains(key.as_str()) {
            problems.push(format!("new failure {key}: {}", details.join("; ")));
        }
    }
    for key in listed.iter().filter(|key| !keys.contains_key(**key)) {
        problems.push(format!("fixed: remove \"{key}\" from the list of known failures"));
    }
    problems
}

fn reported(card: &CardText) -> Vec<String> {
    check(card).iter().map(ToString::to_string).collect()
}

fn titled(title: &str, message: &str) -> CardText {
    CardText {
        title: title.into(),
        parts: vec![part("title", title, true), part("message", message, true)],
        ..CardText::default()
    }
}

// spec: card-reading/check/same-words-twice [unit]
#[test]
fn four_words_repeated_in_two_parts_fail_the_check() {
    let card = titled("The task stopped and Alondra could not resume it", "Alondra could not resume this task. Try again, or cancel the task.");
    assert_eq!(reported(&card), ["same words twice: title and message: alondra could not resume"]);
}

// spec: card-reading/check/option-text-in-body [unit]
#[test]
fn an_option_written_again_in_the_body_fails_the_check() {
    let description = "Alondra starts its session again where it left off";
    let card = CardText {
        title: "Session lost".into(),
        parts: vec![part("title", "Session lost", true), part("body", &format!("Try again\n\n{description}"), true), part("option Try again", description, true)],
        options: vec![("Try again".into(), Some(description.into()))],
        ..CardText::default()
    };
    assert_eq!(reported(&card), ["same words twice: body and option Try again: alondra starts its session"]);
}

// spec: card-reading/check/cut-text [unit]
#[test]
fn a_cut_title_or_subject_fails_the_check() {
    let title = CardText { title: "Prueba desechable de un nodo en An…".into(), ..CardText::default() };
    assert_eq!(reported(&title), ["cut text: title"]);
    let subject = CardText { title: "The task stopped".into(), subject: Some("Prueba desechable de un nodo en An…".into()), ..CardText::default() };
    assert_eq!(reported(&subject), ["cut text: subject"]);
}

// spec: card-reading/check/option-without-description [unit]
#[test]
fn an_option_without_its_own_description_fails_the_check() {
    for description in [None, Some("Deny"), Some("  ")] {
        let card = CardText { title: "Run a command".into(), options: vec![("Deny".into(), description.map(Into::into))], ..CardText::default() };
        assert_eq!(reported(&card), ["option without description: Deny"], "{description:?}");
    }
}

// spec: card-reading/check/generic-line [unit]
#[test]
fn a_line_that_reads_the_same_on_every_card_of_its_kind_fails_the_check() {
    let problem = |title: &str| CardText {
        kind: Some(alondra_domain_model::CardKind::Problem), title: title.into(), line: Some("Resolve the problem".into()), ..CardText::default()
    };
    let (lost, stuck) = (problem("The task stopped"), problem("Requests wait"));
    let found = generic_lines([("host_lost", &lost), ("stuck_problem", &stuck)]);
    let expected = vec![Failure { rule: GENERIC_LINE, detail: "Resolve the problem".into() }];
    assert_eq!(found, BTreeMap::from([("host_lost".into(), expected.clone()), ("stuck_problem".into(), expected)]));
    assert_eq!(found["host_lost"][0].to_string(), "generic line: Resolve the problem");
    let alone = problem("The task stopped");
    assert!(generic_lines([("host_lost", &alone)]).is_empty(), "a line one card type shows is its own");
}

// spec: card-reading/check/clean-card-passes [unit]
#[test]
fn a_card_in_order_passes() {
    let (retry, cancel) = ("Alondra opens its session again where it left off", "The task ends and stops working");
    let title = "The task stopped and Alondra could not resume it";
    let card = CardText {
        kind: Some(alondra_domain_model::CardKind::Problem),
        title: title.into(),
        subject: Some("Weekly release · alondra".into()),
        line: None,
        parts: vec![
            part("title", title, true),
            part("subject", "Weekly release · alondra", true),
            part("message", "Its session was cut and could not be opened again. Until you choose, the task does not move.", true),
            part("option Try again", retry, true),
            part("option Cancel the task", cancel, true),
        ],
        options: vec![("Try again".into(), Some(retry.into())), ("Cancel the task".into(), Some(cancel.into()))],
    };
    assert!(reported(&card).is_empty(), "{:?}", reported(&card));
}

// spec: card-reading/check/node-words-are-its-own [unit]
#[test]
fn the_words_of_a_node_are_not_read_for_repeats() {
    let card = CardText {
        title: "Release notes ready".into(),
        parts: vec![part("title", "Release notes ready", false), part("body", "Release notes ready for 0.4 and the build", false)],
        ..CardText::default()
    };
    assert!(reported(&card).iter().all(|failure| !failure.starts_with(SAME_WORDS)), "{:?}", reported(&card));
}

// spec: card-reading/check/known-failures-only-shrink [unit]
#[test]
fn the_list_of_known_failures_only_shrinks() {
    let none = BTreeMap::new();
    assert_eq!(against_known(&none, "host_lost es: same words twice\n"), ["fixed: remove \"host_lost es: same words twice\" from the list of known failures"]);
    let found = BTreeMap::from([("host_lost es".to_string(), vec![Failure { rule: NO_DESCRIPTION, detail: "Deny".into() }])]);
    assert_eq!(against_known(&found, ""), ["new failure host_lost es: option without description: Deny"]);
    assert!(against_known(&found, "# today\nhost_lost es: option without description\n").is_empty());
}

/// A plan Claude Code holds, carded under its task's own title as the daemon does.
fn held_plan(body: &str) -> (DomainState, String) {
    use alondra_domain_model::{CardKind, ContentKind as Content};
    let title = fixture().tasks[&alondra_domain_model::TaskId::from("t-1")].title.clone();
    let mut state = held_fixture(alondra_domain_model::Hold::Plan,
        spec(CardKind::Review, "Review the plan", "").titled(&title).needing("Review the plan").content(Content::Plan, body));
    state.interactions.get_mut(&"i-1".into()).unwrap().blocking = true;
    (state, title)
}

const HELD_PLAN: &str = "## Context\n\nValidation records every test.\nIt is slow.\n\n## Work\n\n- [ ] **Record** only judgments\n- [ ] Cover it with tests\n";

// spec: card-reading/plan-face/face-says-the-plan [unit]
#[test]
fn a_plan_card_says_its_plan_on_its_face() {
    let (state, _) = held_plan(HELD_PLAN);
    for client in [Client::Ios, Client::Mac, Client::Tui] {
        let view = render(&state, &LiveSnapshot::default(), client, Lang::En, "card:i-1", "");
        let card = card_of(&view);
        assert_eq!(card.why.as_deref(),
            Some("Validation records every test. It is slow.\n\n- Record only judgments\n- Cover it with tests"), "{client:?}");
        assert!(card.actions.iter().any(|action| action.id.starts_with("accept:")), "{:?}", card.actions);
    }
}

// spec: card-reading/plan-face/face-says-the-summary [unit]
#[test]
fn a_plan_card_with_specs_says_the_headline_of_their_summary() {
    let mut state = spec_map_tests::planned();
    let draft = state.tasks.get_mut(&"t-1".into()).unwrap().specs.draft.as_mut().unwrap();
    draft.summary = Some(alondra_domain_model::spec_summary::SpecSummary::plain("Validation records only judgments"));
    let plan = state.interactions.get_mut(&"i-1".into()).unwrap();
    plan.body = HELD_PLAN.into();
    plan.card = spec(alondra_domain_model::CardKind::Review, "Review the plan", "").content(alondra_domain_model::ContentKind::Plan, HELD_PLAN);
    let view = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::En, "card:i-1", "");
    let card = card_of(&view);
    assert_eq!(card.why.as_deref(), Some("Validation records only judgments\n\n- Record only judgments\n- Cover it with tests"));
    assert!(card.actions.iter().any(|action| action.id.starts_with("accept:")), "{:?}", card.actions);
}

// spec: card-reading/plan-face/five-points [unit]
#[test]
fn a_long_plan_card_lists_five_points_and_counts_the_rest() {
    let points: String = (1..=8).map(|n| format!("- [ ] Point {n}\n")).collect();
    let (state, _) = held_plan(&points);
    let view = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::Es, "card:i-1", "");
    assert_eq!(card_of(&view).why.as_deref(), Some("- Point 1\n- Point 2\n- Point 3\n- Point 4\n- Point 5\n- y 3 más"));
}

// spec: card-reading/plan-face/numbered-points [unit]
#[test]
fn a_plan_written_as_a_numbered_list_says_its_points() {
    let (state, _) = held_plan("1. Split the lexer\n2) Add tests");
    let view = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::En, "card:i-1", "");
    let card = card_of(&view);
    assert_eq!(card.why.as_deref(), Some("- Split the lexer\n- Add tests"));
    assert!(card.actions.iter().any(|action| action.id.starts_with("accept:")), "{:?}", card.actions);
}

// spec: card-reading/plan-face/long-text-is-cut [unit]
#[test]
fn a_plan_card_cuts_long_prose_and_long_points() {
    let (state, _) = held_plan(&format!("{}\n\n- [ ] {}\n", "a".repeat(400), "b".repeat(150)));
    let view = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::En, "card:i-1", "");
    let why = card_of(&view).why.clone().unwrap();
    let (prose, point) = why.split_once("\n\n- ").unwrap();
    assert_eq!(prose, format!("{}…", "a".repeat(279)));
    assert_eq!(point, format!("{}…", "b".repeat(99)));
}

// spec: card-reading/plan-face/nothing-to-approve [unit]
#[test]
fn a_plan_with_nothing_to_read_offers_no_approval() {
    let (state, _) = held_plan("## Context\n\n```\ncode\n```\n");
    let view = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::En, "card:i-1", "");
    let card = card_of(&view);
    assert!(card.actions.iter().all(|action| !action.id.starts_with("accept:")), "{:?}", card.actions);
}

// spec: card-reading/plan-face/task-named-once [unit]
#[test]
fn a_plan_card_names_its_task_once() {
    let (state, title) = held_plan(HELD_PLAN);
    let view = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::En, "card:i-1", "");
    let card = card_of(&view);
    assert_eq!(card.title, title);
    assert!(!card.meta.as_deref().unwrap_or_default().contains(&title), "{:?}", card.meta);
    assert!(card.state.is_none(), "it blocks only its own task: {:?}", card.state);
}
