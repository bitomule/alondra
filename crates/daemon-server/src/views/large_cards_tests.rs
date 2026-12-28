//! Cards heavier than an answer, as the daemon answers for them.
use super::VIEW_BUDGET_BYTES;
use super::cache::{Cache, Input};
use super::routes::answer;
use alondra_core::clock::VirtualRuntime;
use alondra_domain_model::specs::{SpecCheck, SpecContent, SpecDirs, SpecFiles, SpecLevel};
use alondra_domain_model::{
    Actor, Author, CardKind, CardSpec, Command, CommandEnvelope, ContentKind, DeliveredScenario, DeliveredSpec, DeliveredValidation, DeliveryTarget, DomainState,
    ExecutionRole, Hold, Interaction, InteractionId, InteractionPayload, LaunchPlan, MergeMethod, PROTOCOL_VERSION, PrState, PullRequest, QuestionOption, ReadSnapshot,
    Recipient, Scope, StartProblem, start_problem,
};
use alondra_domain_rules::Apply as _;
use alondra_view_model::{BuildError, Client, ClientCapabilities, Item, Lang, Link, LiveSnapshot, MapBlock, RenderContext, SpecMap, Transport, View};
use axum::http::StatusCode;
use std::sync::Arc;

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const CLIENTS: [Client; 3] = [Client::Ios, Client::Mac, Client::Tui];

fn apply(state: &mut DomainState, actor: Actor, command: Command) {
    state.execute(&actor, &CommandEnvelope {
        protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: format!("c-{}", state.revision).into(),
        expected_revision: state.revision, command,
    }).unwrap();
}

/// Task t-1, «Refund policy», under way.
fn at_work() -> DomainState {
    let mut state = DomainState::new("epoch");
    apply(&mut state, Actor::User { user_id: "user".into() }, Command::CreateRequest {
        request_id: "r-1".into(), body: "Refund policy".into(), auto_merge: false, maintenance: false, message: false,
    });
    apply(&mut state, Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: "t-1".into(), request_id: "r-1".into(), title: "Refund policy".into(), agent_id: None, review_prs: false,
        dependencies: Default::default(), stack: None, launch: Some(LaunchPlan::new("node", "/tmp")),
    });
    state
}

fn question() -> InteractionPayload {
    let option = |id: &str, label: &str| QuestionOption { id: id.into(), label: label.into(), description: None };
    InteractionPayload::Question { options: vec![option("pay", "Pay it back"), option("keep", "Keep it")], answer: None }
}

fn delivery(targets: Vec<DeliveryTarget>) -> InteractionPayload {
    InteractionPayload::Delivery { targets, is_final: true, acceptance: None, feedback: vec![] }
}

fn text_target() -> Vec<DeliveryTarget> {
    vec![DeliveryTarget::Text { text: "Refunds are paid".into() }]
}

fn waits(state: &mut DomainState, id: &str, card: CardSpec, payload: InteractionPayload) {
    let order = state.interactions.len() as u64 + 1;
    state.interactions.insert(id.into(), Interaction {
        attachments: vec![], id: id.into(), scope: Scope::Task { task_id: "t-1".into() }, author: Author::System, recipient: Recipient::User,
        body: "Refund policy".into(), blocking: matches!(payload, InteractionPayload::Question { .. }), subject: None, payload,
        revision: 1, order, withdrawn: false, card, clarification: None, snoozed_until: None,
        resurfaced_at_revision: None, system_card: None, shortened: false,
    });
}

fn with(card: CardSpec, payload: InteractionPayload) -> DomainState {
    let mut state = at_work();
    waits(&mut state, "i-1", card, payload);
    state
}

fn held(hold: Hold, kind: ContentKind, body: &str) -> DomainState {
    let card = CardSpec::new(CardKind::Review, "Review it").why("It pays refunds.").content(kind, body);
    let mut state = with(card, InteractionPayload::Question { options: hold.options_offering(false), answer: None });
    state.holds.insert("i-1".into(), hold);
    state
}

fn asked(kind: ContentKind, body: &str) -> DomainState {
    with(CardSpec::new(CardKind::Decide, "Choose a policy").why("It pays refunds.").content(kind, body), question())
}

fn delivered(body: &str) -> DomainState {
    let targets = text_target();
    with(CardSpec::delivery("Refunds are paid", &targets, true).content(ContentKind::Report, body), delivery(targets))
}

fn pull_request(body: &str) -> DomainState {
    let id = alondra_domain_model::hosted_pr_id("github.com", "ana/shop", 12);
    let targets = vec![DeliveryTarget::PullRequest { pr_id: id.clone(), head: HEAD.into() }];
    let mut state = with(CardSpec::delivery("Refunds are paid", &targets, true).content(ContentKind::Report, body), delivery(targets));
    state.pull_requests.insert(id.clone(), PullRequest::registered(id.clone(), "t-1".into(), "github.com".into(), "ana/shop".into(), 12, HEAD.into(), "main".into(),
        PrState::Open, None, vec![MergeMethod::Squash]));
    state.tasks.get_mut(&"t-1".into()).unwrap().pr_id = Some(id);
    state
}

fn refused_start(error: &str) -> DomainState {
    let problem = StartProblem::StageStartRefused { role: ExecutionRole::Implementer, error: error.into() };
    with(start_problem::card("Refund policy", &problem, None, Lang::En), InteractionPayload::Question { options: start_problem::options(&problem, Lang::En), answer: None })
}

fn long(bytes: usize, line: impl Fn(usize) -> String) -> String {
    let mut text = String::with_capacity(bytes);
    for n in 0.. {
        let next = line(n);
        if text.len() + next.len() > bytes { break; }
        text.push_str(&next);
    }
    text
}

fn paragraphs(bytes: usize) -> String {
    long(bytes, |n| format!("Paragraph {n} of the refund policy.\n\n"))
}

struct Daemon {
    cache: Cache,
    read: ReadSnapshot,
    live: LiveSnapshot,
}

impl Daemon {
    fn of(state: DomainState) -> Self {
        crate::engine_tests::wired();
        Self { cache: Cache::default(), read: ReadSnapshot::build(Arc::new(state)), live: LiveSnapshot::default() }
    }

    fn render(&self, key: &str, client: Client, capabilities: &str, lang: Lang) -> Result<View, BuildError> {
        let input = Input::of(&self.read, &self.live).with_capabilities(ClientCapabilities::parse(capabilities).unwrap());
        self.cache.render_from(key, &self.read, &self.live, &input, client, lang, Transport::Loopback)
    }

    async fn answer(&self, key: &str, client: Client, capabilities: &str) -> (StatusCode, Vec<u8>) {
        let response = answer(&self.cache, key, self.render(key, client, capabilities, Lang::En), None, Lang::En);
        (response.status(), axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap().to_vec())
    }

    async fn view(&self, key: &str, client: Client, capabilities: &str) -> View {
        let (status, bytes) = self.answer(key, client, capabilities).await;
        assert_eq!(status, StatusCode::OK, "{key} for {client:?}: {}", String::from_utf8_lossy(&bytes[..bytes.len().min(300)]));
        assert!(bytes.len() <= VIEW_BUDGET_BYTES, "{key} for {client:?} takes {}", bytes.len());
        serde_json::from_slice(&bytes).unwrap()
    }

    /// The screen and each of its parts, in order.
    async fn parts(&self, key: &str, client: Client, capabilities: &str) -> Vec<View> {
        let mut parts = vec![self.view(key, client, capabilities).await];
        let further: Vec<String> = links(&parts[0]).into_iter().map(|(_, key)| key).filter(|key| key.contains(":part-")).collect();
        for key in further { parts.push(self.view(&key, client, capabilities).await); }
        parts
    }

    /// The screen as the app would get it with no limit.
    fn whole(&self, key: &str, client: Client, capabilities: &str) -> View {
        let mut view = crate::screens::get().build(key, RenderContext {
            domain: self.read.state(), index: self.read.index(), live: &self.live, client, lang: Lang::En, cursor: "c1.x", rendered_at: "", transport: Transport::Loopback,
        }).unwrap();
        ClientCapabilities::parse(capabilities).unwrap().adapt_view(&mut view, Lang::En);
        view
    }
}

fn links(view: &View) -> Vec<(String, String)> {
    view.sections.iter().filter(|section| section.id == "documents").flat_map(|section| &section.items)
        .flat_map(|item| match item { Item::Facts(facts) => facts.items.clone(), _ => vec![] })
        .filter_map(|fact| match fact.link { Some(Link::View { key }) => Some((fact.value, key)), _ => None }).collect()
}

fn last_text(view: &View, id: &str) -> Option<String> {
    let section = view.sections.iter().find(|section| section.id == id)?;
    match section.items.last()? { Item::Markdown(markdown) => Some(markdown.text.clone()), _ => None }
}

/// The message and every button of a card, wherever they are drawn. The row that counts what its
/// content holds is not one of them.
fn decision(view: &View) -> (Option<String>, Vec<Item>) {
    let items = view.sections.iter().flat_map(|section| &section.items).filter_map(|item| match item {
        Item::Card(card) => Some(Item::Card(alondra_view_model::Card { content_row: None, ..card.clone() })),
        Item::Actions(_) => Some(item.clone()),
        _ => None,
    });
    (view.title.clone(), items.collect())
}

/// How many times each of the `count` pieces named `<name>-00000 ` is said over the parts, in reading order.
fn said(parts: &[View], name: &str) -> Vec<usize> {
    let mark = format!("{name}-");
    parts.iter().flat_map(|part| {
        let text = serde_json::to_string(&part.sections).unwrap();
        text.match_indices(&mark).map(|(at, _)| text[at + mark.len()..at + mark.len() + 5].parse().unwrap()).collect::<Vec<usize>>()
    }).collect()
}

// spec: view-protocol/large-cards/long-section [unit]
#[tokio::test]
async fn a_card_with_a_very_long_section_opens_with_its_buttons_and_the_way_to_the_rest() {
    let table = |bytes: usize| format!("| Order | Refund |\n| --- | --- |\n{}", long(bytes, |n| format!("| {n} | {n} EUR |\n")));
    let code = |bytes: usize| long(bytes, |n| format!("pay --order {n}\n"));
    let diff = |bytes: usize| long(bytes, |n| format!("+refund(order, {n})\n"));
    let sections: [(&str, &dyn Fn(usize) -> DomainState); 8] = [
        ("result summary", &|bytes| delivered(&paragraphs(bytes))),
        ("pull request report", &|bytes| pull_request(&paragraphs(bytes))),
        ("plan", &|bytes| held(Hold::Plan, ContentKind::Plan, &paragraphs(bytes))),
        ("technical detail", &|bytes| refused_start(&paragraphs(bytes))),
        ("command", &|bytes| held(Hold::Permission, ContentKind::Command, &code(bytes))),
        ("diff", &|bytes| asked(ContentKind::Diff, &diff(bytes))),
        ("table", &|bytes| asked(ContentKind::Report, &table(bytes))),
        ("single line without a space", &|bytes| asked(ContentKind::Report, &"a".repeat(bytes))),
    ];
    for (section, state) in sections {
        let (short, large) = (Daemon::of(state(200)), Daemon::of(state(1_000_000)));
        for client in CLIENTS {
            let (short, first) = (short.view("card:i-1", client, "").await, large.view("card:i-1", client, "").await);
            assert_eq!(decision(&first), decision(&short), "{section} for {client:?}");
            assert!(!decision(&first).1.is_empty(), "{section} for {client:?} has buttons");
            let pointed = first.sections.iter().filter(|held| last_text(&first, &held.id).as_deref() == Some("This is long and goes on in “Part 2 of 2”, under Documents.")).count();
            assert_eq!(pointed, 1, "{section} for {client:?} says where it goes on");
            let mut wanted = links(&short);
            wanted.push(("Part 2 of 2".into(), "delivery_spec:card:i-1:part-2".into()));
            assert_eq!(links(&first), wanted, "{section} for {client:?}");
        }
    }
}

// spec: view-protocol/large-cards/other-screens-of-a-card [unit]
#[tokio::test]
async fn the_report_beside_a_plan_is_divided() {
    let targets = text_target();
    let report = long(1_000_000, |n| format!("line-{n:05} of the report\n"));
    let count = report.lines().count();
    let card = CardSpec::delivery("Refunds are paid", &targets, true).content(ContentKind::Report, &report).plan("- [ ] Pay it back\n");
    let parts = Daemon::of(with(card, delivery(targets))).parts("document:i-1.report", Client::Ios, "").await;
    assert!(parts.len() >= 2);
    assert_eq!(said(&parts, "line"), (0..count).collect::<Vec<_>>());
}

// spec: view-protocol/large-cards/other-screens-of-a-card [unit]
#[tokio::test]
async fn a_spec_of_a_delivery_is_divided() {
    let mut state = delivered("Done");
    let scenarios = 100;
    state.tasks.get_mut(&"t-1".into()).unwrap().validation.delivered.push(DeliveredValidation {
        delivery: "i-1".into(), head: HEAD.into(), suites: vec![], outside: vec![], ignored: 0, sections: vec![], probata: None,
        specs: vec![DeliveredSpec {
            id: "billing.refunds".into(), path: "specs/billing/refunds.feature".into(), title: "Refunds".into(), source: None, base: None,
            parts: Default::default(), base_parts: Default::default(), decisions: Default::default(),
            scenarios: (0..scenarios).map(|n| DeliveredScenario {
                id: format!("billing.refunds/case-{n:05}"), title: format!("Case {n}"), steps: vec![format!("Then {}", "it is paid back ".repeat(800))], states: vec![("passes".into(), "valid".into())],
                tests: vec![], judged: None, verdicts: vec![],
            }).collect(),
        }],
    });
    let daemon = Daemon::of(state);
    let ids = |views: &[View]| views.iter().flat_map(|view| &view.sections).flat_map(|section| &section.items)
        .filter_map(|item| match item { Item::SpecSheet(sheet) => Some(sheet.all_scenarios().map(|scenario| scenario.id.clone()).collect::<Vec<_>>()), _ => None }).flatten().collect::<Vec<_>>();
    let parts = daemon.parts("delivery_spec:i-1:billing.refunds", Client::Ios, "").await;
    assert!(parts.len() >= 2);
    assert_eq!(ids(&parts).len(), scenarios);
    assert_eq!(ids(&parts), ids(&[daemon.whole("delivery_spec:i-1:billing.refunds", Client::Ios, "")]));
}

/// The approved specs of the task: `count` files of `bytes` each.
fn with_specs(probata: bool, count: usize, bytes: usize) -> DomainState {
    let mut state = at_work();
    let files: SpecFiles = (0..count).map(|n| {
        let text = format!("@spec:billing.refunds-{n:05}\nFeature: Refunds {n}\n\n  @id:paid\n  Scenario: Paid {n}\n    Given a paid order\n    When it is refunded\n    Then file-{n:05} {}\n",
            "is paid back ".repeat(bytes / 13));
        (format!("specs/billing/refunds-{n}.feature"), Some(SpecContent::Text(text)))
    }).collect();
    let before = files.keys().map(|path| (path.clone(), None)).collect();
    let check = SpecCheck { before, dirs: SpecDirs { specs: "specs".into(), decisions: None, reference: None, probata }, ..SpecCheck::default() };
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.approve(&InteractionId::from("i-1"), 1, SpecLevel::Light, &files, &check);
    state
}

// spec: view-protocol/large-cards/other-screens-of-a-card [unit]
#[tokio::test]
async fn the_specs_of_a_task_are_divided_where_no_map_is_drawn() {
    let parts = Daemon::of(with_specs(true, 50, 20_000)).parts("task_specs:t-1", Client::Ios, "").await;
    assert!(parts.len() >= 2);
    let mut files = said(&parts, "file");
    files.sort_unstable();
    assert_eq!(files, (0..50).collect::<Vec<_>>());
}

fn map_of(view: &View) -> &SpecMap {
    view.sections.iter().flat_map(|section| &section.items).find_map(|item| match item { Item::SpecMap(map) => Some(&**map), _ => None }).expect("a map")
}

// spec: view-protocol/large-cards/other-screens-of-a-card [unit]
#[tokio::test]
async fn the_map_of_the_specs_is_divided_where_it_is_drawn() {
    let daemon = Daemon::of(with_specs(false, 50, 20_000));
    let whole = daemon.whole("task_specs:t-1", Client::Mac, "spec_map");
    let parts = daemon.parts("task_specs:t-1", Client::Mac, "spec_map").await;
    assert!(parts.len() >= 2);
    let ids = |view: &View| map_of(view).nodes.iter().map(|node| (node.id.clone(), node.title.clone())).collect::<Vec<_>>();
    assert_eq!(ids(&parts[0]), ids(&whole), "the first part draws every element");
    for node in map_of(&whole).nodes.iter().filter(|node| !node.blocks.is_empty()) {
        let told: Vec<MapBlock> = parts.iter().filter_map(|part| map_of(part).node(&node.id)).flat_map(|held| &held.blocks)
            .filter(|block| !matches!(block, MapBlock::Notice { link: Some(Link::View { key }), .. } if key.contains(":part-"))).cloned().collect();
        assert_eq!(told, node.blocks, "{} is told once", node.id);
    }
}

// spec: view-protocol/large-cards/part-that-is-not-there [unit]
#[tokio::test]
async fn a_part_a_card_does_not_have_is_not_found() {
    let daemon = Daemon::of(delivered(&paragraphs(1_000_000)));
    assert_eq!(daemon.parts("card:i-1", Client::Ios, "").await.len(), 2);
    let (status, body) = daemon.answer("delivery_spec:card:i-1:part-3", Client::Ios, "").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&body).unwrap()["code"], "not_found");
}

fn lines_with(log: &alondra_foundation::log::RunLog, text: &str) -> Vec<String> {
    log.lines().into_iter().filter(|line| line.contains(text)).collect()
}

// spec: view-protocol/large-cards/division-is-logged [unit]
#[test]
fn dividing_a_card_leaves_its_key_in_the_log_once() {
    VirtualRuntime::new(1_000_000).unwrap().block_on(async {
        let log = alondra_foundation::log::record_run();
        let daemon = Daemon::of(delivered(&paragraphs(1_000_000)));
        for _ in 0..2 { daemon.view("card:i-1", Client::Ios, "").await; }
        let lines = lines_with(&log, "view divided");
        let [line] = &lines[..] else { panic!("one line expected: {lines:?}") };
        assert!(line.contains("view divided: key=card:i-1 bytes=10"), "{line}");
        assert!(line.ends_with("budget=761856 parts=2"), "{line}");
        assert!(lines_with(&log, "refund policy").is_empty() && lines_with(&log, "Refund").is_empty(), "the log holds no word of the card");
    });
}

// spec: view-protocol/large-cards/refusal-is-logged [unit]
#[test]
fn a_refusal_for_size_leaves_the_whole_key_in_the_log() {
    VirtualRuntime::new(1_000_000).unwrap().block_on(async {
        let log = alondra_foundation::log::record_run();
        let mut state = at_work();
        state.tasks.get_mut(&"t-1".into()).unwrap().title = "a".repeat(800_000);
        let (status, body) = Daemon::of(state).answer("task:t-1", Client::Ios, "").await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&body).unwrap()["code"], "payload_too_large");
        let lines = lines_with(&log, "view rejected");
        let [line] = &lines[..] else { panic!("one line expected: {lines:?}") };
        assert!(line.contains("view rejected: key=task:t-1 status=413 reason=payload_too_large bytes="), "{line}");
        assert!(line.ends_with("budget=761856"), "{line}");
    });
}

#[test]
fn the_log_never_holds_the_words_of_a_search() {
    for (key, told) in [("search?q=ana@example.com", "search?q=…"), ("search?after=c1&q=refund", "search?after=c1&q=…"), ("task:t-1", "task:t-1"), ("tasks?project=shop", "tasks?project=shop")] {
        assert_eq!(super::routes::logged(key), told);
    }
}

// spec: view-protocol/large-cards/cards-left-out-of-home-are-logged [unit]
#[test]
fn a_card_the_home_leaves_out_for_its_size_is_logged_and_opens_apart() {
    VirtualRuntime::new(1_000_000).unwrap().block_on(async {
        let log = alondra_foundation::log::record_run();
        let mut state = asked(ContentKind::Report, &"a".repeat(700_000));
        for n in 2..1_400 {
            let card = CardSpec::new(CardKind::Decide, format!("Choose the policy of order {n}")).why("It says how much is paid back.");
            waits(&mut state, &format!("i-{n:0>40}"), card, question());
        }
        let daemon = Daemon::of(state);
        let whole = daemon.whole("home", Client::Ios, "");
        assert_eq!(whole.first_cards.first().map(|card| card.key.as_str()), Some("card:i-1"));
        let home = daemon.view("home", Client::Ios, "").await;
        assert!(home.first_cards.iter().all(|card| card.key != "card:i-1"));
        let card = daemon.view("card:i-1", Client::Ios, "").await;
        assert_eq!(card.sections, whole.first_cards[0].sections, "the card opens whole from its own key");
        let lines = lines_with(&log, "view shortened");
        let [line] = &lines[..] else { panic!("one line expected: {lines:?}") };
        assert!(line.contains("view shortened: key=home without=") && line.contains("card:i-1"), "{line}");
    });
}
