//! The views suite of the component `task-specs-screen`: the button of a task's detail to its
//! specs and the screen it opens.
use super::*;
use alondra_domain_model::specs::SpecDirs;
use alondra_domain_model::{AmendmentState, Hold, InteractionId, SpecAmendment, SpecCheck, SpecDraft, SpecFiles, SpecLevel, SpecMode, TaskState};

const BOUNDARY: &str = include_str!("../../../specs/task-specs-screen/boundary.toml");
const OWNED: [(&str, &str); 3] = [
    ("crates/views/src/specs.rs", include_str!("specs.rs")),
    ("crates/views/src/spec_map.rs", include_str!("spec_map.rs")),
    ("crates/view-model/src/spec_map.rs", include_str!("../../view-model/src/spec_map.rs")),
];

const PARTIAL_PATH: &str = "specs/billing/partial.feature";
const PARTIAL: &str = "@spec:billing.partial\nFeature: Partial refunds\n  Any amount up to what is left of the order comes back.\n\n  @id:part\n  Scenario: Part of an order\n    Given a paid order of 30 EUR\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n\n  @id:rest\n  Scenario: The rest of an order\n    Given an order with 20 EUR left\n    When 20 EUR are refunded\n    Then nothing is left to refund\n";
const REFUND_PATH: &str = "specs/billing/refund.feature";
const REFUND_BEFORE: &str = "@spec:billing.refund\nFeature: Refunds\n\n  @id:full\n  Scenario: Full refund\n    Given a paid order of 30 EUR\n    When the order is refunded\n    Then the customer receives 30 EUR\n";

fn proposal() -> (SpecFiles, SpecCheck) {
    let after = REFUND_BEFORE.replace("30 EUR", "40 EUR");
    let files: SpecFiles = [(PARTIAL_PATH.to_owned(), Some(PARTIAL.into())), (REFUND_PATH.to_owned(), Some(after.into()))].into();
    let before = [(PARTIAL_PATH.to_owned(), None), (REFUND_PATH.to_owned(), Some(REFUND_BEFORE.into()))].into();
    let dirs = SpecDirs { specs: "specs".into(), decisions: None, reference: None, probata: false };
    (files, SpecCheck { mode: SpecMode::Committed, before, dirs, ..SpecCheck::default() })
}

/// Task t-1, «Partial refunds», whose plan i-1 waits for the user with its proposal of specs.
fn proposed() -> DomainState {
    let mut state = fixture();
    state.holds.insert("i-1".into(), Hold::Plan);
    let (files, check) = proposal();
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.title = "Partial refunds".into();
    task.specs.draft = Some(SpecDraft { level: SpecLevel::Light, files, check, revision: 7, edited: false });
    state
}

/// The same task once the user approved the plan.
fn approved() -> DomainState {
    let mut state = proposed();
    state.holds.remove(&InteractionId::from("i-1"));
    let (files, check) = proposal();
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.specs.draft = None;
    task.specs.approve(&"i-1".into(), 8, SpecLevel::Light, &files, &check);
    state
}

fn shown(state: &DomainState, lang: Lang, key: &str) -> View {
    render(state, &LiveSnapshot::default(), Client::Tui, lang, key, "")
}

/// The actions of the task's detail that open its specs.
fn buttons(state: &DomainState, lang: Lang) -> Vec<Action> {
    shown(state, lang, "task:t-1").sections.iter().filter(|section| section.id == "specs").flat_map(|section| &section.items)
        .flat_map(|item| match item { Item::Actions(bar) => bar.actions.clone(), _ => vec![] }).collect()
}

fn sheets(view: &View) -> Vec<SpecSheet> {
    view.sections.iter().filter(|section| section.id == "specs").flat_map(|section| &section.items)
        .filter_map(|item| match item { Item::SpecSheet(sheet) => Some((**sheet).clone()), _ => None }).collect()
}

fn assert_one_button(state: &DomainState, lang: Lang, label: &str) {
    let found = buttons(state, lang);
    let [button] = &found[..] else { panic!("{lang:?}: {found:?}") };
    assert_eq!((button.label.as_str(), button.key.as_deref()), (label, Some("e")), "{lang:?}");
    let json = serde_json::to_string(button).unwrap();
    assert!(json.contains(r#""key":"task_specs:t-1""#), "{json}");
}

// spec: task-specs-screen.from-task-detail/one-button-per-state
#[test]
fn the_detail_of_a_task_has_one_button_to_its_specs_named_by_what_it_allows() {
    for (lang, edit, see) in [(Lang::En, "Edit the specs", "See the specs"), (Lang::Es, "Editar las specs", "Ver las specs")] {
        assert_one_button(&proposed(), lang, edit);
        assert_one_button(&approved(), lang, see);
        let without = fixture();
        assert!(buttons(&without, lang).is_empty());
        let index = alondra_domain_model::ReadIndex::build(&without);
        let missing = build("task_specs:t-1", RenderContext {
            domain: &without, index: &index, live: &LiveSnapshot::default(), client: Client::Tui, lang,
            transport: Transport::Loopback, cursor: "test", rendered_at: "",
        });
        assert_eq!(missing.err(), Some(BuildError::NotFound));
    }
}

// spec: task-specs-screen.from-task-detail/approved-specs-read-only
#[test]
fn after_approval_the_screen_shows_the_approved_specs_as_rules_read_only() {
    let state = approved();
    for (lang, title, new, changed) in [(Lang::En, "Specs of “Partial refunds”", "new", "changed"), (Lang::Es, "Specs de «Partial refunds»", "nueva", "cambiada")] {
        let view = shown(&state, lang, "task_specs:t-1");
        assert_eq!(view.title.as_deref(), Some(title));
        let drawn = sheets(&view);
        let [partial, refund] = &drawn[..] else { panic!("{view:?}") };
        assert_eq!((partial.spec.as_str(), partial.all_scenarios().count()), ("billing.partial", 2));
        assert_eq!(partial.explanation, "Any amount up to what is left of the order comes back.");
        assert_eq!(partial.mark.as_ref().map(|mark| (mark.change, mark.label.to_lowercase().contains(new))), Some((SheetChange::New, true)), "{:?}", partial.mark);
        assert_eq!(refund.spec, "billing.refund");
        assert_eq!(refund.mark.as_ref().map(|mark| (mark.change, mark.label.to_lowercase().contains(changed))), Some((SheetChange::Changed, true)), "{:?}", refund.mark);
        let json = serde_json::to_string(&view).unwrap();
        assert!(!json.contains("task_specs:t-1:"), "no link edits anything: {json}");
        assert!(!json.contains(r#""kind":"actions""#) && !json.contains("spec_edit"), "no menu: {json}");
    }
}

// spec: task-specs-screen.from-task-detail/finished-task-keeps-its-specs
#[test]
fn a_finished_task_keeps_its_specs_visible_without_its_worktree() {
    use super::spec_map_tests::{node, planned, proposal, the_map, with_map};
    let mut running = planned();
    running.holds.clear();
    let (files, check) = proposal();
    let task = running.tasks.get_mut(&"t-1".into()).unwrap();
    task.specs.draft = None;
    task.specs.approve(&"i-1".into(), 8, SpecLevel::Light, &files, &check);
    let before = sheets(&shown(&running, Lang::En, "task_specs:t-1"));
    assert!(!before.is_empty());
    let map = the_map(&with_map(&running, Lang::En, "task_specs:t-1"));
    assert!(serde_json::to_string(node(&map, "component:billing")).unwrap().contains("src/billing/**"));
    for ended in [TaskState::Done, TaskState::Cancelled] {
        let mut state = running.clone();
        let task = state.tasks.get_mut(&"t-1".into()).unwrap();
        task.state = ended;
        task.worktrees.clear();
        assert_one_button(&state, Lang::En, "See the specs");
        assert_eq!(sheets(&shown(&state, Lang::En, "task_specs:t-1")), before, "{ended:?}");
        assert_eq!(the_map(&with_map(&state, Lang::En, "task_specs:t-1")), map, "{ended:?}");
    }
}

// spec: task-specs-screen.from-task-detail/pending-change-notice
#[test]
fn a_change_that_waits_for_the_user_is_named_above_the_approved_specs() {
    let mut state = approved();
    let before = sheets(&shown(&state, Lang::En, "task_specs:t-1"));
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.amended(SpecAmendment {
        id: "a-1".into(), reason: "Refunds need a limit".into(), state: AmendmentState::Proposed, files: SpecFiles::new(),
        before: SpecFiles::new(), check: None, card: Some("i-1".into()), words: None,
    });
    for (lang, text) in [(Lang::En, "A change to these specs waits for you"), (Lang::Es, "Un cambio de estas specs te espera")] {
        let view = shown(&state, lang, "task_specs:t-1");
        let Some(Item::Notice(notice)) = view.sections.first().and_then(|section| section.items.first()) else { panic!("{view:?}") };
        assert_eq!(notice.text, text);
        let json = serde_json::to_string(&notice.action).unwrap();
        assert!(json.contains(r#""key":"card:i-1""#), "{json}");
    }
    assert_eq!(sheets(&shown(&state, Lang::En, "task_specs:t-1")), before);
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.amendments[0].state = AmendmentState::Approved;
    let settled = serde_json::to_string(&shown(&state, Lang::En, "task_specs:t-1")).unwrap();
    assert!(!settled.contains("waits for you"), "{settled}");
}

fn boundary() -> toml::Table {
    BOUNDARY.parse().expect("the boundary of task-specs-screen reads")
}

fn strings(table: &toml::Table, key: &str) -> Vec<String> {
    table[key].as_array().unwrap().iter().map(|value| value.as_str().unwrap().to_owned()).collect()
}

// spec: task-specs-screen.boundary/reaches-nothing-outside
#[test]
fn the_screens_never_reach_the_disk_the_network_a_program_or_a_thread() {
    let owned: Vec<String> = OWNED.iter().map(|(path, _)| (*path).to_owned()).collect();
    assert_eq!(owned, strings(&boundary(), "owns"), "every file the component owns is searched");
    for (path, source) in OWNED {
        for reached in ["std::fs", "std::process", "std::net", "std::thread"] {
            assert!(!source.contains(reached), "{path} uses {reached}");
        }
    }
}

// spec: task-specs-screen.boundary/depends-only-on-spec-engine
#[test]
fn the_only_component_the_screens_depend_on_is_the_spec_engine() {
    assert_eq!(strings(&boundary(), "depends_on"), vec!["spec-engine".to_owned()]);
}

// ---- The map: editing it and the cards that open on it ----

mod from_the_map {
    use super::super::spec_map_tests::{delivery, node, planned, the_map, with_map, PARTIAL_PATH};
    use super::*;
    use alondra_domain_model::specs::{self as model_specs, SpecEdit};

    fn action<'a>(map: &'a SpecMap, id: &str, key: &str) -> &'a Action {
        node(map, id).actions.iter().find(|action| action.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{id} has no action {key}: {:?}", node(map, id).actions))
    }

    fn choices(action: &Action) -> Vec<&str> {
        action.options.iter().map(|option| option.label.as_str()).collect()
    }

    fn opens(action: &Action, part: &str) -> bool {
        action.options.iter().all(|option| matches!(&option.link, Some(Link::View { key }) if key.starts_with("task_specs:t-1:") && key.contains(part)))
    }

    fn plan_map() -> SpecMap {
        the_map(&with_map(&planned(), Lang::En, "task_specs:t-1"))
    }

    struct Opened {
        title: String,
        fields: Vec<(String, serde_json::Value)>,
    }

    impl Opened {
        fn ids(&self) -> Vec<&str> {
            self.fields.iter().map(|(id, _)| id.as_str()).collect()
        }

        fn value(&self, id: &str) -> &serde_json::Value {
            &self.fields.iter().find(|(field, _)| field == id).unwrap_or_else(|| panic!("no field {id} in {:?}", self.ids())).1
        }
    }

    fn form_at(link: Option<&Link>) -> Opened {
        let Some(Link::View { key }) = link else { panic!("no screen behind {link:?}") };
        let view = shown(&planned(), Lang::En, key);
        assert_eq!(&view.key, key);
        let forms: Vec<_> = view.sections.iter().flat_map(|section| &section.items).filter_map(|item| match item { Item::Form(form) => Some(form), _ => None }).collect();
        let [form] = &forms[..] else { panic!("one form behind {key}: {view:?}") };
        Opened { title: view.title.clone().unwrap_or_default(), fields: form.fields.iter().map(|field| (field.id.clone(), field.value.clone())).collect() }
    }

    fn chosen(action: &Action, label: &str) -> Opened {
        let option = action.options.iter().find(|option| option.label == label).unwrap_or_else(|| panic!("no option {label}: {:?}", choices(action)));
        form_at(option.link.as_ref())
    }

    // spec: task-specs-screen.editing/edit-selected
    #[test]
    fn the_action_edit_opens_the_form_of_the_node_or_of_one_of_its_parts() {
        let map = plan_map();
        let scenario_fields = ["id", "title", "steps", "judged"];

        let spec = action(&map, "spec:billing.partial", "e");
        assert_eq!((spec.label.as_str(), choices(spec)), ("Edit", vec!["The spec", "Diagram “Refund flow”"]));
        let whole = chosen(spec, "The spec");
        assert_eq!((whole.title.as_str(), whole.ids()), ("Partial refunds", vec!["id", "title", "explanation"]));
        assert_eq!(whole.value("title"), "Partial refunds");
        let diagram = chosen(spec, "Diagram “Refund flow”");
        assert_eq!((diagram.title.as_str(), diagram.ids()), ("Diagram refund-flow.mmd", vec!["name", "code"]));
        assert_eq!((diagram.value("name"), diagram.value("code")), (&serde_json::Value::from("refund-flow.mmd"), &serde_json::Value::from("flowchart LR\n  a --> b")));

        let scenario = action(&map, "scenario:billing.partial/part", "e");
        assert_eq!((scenario.label.as_str(), choices(scenario)), ("Edit", vec!["The scenario", "Mockup “Refund sheet”"]));
        let part = chosen(scenario, "The scenario");
        assert_eq!((part.title.as_str(), part.ids()), ("Part of an order", scenario_fields.to_vec()));
        assert_eq!(part.value("id"), "part");
        let mockup = chosen(scenario, "Mockup “Refund sheet”");
        assert_eq!((mockup.title.as_str(), mockup.ids()), ("Mockup refund-sheet.png", vec!["image", "name"]));
        assert_eq!(mockup.value("name"), "refund-sheet.png");

        let plain = action(&map, "scenario:billing.partial/at-once", "e");
        assert!(plain.options.is_empty(), "{plain:?}");
        let at_once = form_at(plain.link.as_ref());
        assert_eq!((at_once.title.as_str(), at_once.ids()), ("Two refunds at the same time", scenario_fields.to_vec()));
        assert_eq!((at_once.value("id"), at_once.value("title"), at_once.value("judged")), (&serde_json::Value::from("at-once"), &serde_json::Value::from("Two refunds at the same time"), &serde_json::Value::Bool(false)));
        assert!(at_once.value("steps").as_str().is_some_and(|steps| steps.contains("When two refunds of 20 EUR arrive together")), "{:?}", at_once.value("steps"));

        let decision = action(&map, "decision:refund-what-is-left", "e");
        assert!(decision.options.is_empty(), "{decision:?}");
        let opened = form_at(decision.link.as_ref());
        assert_eq!((opened.title.as_str(), opened.ids()), ("A refund never exceeds what is left of its order",
            vec!["id", "title", "context", "decision", "consequences", "confirmation", "supersedes"]));
        assert_eq!((opened.value("id"), opened.value("context"), opened.value("supersedes")), (&serde_json::Value::from("refund-what-is-left"), &serde_json::Value::from("Why"), &serde_json::Value::from("")));

        let spanish = the_map(&with_map(&planned(), Lang::Es, "task_specs:t-1"));
        for id in ["spec:billing.partial", "scenario:billing.partial/part", "scenario:billing.partial/at-once", "decision:refund-what-is-left"] {
            assert_eq!(action(&spanish, id, "e").label, "Editar", "{id}");
        }
    }

    // spec: task-specs-screen.editing/add-inside
    #[test]
    fn the_action_add_adds_inside_the_node() {
        let map = plan_map();
        for (id, wanted) in [
            ("component:billing", vec!["A spec"]),
            ("spec:billing.partial", vec!["A scenario", "A diagram", "A mockup"]),
            ("scenario:billing.partial/at-once", vec!["A diagram", "A mockup"]),
            ("decisions", vec!["A decision"]),
            ("components", vec!["A spec in a new component"]),
        ] {
            let add = action(&map, id, "a");
            assert_eq!((add.label.as_str(), choices(add)), ("Add", wanted), "{id}");
            assert!(opens(add, "task_specs:t-1") || opens(add, ":"), "{id}");
        }
        let spanish = the_map(&with_map(&planned(), Lang::Es, "task_specs:t-1"));
        assert_eq!(action(&spanish, "component:billing", "a").label, "Añadir");
    }

    // spec: task-specs-screen.editing/take-out
    #[test]
    fn taking_a_node_out_of_the_plan_asks_first() {
        let map = plan_map();
        let take = action(&map, "scenario:billing.partial/at-once", "x");
        assert_eq!(take.label, "Take out of the plan");
        assert_eq!(take.confirm.as_ref().map(|confirm| confirm.title.as_str()), Some("Take “Two refunds at the same time” out of the plan?"));
        let id = alondra_view_model::action_id::ActionId::parse(&take.id).unwrap();
        assert!(id.extra.as_deref().is_some_and(|extra| extra.starts_with("rmsc-")), "{id:?}");
        let spanish = the_map(&with_map(&planned(), Lang::Es, "task_specs:t-1"));
        assert_eq!(action(&spanish, "scenario:billing.partial/at-once", "x").label, "Quitar del plan");
        let mut state = planned();
        let task = state.tasks.get_mut(&"t-1".into()).unwrap();
        let draft = task.specs.draft.as_mut().unwrap();
        assert_eq!((id.subject.as_str(), id.revision), ("t-1", draft.revision));
        let confirmed = model_specs::removal(draft, id.extra.as_deref().unwrap()).expect("the daemon resolves what the action names");
        assert_eq!(confirmed, SpecEdit::RemoveScenario { path: PARTIAL_PATH.into(), scenario: "at-once".into() });
        let (_, files) = model_specs::edited(draft, &confirmed).unwrap();
        draft.files = files;
        let after = the_map(&with_map(&state, Lang::En, "task_specs:t-1"));
        assert_eq!(node(&after, "spec:billing.partial").note.as_deref(), Some("2 scenarios"));
    }

    // spec: task-specs-screen.editing/change-level
    #[test]
    fn the_level_changes_from_the_summary() {
        let map = plan_map();
        let level = action(&map, "summary", "N");
        assert_eq!((level.label.as_str(), choices(level)), ("Change the level", vec!["None", "Light", "Full"]));
        let current: Vec<&str> = level.options.iter().filter(|option| option.description.as_deref().is_some_and(|text| text.starts_with("Current"))).map(|option| option.label.as_str()).collect();
        assert_eq!(current, ["Light"]);
        let spanish = the_map(&with_map(&planned(), Lang::Es, "task_specs:t-1"));
        assert_eq!(action(&spanish, "summary", "N").label, "Cambiar el nivel");
    }

    // spec: task-specs-screen.editing/no-separate-list
    #[test]
    fn there_is_no_separate_list_of_what_to_edit() {
        for (lang, title) in [(Lang::En, "Choose what to edit"), (Lang::Es, "Elegir qué editar")] {
            let view = with_map(&planned(), lang, "task_specs:t-1");
            assert!(view.sections.iter().all(|section| section.title.as_deref() != Some(title)), "{:?}", view.sections.iter().map(|s| &s.id).collect::<Vec<_>>());
            assert!(!serde_json::to_string(&view).unwrap().contains(title));
        }
    }

    // spec: task-specs-screen.from-cards/plan-card
    #[test]
    fn a_plan_card_opens_on_the_map_of_its_proposal() {
        let points = ["1. Refund part of an order", "2. Refuse more than what is left"];
        let text = "Partial refunds, never more than what is left of the order.";
        let mut state = planned();
        let interaction = state.interactions.get_mut(&"i-1".into()).unwrap();
        interaction.payload = InteractionPayload::Question { options: Hold::Plan.options(), answer: None };
        interaction.card = alondra_domain_model::CardSpec::new(alondra_domain_model::CardKind::Review, "Partial refunds")
            .content(alondra_domain_model::ContentKind::Plan, format!("{text}\n\n{}", points.join("\n")));
        interaction.body = interaction.card.need.clone();
        for (lang, tabs, buttons) in [(Lang::En, ["Specs", "Plan"], [("accept", "Approve"), ("changes", "Request changes")]), (Lang::Es, ["Specs", "Plan"], [("accept", "Aprobar"), ("changes", "Pedir cambios")])] {
            let view = with_map(&state, lang, "card:i-1");
            assert_eq!(view.tabs.iter().map(|tab| tab.title.as_str()).collect::<Vec<_>>(), tabs);
            let map_section = view.sections.iter().find(|section| section.items.iter().any(|item| matches!(item, Item::SpecMap(_)))).unwrap();
            assert_eq!(map_section.tab.as_deref(), Some("specs"));
            assert_eq!(the_map(&view).selected, "summary");
            let others: Vec<&Section> = view.sections.iter().filter(|section| section.id != "card" && section.id != map_section.id).collect();
            assert!(!others.is_empty() && others.iter().all(|section| section.tab.as_deref() == Some("plan")), "{:?}", view.sections.iter().map(|section| (&section.id, &section.tab)).collect::<Vec<_>>());
            let on_plan: Vec<&str> = others.iter().flat_map(|section| &section.items).filter_map(|item| match item { Item::Markdown(markdown) => Some(markdown.text.as_str()), _ => None }).collect();
            for held in std::iter::once(text).chain(points) {
                assert!(on_plan.iter().any(|shown| shown.contains(held)), "{lang:?}: the Plan tab holds {held}: {on_plan:?}");
            }
            let card_section = view.sections.iter().find(|section| section.id == "card").unwrap();
            assert_eq!(card_section.tab, None, "the buttons belong to the card, on both tabs");
            let Some(Item::Card(card)) = card_section.items.first() else { panic!("{card_section:?}") };
            let held: Vec<(&str, &str)> = card.actions.iter().chain(&card.reply).chain(&card.more)
                .filter(|action| action.id.starts_with("accept:i-1@") || action.id.starts_with("changes:i-1@"))
                .map(|action| (action.id.split(':').next().unwrap_or_default(), action.label.as_str())).collect();
            assert_eq!(held, buttons, "{lang:?}");
            assert!(view.sections.iter().filter(|section| section.tab.is_some()).all(|section| section.items.iter().all(|item| !matches!(item, Item::Card(_)))));
        }
    }

    // spec: task-specs-screen.from-cards/delivery-card
    #[test]
    fn a_final_delivery_opens_on_the_map_of_what_it_validated() {
        let mut state = delivery();
        let interaction = state.interactions.get_mut(&"i-3".into()).unwrap();
        interaction.card = alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Review, "Review the delivery");
        interaction.card.content = Some(alondra_domain_model::CardContent {
            kind: alondra_domain_model::ContentKind::Report, summary: None, body: "You can now refund part of an order.".into(),
        });
        for (id, number) in [("pr-1", 12), ("pr-2", 13)] {
            let mut pr = pr_fixture().pull_requests[&"pr-1".into()].clone();
            pr.id = id.into();
            pr.number = number;
            state.pull_requests.insert(id.into(), pr);
        }
        if let InteractionPayload::Delivery { targets, .. } = &mut state.interactions.get_mut(&"i-3".into()).unwrap().payload {
            *targets = ["pr-1", "pr-2"].map(|id| alondra_domain_model::DeliveryTarget::PullRequest { pr_id: id.into(), head: "abcdef12".into() }).to_vec();
        }
        let task = state.tasks.get_mut(&"t-1".into()).unwrap();
        task.pr_id = Some("pr-1".into());
        task.later_prs = vec!["pr-2".into()];
        state.checklists.insert("t-1".into(), alondra_domain_model::Checklist { plan: "i-1".into(), items: vec![alondra_domain_model::ChecklistItem { id: "1".into(), text: "Refund part of an order".into() }] });
        state.checklist_marks.insert("i-3".into(), vec![alondra_domain_model::ChecklistMark { item: "1".into(),
            evidence: vec![alondra_domain_model::Evidence { kind: alondra_domain_model::EvidenceKind::Test, value: "refunds_part".into(), detail: None }] }]);
        for (lang, second) in [(Lang::En, "Result"), (Lang::Es, "Resultado")] {
            let view = with_map(&state, lang, "card:i-3");
            let map_section = view.sections.iter().find(|section| section.items.iter().any(|item| matches!(item, Item::SpecMap(_)))).unwrap();
            assert_eq!(map_section.tab.as_deref(), Some("specs"));
            let result: Vec<&Section> = view.sections.iter().filter(|section| section.tab.as_deref() == Some("result")).collect();
            let shown = serde_json::to_string(&result).unwrap();
            for held in ["You can now refund part of an order.", "#13", "Refund part of an order", "refunds_part"] {
                assert!(shown.contains(held), "the Result tab holds {held}: {shown}");
            }
            assert!(view.sections.iter().all(|section| section.id == "card" || section.tab.is_some()));
            assert!(serde_json::to_string(view.sections.iter().find(|section| section.id == "card").unwrap()).unwrap().contains("#12"));
            assert_eq!(view.tabs.iter().map(|tab| tab.title.as_str()).collect::<Vec<_>>(), ["Specs", second]);
            let map = the_map(&view);
            assert_eq!(map.nodes.iter().filter(|node| node.kind == MapKind::Scenario && node.state.is_some()).count(), 6);
        }
    }

    // spec: task-specs-screen.from-cards/change-card
    #[test]
    fn a_change_to_approved_specs_opens_on_the_map_of_the_change() {
        use alondra_domain_model::spec_card::SpecCard;
        use alondra_domain_model::{Author, SystemCard};
        let mut state = delivery();
        let task = state.tasks.get_mut(&"t-1".into()).unwrap();
        task.validation.delivered.clear();
        let approved = task.specs.approved.clone().unwrap();
        let was = approved.files[PARTIAL_PATH].clone();
        let now = super::super::spec_map_tests::PARTIAL.replace("    When 10 EUR are refunded\n", "    When 15 EUR are refunded\n")
            .replace("  @id:at-once\n  Scenario: Two refunds at the same time\n    Given an order with 20 EUR left\n    When two refunds of 20 EUR arrive together\n    Then only one is paid\n",
                "  @id:twice\n  Scenario: A refund in two steps\n    Given a paid order\n    When it is refunded twice\n    Then both are paid\n");
        task.specs.amended(SpecAmendment {
            id: "a1".into(), reason: "Refund in two steps".into(), state: AmendmentState::Proposed,
            files: [(PARTIAL_PATH.to_owned(), Some(model_specs::SpecContent::Text(now)))].into(),
            before: [(PARTIAL_PATH.to_owned(), was)].into(), check: None, card: Some("i-2".into()), words: None,
        });
        let card = state.interactions.get_mut(&"i-2".into()).unwrap();
        card.author = Author::System;
        card.system_card = Some(SystemCard::SpecChange);
        card.body = SpecCard::Amendment { task: "t-1".into(), id: "a1".into() }.to_body();
        for (lang, second, words) in [(Lang::En, "Change", ["changed", "changed", "unchanged", "new", "removed"]), (Lang::Es, "Cambio", ["cambiada", "cambiado", "sin cambios", "nuevo", "eliminado"])] {
            let view = with_map(&state, lang, "card:i-2");
            assert_eq!(view.tabs.iter().map(|tab| tab.title.as_str()).collect::<Vec<_>>(), ["Specs", second]);
            let map = the_map(&view);
            let marked: Vec<&str> = ["spec:billing.partial", "scenario:billing.partial/part", "scenario:billing.partial/more-than-left", "scenario:billing.partial/twice", "scenario:billing.partial/at-once"]
                .iter().map(|id| node(&map, id).mark.as_ref().unwrap().word.as_str()).collect();
            assert_eq!(marked, words);
            let tab = second.to_lowercase();
            let key = if lang == Lang::En { tab } else { "change".to_owned() };
            let asked: Vec<&Section> = view.sections.iter().filter(|section| section.tab.as_deref() == Some(key.as_str())).collect();
            assert!(serde_json::to_string(&asked).unwrap().contains("Refund in two steps"), "the Change tab says why: {asked:?}");
        }
    }

    // spec: task-specs-screen.from-cards/project-without-specs
    #[test]
    fn in_a_project_without_specs_a_card_holds_no_tab_and_nothing_about_specs() {
        let mut state = fixture();
        state.holds.insert("i-1".into(), Hold::Plan);
        for key in ["card:i-1", "card:i-3"] {
            let view = with_map(&state, Lang::En, key);
            assert!(view.tabs.is_empty());
            let json = serde_json::to_string(&view).unwrap();
            assert!(!json.contains("spec_map") && !json.contains(r#""title":"Specs""#), "{key}: {json}");
        }
    }

    // spec: task-specs-screen.from-cards/plan-without-spec-changes
    #[test]
    fn a_plan_that_changes_no_spec_holds_no_tab() {
        let state = planned_empty();
        for (lang, said) in [(Lang::En, "This plan changes no spec"), (Lang::Es, "Este plan no cambia ninguna spec")] {
            let view = with_map(&state, lang, "card:i-1");
            assert!(view.tabs.is_empty());
            let section = view.sections.iter().find(|section| section.id == "specs").unwrap();
            assert!(section.items.iter().any(|item| matches!(item, Item::Markdown(markdown) if markdown.text.contains(said))), "{section:?}");
        }
    }

    fn planned_empty() -> DomainState {
        let mut state = planned();
        let draft = state.tasks.get_mut(&"t-1".into()).unwrap().specs.draft.as_mut().unwrap();
        draft.level = SpecLevel::None;
        draft.files.clear();
        state
    }

    // spec: task-specs-screen.from-cards/client-without-map
    #[test]
    fn a_client_without_the_map_gets_the_card_as_before() {
        let mut view = render(&planned(), &LiveSnapshot::default(), Client::Tui, Lang::En, "card:i-1", "");
        ClientCapabilities::default().adapt_view(&mut view, Lang::En);
        assert!(view.tabs.is_empty() && view.sections.iter().all(|section| section.tab.is_none()));
        let specs = view.sections.iter().find(|section| section.id == "specs").unwrap();
        assert!(specs.items.iter().any(|item| matches!(item, Item::SpecSheet(_))));
        assert!(!serde_json::to_string(&view).unwrap().contains("spec_map"));
    }

    // spec: task-specs-screen.from-task-detail/approved-specs-read-only
    #[test]
    fn after_approval_the_map_allows_nothing() {
        let map = the_map(&with_map(&approved(), Lang::En, "task_specs:t-1"));
        assert!(map.nodes.iter().all(|node| node.actions.is_empty()));
        assert_eq!(node(&map, "spec:billing.partial").mark.as_ref().map(|mark| mark.word.as_str()), Some("new"));
        assert_eq!(node(&map, "spec:billing.refund").mark.as_ref().map(|mark| mark.word.as_str()), Some("changed"));
    }
}
