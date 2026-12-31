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

// spec: card-reading/check/same-words-twice
#[test]
fn four_words_repeated_in_two_parts_fail_the_check() {
    let card = titled("The task stopped and Alondra could not resume it", "Alondra could not resume this task. Try again, or cancel the task.");
    assert_eq!(reported(&card), ["same words twice: title and message: alondra could not resume"]);
}

// spec: card-reading/check/option-text-in-body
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

// spec: card-reading/check/cut-text
#[test]
fn a_cut_title_or_subject_fails_the_check() {
    let title = CardText { title: "Prueba desechable de un nodo en An…".into(), ..CardText::default() };
    assert_eq!(reported(&title), ["cut text: title"]);
    let subject = CardText { title: "The task stopped".into(), subject: Some("Prueba desechable de un nodo en An…".into()), ..CardText::default() };
    assert_eq!(reported(&subject), ["cut text: subject"]);
}

// spec: card-reading/check/option-without-description
#[test]
fn an_option_without_its_own_description_fails_the_check() {
    for description in [None, Some("Deny"), Some("  ")] {
        let card = CardText { title: "Run a command".into(), options: vec![("Deny".into(), description.map(Into::into))], ..CardText::default() };
        assert_eq!(reported(&card), ["option without description: Deny"], "{description:?}");
    }
}

// spec: card-reading/check/generic-line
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

// spec: card-reading/check/clean-card-passes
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

// spec: card-reading/check/node-words-are-its-own
#[test]
fn the_words_of_a_node_are_not_read_for_repeats() {
    let card = CardText {
        title: "Release notes ready".into(),
        parts: vec![part("title", "Release notes ready", false), part("body", "Release notes ready for 0.4 and the build", false)],
        ..CardText::default()
    };
    assert!(reported(&card).iter().all(|failure| !failure.starts_with(SAME_WORDS)), "{:?}", reported(&card));
}

// spec: card-reading/check/known-failures-only-shrink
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

const OPENING: &str = "Long code is shown shortened.\n\nToday it opens blank.";

fn face(body: &str, lang: Lang) -> Card {
    let (state, _) = held_plan(body);
    card_of(&render(&state, &LiveSnapshot::default(), Client::Ios, lang, "card:i-1", "")).clone()
}

fn approves(card: &Card) -> bool {
    card.actions.iter().any(|action| action.id.starts_with("accept:"))
}

fn choosing(count: usize) -> String {
    let chosen: String = (1..=count).map(|n| format!("> - Choice {n}\n")).collect();
    format!("{OPENING}\n\n> [!IMPORTANT]\n{chosen}\n- [ ] Shorten long code\n- [ ] Measure it\n")
}

// spec: card-reading/plan-face/face-says-the-plan
#[test]
fn a_plan_card_says_what_changes_and_why_on_its_face() {
    let body = format!("{OPENING}\n\n| Before | After |\n|---|---|\n| Blank | Shown |\n\n- [ ] Shorten long code\n- [ ] Measure it\n");
    let card = face(&body, Lang::En);
    assert_eq!(card.why.as_deref(), Some(OPENING));
    assert!(approves(&card), "{:?}", card.actions);
}

// spec: card-reading/plan-face/face-says-the-summary
#[test]
fn a_plan_card_with_specs_says_the_headline_and_why_of_their_summary() {
    let mut state = spec_map_tests::planned();
    let mut summary = alondra_domain_model::spec_summary::SpecSummary::plain("Validation records only judgments");
    summary.why = "It records every test today".into();
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.draft.as_mut().unwrap().summary = Some(summary);
    let plan = state.interactions.get_mut(&"i-1".into()).unwrap();
    plan.body = "- [ ] Record only judgments\n".into();
    plan.card = spec(alondra_domain_model::CardKind::Review, "Review the plan", "").content(alondra_domain_model::ContentKind::Plan, "- [ ] Record only judgments\n");
    let view = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::En, "card:i-1", "");
    let card = card_of(&view);
    assert_eq!(card.why.as_deref(), Some("Validation records only judgments\n\nIt records every test today"));
    assert!(approves(card), "{:?}", card.actions);
}

// spec: card-reading/plan-face/the-longest-summary-is-whole-on-the-face
#[test]
fn the_longest_summary_is_whole_on_the_face() {
    let (what, why) = ("a".repeat(400), "b".repeat(400));
    let card = face(&format!("{what}\n\n{why}\n\n- [ ] One\n"), Lang::En);
    assert_eq!(card.why, Some(format!("{what}\n\n{why}")));
}

// spec: card-reading/plan-face/the-face-counts-what-the-agent-chose-without-asking
// spec: card-reading/plan-face/a-plan-that-names-no-choice-has-no-such-line
#[test]
fn a_plan_card_counts_what_its_agent_chose_without_asking() {
    for (count, lang, line) in [
        (1, Lang::En, "1 thing I chose without asking you"),
        (4, Lang::En, "4 things I chose without asking you"),
        (1, Lang::Es, "1 cosa que elegí sin preguntarte"),
        (4, Lang::Es, "4 cosas que elegí sin preguntarte"),
    ] {
        let card = face(&choosing(count), lang);
        assert_eq!(card.chosen.as_deref(), Some(line));
        assert_eq!(card.why.as_deref(), Some(OPENING));
    }
    assert_eq!(face(HELD_PLAN, Lang::En).chosen, None);
}

// spec: card-reading/plan-face/a-plan-with-no-opening-paragraph-says-all-its-points-on-its-face
#[test]
fn a_plan_with_no_opening_paragraph_says_all_its_points() {
    for marker in ["- [ ] ", "1. "] {
        let points: Vec<String> = (1..=8).map(|n| format!("{n}{}", "p".repeat(149))).collect();
        let body: String = points.iter().map(|point| format!("{marker}{point}\n")).collect();
        let card = face(&body, Lang::En);
        assert_eq!(card.why, Some(points.iter().map(|point| format!("- {point}")).collect::<Vec<_>>().join("\n")));
        assert!(approves(&card), "{:?}", card.actions);
    }
}

const LONG_PLAN: &str = "Long code is shown shortened.\n\nToday it opens blank.\n\n| Before | After |\n|---|---|\n| Blank | Shown |\n\n> [!IMPORTANT]\n> - Long means over 100 lines\n> - The card shows 30 lines\n\n## What will be done\n\n- [ ] Shorten long code\n- [ ] Measure it\n\n## How\n\nWith one walk of the text.\n\n## Limits\n\n- Nothing else changes\n";

// spec: card-reading/plan-detail/nothing-is-said-twice
#[test]
fn the_choices_box_says_its_title_once() {
    let plan = LONG_PLAN.replace("> - Long means", "> **Lo que elegí sin preguntarte:**\n> - Long means");
    let (state, _) = held_plan(&plan);
    let view = render(&state, &LiveSnapshot::default(), Client::Mac, Lang::Es, "card:i-1", "");
    let choices = view.sections.iter().find(|section| section.id == "plan_choices").expect("the choices");
    let shown = serde_json::to_string(choices).unwrap();
    assert_eq!(shown.matches("Lo que elegí sin preguntarte").count(), 1, "{shown}");
    assert!(shown.contains("Long means over 100 lines"), "{shown}");
}

// spec: card-reading/plan-detail/the-parts-come-in-one-order
// spec: card-reading/plan-detail/nothing-is-said-twice
// spec: card-reading/plan-detail/the-details-are-folded-under-their-own-headings
#[test]
fn the_opened_plan_card_tells_one_story_in_order_and_once_in_every_client() {
    let (state, _) = held_plan(LONG_PLAN);
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        let view = render(&state, &LiveSnapshot::default(), client, Lang::En, "card:i-1", "");
        let ids: Vec<&str> = view.sections.iter().map(|section| section.id.as_str()).filter(|id| !["history", "context"].contains(id)).collect();
        assert_eq!(ids, ["card", "content", "plan_choices", "plan_work", "plan_detail_1", "plan_detail_2"], "{client:?}");
        let folded: Vec<(&str, Option<&str>)> = view.sections.iter().filter(|section| section.collapsed).filter(|section| section.id != "history")
            .map(|section| (section.id.as_str(), section.title.as_deref())).collect();
        assert_eq!(folded, [("plan_detail_1", Some("How")), ("plan_detail_2", Some("Limits"))], "{client:?}");
        if client != Client::Ios {
            let whole = serde_json::to_string(&view.sections).unwrap();
            for said in ["Long code is shown shortened.", "Long means over 100 lines", "Shorten long code", "With one walk of the text."] {
                assert_eq!(whole.matches(said).count(), 1, "{said} {client:?}: {whole}");
            }
            assert!(!whole.contains("[!IMPORTANT]"), "{whole}");
        }
    }
}

// spec: card-reading/plan-detail/what-the-agent-chose-has-its-own-title-in-the-reader-s-language
#[test]
fn what_the_agent_chose_has_its_title_in_the_readers_language() {
    let (state, _) = held_plan(LONG_PLAN);
    for (lang, title) in [(Lang::En, "What I chose without asking you"), (Lang::Es, "Lo que elegí sin preguntarte")] {
        let view = render(&state, &LiveSnapshot::default(), Client::Mac, lang, "card:i-1", "");
        let choices = view.sections.iter().find(|section| section.id == "plan_choices").expect("the choices");
        assert_eq!(choices.title.as_deref(), Some(title));
        assert!(!serde_json::to_string(&view).unwrap().contains("[!IMPORTANT]"), "{view:?}");
    }
}

// spec: card-reading/plan-detail/a-change-is-asked-for-on-any-part-of-the-plan
#[test]
fn every_part_of_an_opened_plan_takes_comments_in_every_client() {
    let (state, _) = held_plan(LONG_PLAN);
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        let view = render(&state, &LiveSnapshot::default(), client, Lang::En, "card:i-1", "");
        let reply = card_of(&view).reply.as_ref().expect("asks for changes");
        assert!(reply.comments.is_some(), "{client:?}: {reply:?}");
        for id in ["content", "plan_choices", "plan_work", "plan_detail_1"] {
            let section = view.sections.iter().find(|section| section.id == id).expect(id);
            assert!(section.items.iter().all(|item| matches!(item, Item::Markdown(markdown) if markdown.commentable)), "{client:?} {id}");
        }
    }
}

// spec: card-reading/plan-detail/every-point-is-whole
#[test]
fn every_point_of_an_opened_plan_is_whole() {
    let points: Vec<String> = (1..=8).map(|n| format!("{n}{}", "p".repeat(199))).collect();
    let body: String = points.iter().map(|point| format!("- [ ] {point}\n")).collect();
    let (state, _) = held_plan(&format!("{OPENING}\n\n{body}"));
    let view = render(&state, &LiveSnapshot::default(), Client::Mac, Lang::En, "card:i-1", "");
    let work = serde_json::to_string(view.sections.iter().find(|section| section.id == "plan_work").expect("the work")).unwrap();
    assert!(points.iter().all(|point| work.contains(point.as_str())), "{work}");
}

// spec: card-reading/plan-detail/a-plan-that-names-no-choice-has-no-part-for-them
#[test]
fn a_plan_that_names_no_choice_has_no_part_for_them() {
    let (state, _) = held_plan(&format!("{OPENING}\n\n| Before | After |\n|---|---|\n| Blank | Shown |\n\n## What will be done\n\n- [ ] Shorten long code\n"));
    let view = render(&state, &LiveSnapshot::default(), Client::Mac, Lang::En, "card:i-1", "");
    let ids: Vec<&str> = view.sections.iter().map(|section| section.id.as_str()).filter(|id| ["content", "plan_choices", "plan_work"].contains(id)).collect();
    assert_eq!(ids, ["content", "plan_work"]);
}

// spec: card-reading/plan-detail/a-plan-stored-before-reads-whole
#[test]
fn a_plan_stored_before_reads_whole_and_can_be_approved() {
    let (state, _) = held_plan("- [ ] Shorten long code\n\n## Limits\n\nNothing else changes.\n");
    let view = render(&state, &LiveSnapshot::default(), Client::Mac, Lang::En, "card:i-1", "");
    let whole = serde_json::to_string(&view.sections[1..]).unwrap();
    assert!(whole.contains("Shorten long code") && whole.contains("Nothing else changes."), "{whole}");
    assert!(view.sections.iter().any(|section| section.collapsed && section.title.as_deref() == Some("Limits")), "{view:?}");
    assert!(approves(card_of(&view)), "{view:?}");
}

// spec: card-reading/plan-face/nothing-to-approve
#[test]
fn a_plan_with_nothing_to_read_offers_no_approval() {
    let (state, _) = held_plan("## Context\n\n```\ncode\n```\n");
    let view = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::En, "card:i-1", "");
    let card = card_of(&view);
    assert!(card.actions.iter().all(|action| !action.id.starts_with("accept:")), "{:?}", card.actions);
}

// spec: card-reading/plan-face/task-named-once
#[test]
fn a_plan_card_names_its_task_once() {
    let (state, title) = held_plan(HELD_PLAN);
    let view = render(&state, &LiveSnapshot::default(), Client::Ios, Lang::En, "card:i-1", "");
    let card = card_of(&view);
    assert_eq!(card.title, title);
    assert!(!card.meta.as_deref().unwrap_or_default().contains(&title), "{:?}", card.meta);
    assert!(card.state.is_none(), "it blocks only its own task: {:?}", card.state);
}

#[test]
fn the_opened_plan_story_matches_goldens() {
    let (state, _) = held_plan(LONG_PLAN);
    for (filename, client, expected) in [
        ("card-plan-story.json", Client::Ios, include_str!("../../../fixtures/views/cards/card-plan-story.json")),
        ("card-plan-story-mac.json", Client::Mac, include_str!("../../../fixtures/views/cards/card-plan-story-mac.json")),
        ("card-plan-story-tui.json", Client::Tui, include_str!("../../../fixtures/views/cards/card-plan-story-tui.json")),
    ] {
        assert_golden(filename, &render(&state, &LiveSnapshot::default(), client, Lang::En, "card:i-1", "2026-09-30T10:00:00Z"), expected);
    }
}

fn system_problem(system: alondra_domain_model::SystemCard, body: String) -> DomainState {
    let mut state = fixture();
    let interaction = state.interactions.get_mut(&"i-1".into()).unwrap();
    interaction.author = Author::System;
    interaction.system_card = Some(system);
    interaction.card = spec(alondra_domain_model::CardKind::Problem, "Look at this", "Alondra raised it.");
    interaction.body = body;
    state
}

/// Each opened card, in the three clients and both languages, after checking that it says every name
/// once in the whole of it and never how many more there are.
fn opened_naming_each_once(state: &DomainState, live: &LiveSnapshot, key: &str, names: &[String]) -> Vec<String> {
    let mut opened = vec![];
    for (client, lang) in [Client::Tui, Client::Ios, Client::Mac].into_iter().flat_map(|client| [(client, Lang::En), (client, Lang::Es)]) {
        let shown = serde_json::to_string(&render(state, live, client, lang, key, "")).unwrap();
        for name in names {
            assert_eq!(shown.matches(name.as_str()).count(), 1, "{name} {client:?} {lang:?}: {shown}");
        }
        for rest in 1..=names.len() {
            assert!(!shown.contains(&format!("{rest} more")) && !shown.contains(&format!("{rest} más")), "{client:?} {lang:?} counts the rest: {shown}");
        }
        opened.push(shown);
    }
    opened
}

fn names_each_once(state: &DomainState, names: &[String]) {
    for shown in opened_naming_each_once(state, &LiveSnapshot::default(), "card:i-1", names) {
        assert!(names.iter().all(|name| shown.contains(&format!("- {name}"))), "a compact list: {shown}");
    }
}

// spec: card-reading/whole-lists/the-opened-card-lists-every-name
#[test]
fn the_opened_card_of_a_pull_request_left_open_names_every_failed_check() {
    use alondra_domain_model::{DeliveryTarget, SystemCard, open_pr_delivery::{OpenPrDelivery, PrReadiness}};
    const PR: &str = "github.com/example/repo#12";
    let names: Vec<String> = (1..=8).map(|n| format!("Failed check number {n}")).collect();
    let mut state = golden_fixture();
    let card = state.interactions.find_mut(|_, interaction| matches!(&interaction.payload, InteractionPayload::Delivery { targets, .. }
        if targets.iter().any(|target| matches!(target, DeliveryTarget::PullRequest { pr_id, .. } if pr_id.0 == PR)))).expect("the delivery of PR #12");
    card.author = Author::System;
    card.system_card = Some(SystemCard::OpenPrDelivery);
    card.body = OpenPrDelivery { title: "Validate the ignored parent folder".into(), repository: "example/repo".into(), number: 12,
        readiness: PrReadiness::ChecksFailed { names: names.clone() }, result: Some("The fix is in.".into()) }.to_body();
    let with_checks = |failed: &[String]| {
        let mut live = golden_live();
        let pr = live.pull_requests.iter_mut().find(|pr| pr.id == PR).unwrap();
        pr.checks = failed.iter().map(|name| LiveCheck { name: name.clone(), state: CheckState::Fail })
            .chain([LiveCheck { name: "Lint".into(), state: CheckState::Pass }]).collect();
        live
    };
    for live in [LiveSnapshot::default(), with_checks(&names), with_checks(&names[..3]), with_checks(&[])] {
        opened_naming_each_once(&state, &live, &format!("card:{PR}"), &names);
    }
}

// spec: card-reading/whole-lists/the-opened-card-lists-every-name
#[test]
fn the_opened_card_of_a_batch_left_halfway_names_everything_it_handled() {
    use alondra_domain_model::{SystemCard, orchestrator_batch::{BatchProblem, BatchStop}};
    let names: Vec<String> = (1..=8).map(|n| format!("Handled card number {n}")).collect();
    let problem = BatchProblem { stop: BatchStop::Interrupted, calls: vec!["create_task".into()], subjects: names.clone(), error: String::new() };
    names_each_once(&system_problem(SystemCard::BatchProblem { run: "run".into() }, problem.to_body()), &names);
}

// spec: card-reading/whole-lists/the-opened-card-lists-every-name
#[test]
fn the_opened_card_of_a_mac_without_memory_names_every_node() {
    use alondra_core::machine_incident::{MachineCard, MachineCause};
    let names: Vec<String> = (1..=8).map(|n| format!("Node number {n}")).collect();
    let card = MachineCard { cause: MachineCause::Memory, disk_free: 0, nodes: names.clone(), reason: None, resource: None, minutes: None, still: false, purgeable: 0, wired: 0, swap: 0, others: vec![] };
    names_each_once(&system_problem(alondra_domain_model::SystemCard::Machine, card.to_body()), &names);
}

// spec: card-reading/whole-lists/the-opened-card-lists-every-name
#[test]
fn the_opened_card_of_the_pace_of_usage_names_every_account() {
    use alondra_core::usage::{PaceAccount, PaceCard, PaceStand};
    let names: Vec<String> = (1..=8).map(|n| format!("Account of the team number {n}")).collect();
    let card = PaceCard { accounts: names.iter().map(|name| PaceAccount { name: name.clone(), stand: PaceStand::SignedOut }).collect() };
    names_each_once(&system_problem(alondra_domain_model::SystemCard::OverPace { day: "2026-10-30".into() }, card.to_body()), &names);
}

// spec: card-reading/whole-lists/the-opened-card-lists-every-name
#[test]
fn the_opened_card_of_a_plan_not_reviewed_names_every_plan_that_waits() {
    use alondra_domain_model::{InboxCard, PlanReviewProblem, SystemCard};
    let names: Vec<String> = (1..=8).map(|n| format!("Plan number {n}")).collect();
    let problem = PlanReviewProblem { review_id: "q".into(), task_title: "Index the library".into(), dependents: names.clone() };
    let state = system_problem(SystemCard::Inbox { about: InboxCard::PlanReviewProblem, subject: "q".into(), number: 1 }, problem.to_body());
    names_each_once(&state, &names);
}

// spec: card-reading/plan-detail/nothing-is-said-twice
#[test]
fn the_name_of_the_task_is_said_once_on_an_opened_plan_card() {
    let (mut state, title) = held_plan(LONG_PLAN);
    let told = |state: &DomainState, client| {
        let view = render(state, &LiveSnapshot::default(), client, Lang::Es, "card:i-1", "");
        view.sections.iter().filter(|section| section.id == "context")
            .map(|section| serde_json::to_string(section).unwrap()).collect::<String>()
    };
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        assert!(!told(&state, client).contains(&title), "{client:?}: the card's title already names the task");
    }
    let named = "Ship the large card";
    state.tasks.get_mut(&"t-1".into()).unwrap().title = named.into();
    for client in [Client::Ios, Client::Mac] {
        assert!(told(&state, client).contains(named), "{client:?}: nothing else names the task");
    }
    assert!(!told(&state, Client::Tui).contains(named), "the terminal names the task under the title");
}
