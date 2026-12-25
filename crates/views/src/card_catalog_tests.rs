use super::card_reading_tests::{against_known, card_text, check, generic_lines, CardText};
use super::client_language_tests::system_fixture;
use super::problem_card_language_tests::{every_start_problem, state_with};
use super::*;
use alondra_domain_model::{CardKind, CardSpec, ContentKind, Hold, StartProblem, SystemCard, SystemCardKind};

/// A task title as long as a task title can be.
pub(super) const LONG_TITLE: &str = "Revisar el pago con tarjeta y Apple Pay en la app de reservas, en su web pública";
const FIXTURE_TITLE: &str = "Publicar la versión";
const CARD: &str = "i-1";
const KNOWN_FAILURES: &str = include_str!("card_reading_known.txt");

/// The card types of other families, each with the reason it stays out of the catalog.
const LEFT_OUT: [(SystemCardKind, &str); 8] = [
    (SystemCardKind::NodePause, "a pause the user asked for"),
    (SystemCardKind::OverPace, "a decision about the week's usage pace"),
    (SystemCardKind::PaceResume, "a decision about the week's usage pace"),
    (SystemCardKind::OpenPrDelivery, "a delivery, which its own specs describe"),
    (SystemCardKind::SpecChange, "a change to specs, which its own specs describe"),
    (SystemCardKind::Stalled, "read by the orchestrator"),
    (SystemCardKind::RefusedCards, "read by the orchestrator"),
    (SystemCardKind::Unknown, "a card no daemon builds"),
];

pub(super) struct Entry {
    pub(super) name: String,
    pub(super) kind: Option<SystemCardKind>,
    pub(super) state: DomainState,
}

fn snake(name: &str) -> String {
    let mut snake = String::new();
    for (index, character) in name.chars().enumerate() {
        if character.is_uppercase() && index > 0 {
            snake.push('_');
        }
        snake.extend(character.to_lowercase());
    }
    snake
}

fn variant(problem: &StartProblem) -> String {
    let debug = format!("{problem:?}");
    let name = snake(debug.split([' ', '{']).next().unwrap_or_default());
    match problem {
        StartProblem::StageStartRefused { role, .. } => format!("{name}.{}", snake(&format!("{role:?}"))),
        _ => name,
    }
}

/// The same state with every task named `LONG_TITLE`, in the task and in what its cards stored.
fn with_long_title(mut state: DomainState) -> DomainState {
    let tasks: Vec<_> = state.tasks.values().filter(|task| task.title == FIXTURE_TITLE).map(|task| task.id.clone()).collect();
    for id in tasks {
        state.tasks.get_mut(&id).unwrap().title = LONG_TITLE.into();
    }
    let interactions: Vec<_> = state.interactions.values().map(|interaction| interaction.id.clone()).collect();
    for id in interactions {
        let interaction = state.interactions.get_mut(&id).unwrap();
        let stored = serde_json::to_string(&*interaction).unwrap().replace(FIXTURE_TITLE, LONG_TITLE);
        *interaction = serde_json::from_str(&stored).unwrap();
    }
    state
}

/// A node asks to run a command; a destructive one says so first, as the held prompt words it.
fn permission(destructive: bool) -> DomainState {
    use alondra_core::allow_for_task::AllowForTask;
    let mut state = fixture();
    state.tasks.get_mut(&"t-1".into()).unwrap().title = FIXTURE_TITLE.into();
    let (title, command, risks) = if destructive {
        ("⚠️ destructivo · Bash: Reset the branch to origin/main", "git reset --hard origin/main",
            "- `reset --hard`: descarta todos los cambios sin commit\n\n")
    } else {
        ("Bash: Run the tests of the app", "bazelisk test //apple:AlondraiOSTests", "")
    };
    let interaction = state.interactions.get_mut(&CARD.into()).unwrap();
    interaction.card = CardSpec::new(CardKind::Authorize, title).content(ContentKind::Command, &format!("{risks}{command}"));
    interaction.card.allow_for_task = Some(AllowForTask::Exact { command: command.into(), cwd: "/Users/ana/app/.claude/worktrees/t-1".into() });
    interaction.card.allow_always = (!destructive).then(|| alondra_core::allow_always::AllowAlways::Offered {
        repo: "app".into(), rules: vec!["bazelisk test *".into()], quiet: vec![] });
    interaction.body = format!("{title}\n\n{risks}```\n{command}\n```");
    interaction.blocking = true;
    interaction.payload = InteractionPayload::Question { options: Hold::Permission.permission_offering(!destructive, true), answer: None };
    state.holds.insert(CARD.into(), Hold::Permission);
    state
}

/// The cards of a problem that share their type with another one: a node stopped past the limit,
/// a question nobody answered and plans nobody reviewed.
fn node_stopped_and_orchestrator_cards() -> Vec<(&'static str, DomainState)> {
    use alondra_domain_model::orchestrator_cards::UnansweredProblem;
    let with = |edit: &dyn Fn(&mut alondra_domain_model::Interaction)| {
        let mut state = system_fixture(SystemCardKind::TurnEnded);
        edit(state.interactions.get_mut(&CARD.into()).unwrap());
        state
    };
    let stopped = with(&|card| *card = alondra_domain_model::stopped_card(CARD.into(), &"t-1".into(), FIXTURE_TITLE,
        "a delivery or a question", Some("I will wait."), Some("example/repo#7"), card.revision));
    let inbox = |about, body: String| with(&move |card| {
        card.system_card = Some(SystemCard::Inbox { about, subject: "t-1".into(), number: 1 });
        card.body = body.clone();
    });
    let unanswered = UnansweredProblem { question_id: "q-1".into(), task_title: FIXTURE_TITLE.into(), question: "Which branch?".into() }.to_body();
    let review = alondra_domain_model::PlanReviewProblem { task_title: FIXTURE_TITLE.into(), dependents: vec!["Publicar la web".into()], review_id: "i-2".into() };
    vec![
        ("turn_ended.stopped", stopped),
        ("inbox.unanswered", inbox(alondra_domain_model::InboxCard::UnansweredProblem, unanswered)),
        ("inbox.plan_review", inbox(alondra_domain_model::InboxCard::PlanReviewProblem, serde_json::to_string(&review).unwrap())),
    ]
}

/// Every Done, Problem and Permission card Alondra can show, and the cards of a node that stopped.
pub(super) fn catalog() -> Vec<Entry> {
    let mut entries = vec![];
    for kind in SystemCardKind::ALL.into_iter().filter(|kind| !LEFT_OUT.iter().any(|(left, _)| left == kind)) {
        if kind == SystemCardKind::StartProblem {
            for problem in every_start_problem() {
                entries.push(Entry { name: format!("start_problem.{}", variant(&problem)), kind: Some(kind), state: with_long_title(state_with(&problem)) });
            }
            continue;
        }
        entries.push(Entry { name: snake(&format!("{kind:?}")), kind: Some(kind), state: with_long_title(system_fixture(kind)) });
    }
    let mut signed_out = system_fixture(SystemCardKind::HostLost);
    signed_out.interactions.get_mut(&CARD.into()).unwrap().system_card = Some(SystemCard::HostLost { signed_out: true });
    entries.push(Entry { name: "host_lost.signed_out".into(), kind: Some(SystemCardKind::HostLost), state: with_long_title(signed_out) });
    for (name, state) in node_stopped_and_orchestrator_cards() {
        let kind = state.interactions[&CARD.into()].system_card.as_ref().map(SystemCard::kind);
        entries.push(Entry { name: name.into(), kind, state: with_long_title(state) });
    }
    entries.push(Entry { name: "permission".into(), kind: None, state: with_long_title(permission(false)) });
    entries.push(Entry { name: "permission.destructive".into(), kind: None, state: with_long_title(permission(true)) });
    entries
}

/// The card types of the three families that `built` leaves out, by name.
fn missing(built: &[SystemCardKind]) -> Vec<String> {
    SystemCardKind::ALL.into_iter()
        .filter(|kind| !LEFT_OUT.iter().any(|(left, _)| left == kind) && !built.contains(kind))
        .map(|kind| format!("{kind:?}"))
        .collect()
}

pub(super) fn detail(entry: &Entry, client: Client, lang: Lang) -> View {
    render(&entry.state, &LiveSnapshot { mac_name: Some("studio-mac".into()), ..LiveSnapshot::default() }, client, lang, &format!("card:{CARD}"), "")
}

fn lang_name(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "en",
        Lang::Es => "es",
    }
}

fn client_name(client: Client) -> &'static str {
    match client {
        Client::Tui => "tui",
        Client::Ios => "ios",
        Client::Mac => "mac",
    }
}

fn node_wrote(entry: &Entry) -> bool {
    let interaction = &entry.state.interactions[&CARD.into()];
    !entry.state.holds.contains_key(&interaction.id) && matches!(interaction.author, Author::Agent { .. })
}

/// The catalog as one client draws it in one language: each card's name with its view.
fn document(client: Client, lang: Lang) -> serde_json::Value {
    serde_json::Value::Array(catalog().iter().map(|entry| serde_json::json!({ "name": entry.name, "view": detail(entry, client, lang) })).collect())
}

// spec: card-reading/gallery/catalog-holds-every-type [unit]
#[test]
fn the_catalog_holds_every_card_type_of_the_three_families_in_both_languages() {
    let catalog = catalog();
    let built: Vec<SystemCardKind> = catalog.iter().filter_map(|entry| entry.kind).collect();
    assert_eq!(missing(&built), Vec::<String>::new());
    for name in ["host_lost", "session_never_starts", "start_problem.launch_failed", "request_done", "request_tasks", "turn_ended", "permission", "permission.destructive"] {
        assert!(catalog.iter().any(|entry| entry.name == name), "{name} is in the catalog");
    }
    for entry in &catalog {
        for lang in [Lang::En, Lang::Es] {
            let view = detail(entry, Client::Ios, lang);
            assert!(view.sections.iter().any(|section| section.id == "card"), "{} {}: the detail holds its card", entry.name, lang_name(lang));
        }
    }
}

// spec: card-reading/gallery/new-type-joins-the-catalog [unit]
#[test]
fn a_card_type_missing_from_the_catalog_fails_with_its_name() {
    let built: Vec<SystemCardKind> = catalog().iter().filter_map(|entry| entry.kind).filter(|kind| *kind != SystemCardKind::HostLost).collect();
    assert_eq!(missing(&built), ["HostLost"]);
}

// spec: card-reading/gallery/longest-task-title [unit]
#[test]
fn the_catalog_names_its_tasks_with_the_longest_title_a_task_can_have() {
    assert_eq!(LONG_TITLE.chars().count(), 80);
    for entry in catalog().iter().filter(|entry| entry.state.tasks.values().any(|task| task.title == LONG_TITLE)) {
        for lang in [Lang::En, Lang::Es] {
            let shown = serde_json::to_string(&detail(entry, Client::Ios, lang)).unwrap();
            assert!(shown.contains(LONG_TITLE), "{} {}: the detail holds the task's whole title", entry.name, lang_name(lang));
        }
    }
}

#[test]
fn every_card_of_the_catalog_says_its_task_under_the_title_and_its_sender_and_mac_in_the_header() {
    for entry in catalog() {
        let interaction = &entry.state.interactions[&CARD.into()];
        let task = match &interaction.scope {
            alondra_domain_model::Scope::Task { task_id } => entry.state.tasks.get(task_id),
            alondra_domain_model::Scope::Orchestrator { .. } => None,
        };
        let sender = if matches!(interaction.author, Author::Agent { .. }) { "Nodo · studio-mac" } else { "Alondra · studio-mac" };
        for client in [Client::Tui, Client::Ios, Client::Mac] {
            let view = detail(&entry, client, Lang::Es);
            let Some(Item::Card(card)) = view.sections[0].items.first() else { panic!("{} has no card", entry.name) };
            assert_eq!(card.badges.iter().map(|badge| badge.text.as_str()).collect::<Vec<_>>(), [sender], "{}", entry.name);
            assert!(!card.title_is_separate, "{}: a line under the title", entry.name);
            if let Some(task) = task {
                assert!(card.meta.as_deref().is_some_and(|meta| meta.starts_with(&task.title)), "{}: {:?}", entry.name, card.meta);
            }
            assert!(!view.sections.iter().filter(|section| section.id == "context").flat_map(|section| &section.items)
                .any(|item| matches!(item, Item::Facts(_))), "{}: the task again", entry.name);
            if entry.name.starts_with("permission") {
                assert_eq!(card.content_row.is_none(), client == Client::Mac, "{}: the command twice", entry.name);
                assert!(card.actions.iter().chain(&card.more).filter(|action| action.option_id.is_some())
                    .all(|action| action.description.is_some()), "{}: an option without description", entry.name);
            }
        }
    }
}

#[test]
fn the_apps_get_the_raw_detail_apart_folded_and_the_terminal_keeps_it_in_the_content() {
    let catalog = catalog();
    let entry = catalog.iter().find(|entry| entry.name == "start_problem.launch_failed").expect("in the catalog");
    let raw = |view: &View, id: &str| view.sections.iter().filter(|section| section.id == id).flat_map(|section| &section.items)
        .any(|item| matches!(item, Item::Markdown(markdown) if markdown.text.contains("spawn failed")));
    for client in [Client::Ios, Client::Mac] {
        let view = detail(entry, client, Lang::Es);
        let at = view.sections.iter().position(|section| section.id == "technical").expect("a section of its own");
        assert!(view.sections[at].collapsed);
        assert!(view.sections[at + 1..].iter().all(|section| section.id == "history"), "last before the history");
        assert!(raw(&view, "technical") && !raw(&view, "content"), "said once");
    }
    let terminal = detail(entry, Client::Tui, Lang::Es);
    assert!(raw(&terminal, "content") && !terminal.sections.iter().any(|section| section.id == "technical"));
}

fn shown(entry: &str, lang: Lang) -> (String, Option<String>, String) {
    let catalog = catalog();
    let entry = catalog.iter().find(|built| built.name == entry).unwrap();
    let view = detail(entry, Client::Ios, lang);
    let Some(Item::Card(card)) = view.sections[0].items.first() else { panic!("{} has no card", entry.name) };
    let rest = serde_json::to_string(&view.sections.iter().filter(|section| !matches!(section.id.as_str(), "card" | "context" | "history")).collect::<Vec<_>>()).unwrap();
    (card.title.clone(), card.why.clone(), rest)
}

#[test]
fn a_permission_says_what_its_command_does_in_the_readers_language_with_its_risks_in_the_message() {
    let (title, why, rest) = shown("permission.destructive", Lang::Es);
    assert_eq!(title, "Borrar los cambios sin guardar de su carpeta");
    assert_eq!(why.as_deref(), Some("Lo que no esté en un commit se pierde. En palabras del nodo: «Reset the branch to origin/main»."));
    assert!(rest.contains("```\\ngit reset --hard origin/main\\n```"), "{rest}");
    assert!(!rest.contains("Borra los cambios") && !rest.contains("````"), "the command once, on its own: {rest}");
    assert_eq!(shown("permission.destructive", Lang::En).0, "Discard the uncommitted changes of its folder");
    assert_eq!(shown("permission", Lang::Es).0, "Ejecutar bazelisk test");
    assert_eq!(shown("permission", Lang::En).0, "Run bazelisk test");
}

#[test]
fn a_done_card_is_titled_by_what_was_done_and_says_where_its_changes_are() {
    let (title, why, rest) = shown("request_done", Lang::Es);
    assert_eq!((title.as_str(), why.as_deref()), ("Subida la versión 1.2 a TestFlight", Some("Los cambios ya están fusionados: PR #12.")));
    assert!(rest.contains("build 34") && !rest.contains(LONG_TITLE), "what was delivered, not the task again: {rest}");
    assert_eq!(shown("request_tasks", Lang::Es).0, "He creado la tarea de tu petición");
    assert_eq!(shown("ended_unanswered", Lang::Es).1.as_deref(), Some("El trabajo terminó antes de que respondieras a «¿Qué base de datos usamos?»."));
}

/// `CARD_CATALOG_RECORD` writes the catalog to the test's outputs instead of comparing it.
// spec: card-reading/gallery/catalog-holds-every-type [unit]
#[test]
fn the_card_catalog_matches_its_goldens() {
    let goldens = [
        ("tui", "en", include_str!("../../../fixtures/views/card-catalog/card-catalog-tui-en.json")),
        ("tui", "es", include_str!("../../../fixtures/views/card-catalog/card-catalog-tui-es.json")),
        ("ios", "en", include_str!("../../../fixtures/views/card-catalog/card-catalog-ios-en.json")),
        ("ios", "es", include_str!("../../../fixtures/views/card-catalog/card-catalog-ios-es.json")),
        ("mac", "en", include_str!("../../../fixtures/views/card-catalog/card-catalog-mac-en.json")),
        ("mac", "es", include_str!("../../../fixtures/views/card-catalog/card-catalog-mac-es.json")),
    ];
    let record = std::env::var_os("CARD_CATALOG_RECORD").is_some();
    let mut differ = vec![];
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        for lang in [Lang::En, Lang::Es] {
            let rendered = document(client, lang);
            let filename = format!("card-catalog-{}-{}.json", client_name(client), lang_name(lang));
            if record {
                let out = std::path::PathBuf::from(std::env::var("TEST_UNDECLARED_OUTPUTS_DIR").expect("record through Bazel"));
                std::fs::write(out.join(&filename), format!("{}\n", serde_json::to_string_pretty(&rendered).unwrap())).unwrap();
                continue;
            }
            let (_, _, stored) = goldens.iter().find(|(c, l, _)| *c == client_name(client) && *l == lang_name(lang)).unwrap();
            if serde_json::from_str::<serde_json::Value>(stored).ok() != Some(rendered) {
                differ.push(filename);
            }
        }
    }
    assert!(differ.is_empty(), "{differ:?} differ from the catalog: record it again with CARD_CATALOG_RECORD");
}

// spec: card-reading/check/reads-the-whole-catalog [unit]
#[test]
fn the_check_reads_every_card_of_the_catalog_in_both_languages() {
    let catalog = catalog();
    let mut found = BTreeMap::new();
    let mut read = 0;
    for lang in [Lang::En, Lang::Es] {
        let texts: Vec<(String, CardText)> = catalog.iter()
            .map(|entry| (format!("{} {}", entry.name, lang_name(lang)), card_text(&detail(entry, Client::Ios, lang), node_wrote(entry))))
            .collect();
        for (name, text) in &texts {
            read += 1;
            let failures = check(text);
            if !failures.is_empty() {
                found.insert(name.clone(), failures);
            }
        }
        for (name, failures) in generic_lines(texts.iter().map(|(name, text)| (name.as_str(), text))) {
            found.entry(name).or_insert_with(Vec::new).extend(failures);
        }
    }
    assert_eq!(read, catalog.len() * 2);
    let problems = against_known(&found, KNOWN_FAILURES);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
