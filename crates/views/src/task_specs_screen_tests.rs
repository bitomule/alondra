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
    let dirs = SpecDirs { specs: "specs".into(), decisions: None, reference: None };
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
    use super::spec_map_tests::{the_map, with_map};
    let mut state = approved();
    let before = sheets(&shown(&state, Lang::En, "task_specs:t-1"));
    let map_before = the_map(&with_map(&state, Lang::En, "task_specs:t-1"));
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.amended(SpecAmendment {
        id: "a-1".into(), reason: "Refunds need a limit".into(), state: AmendmentState::Proposed, files: SpecFiles::new(),
        before: SpecFiles::new(), check: None, card: Some("i-2".into()), words: None,
    });
    for (lang, text) in [(Lang::En, "A change to these specs waits for you"), (Lang::Es, "Un cambio de estas specs te espera")] {
        let plain = shown(&state, lang, "task_specs:t-1");
        let drawn = with_map(&state, lang, "task_specs:t-1");
        for (client, view) in [("without the map", plain), ("with the map", drawn)] {
            let Some(Item::Notice(notice)) = view.sections.first().and_then(|section| section.items.first()) else { panic!("{client}: {view:?}") };
            assert_eq!(notice.text, text, "{client}");
            let json = serde_json::to_string(&notice.action).unwrap();
            assert!(json.contains(r#""key":"card:i-2""#) && !json.contains("card:i-1"), "{client}: the notice opens the card of the change, not the card of the plan: {json}");
        }
    }
    assert_eq!(sheets(&shown(&state, Lang::En, "task_specs:t-1")), before);
    let map_after = the_map(&with_map(&state, Lang::En, "task_specs:t-1"));
    assert!(!map_before.nodes.is_empty());
    assert_eq!(map_after, map_before, "the approved specs the map draws follow the notice unchanged");
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.amendments[0].state = AmendmentState::Approved;
    for view in [shown(&state, Lang::En, "task_specs:t-1"), with_map(&state, Lang::En, "task_specs:t-1")] {
        let settled = serde_json::to_string(&view).unwrap();
        assert!(!settled.contains("waits for you"), "{settled}");
    }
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

    // spec: task-specs-screen.editing/edit-selected
    #[test]
    fn the_action_edit_opens_the_form_of_the_node_or_of_one_of_its_parts() {
        let map = plan_map();
        let spec = action(&map, "spec:billing.partial", "e");
        assert_eq!((spec.label.as_str(), choices(spec)), ("Edit", vec!["The spec", "Diagram “Refund flow”"]));
        assert!(opens(spec, "task_specs:t-1:"));
        let keys = |action: &Action| -> Vec<String> { action.options.iter().map(|option| match &option.link { Some(Link::View { key }) => key.clone(), other => panic!("{other:?}") }).collect() };
        let spec_keys = keys(spec);
        assert!(spec_keys[0].contains(":spec:") && spec_keys[1].contains(":part:") && spec_keys[0] != spec_keys[1], "{spec_keys:?}");
        let scenario = action(&map, "scenario:billing.partial/part", "e");
        assert_eq!(choices(scenario), ["The scenario", "Mockup “Refund sheet”"]);
        let scenario_keys = keys(scenario);
        assert!(scenario_keys[0].contains(":scenario:") && scenario_keys[1].contains(":part:") && scenario_keys[0] != scenario_keys[1], "{scenario_keys:?}");
        let plain = action(&map, "scenario:billing.partial/at-once", "e");
        assert!(plain.options.is_empty() && matches!(&plain.link, Some(Link::View { key }) if key.contains(":scenario:")), "{plain:?}");
        let decision = action(&map, "decision:refund-what-is-left", "e");
        assert!(matches!(&decision.link, Some(Link::View { key }) if key.contains(":decision:")), "{decision:?}");
        let drawn = sheets(&shown(&planned(), Lang::En, "task_specs:t-1"));
        let partial = drawn.iter().find(|sheet| sheet.spec == "billing.partial").expect("the sheet of billing.partial");
        let edit_of = |id: &str| partial.all_scenarios().find(|scenario| scenario.id == id).unwrap_or_else(|| panic!("no scenario {id}")).edit.clone();
        assert_eq!(spec.options[0].link, partial.edit, "the spec's option opens the form of that spec");
        assert_eq!(scenario.options[0].link, edit_of("billing.partial/part"), "the scenario's option opens the form of that scenario");
        assert_eq!(plain.link, edit_of("billing.partial/at-once"), "the scenario's Edit opens the form of that scenario");
        let decision_edit = shown(&planned(), Lang::En, "task_specs:t-1").sections.iter().flat_map(|section| &section.items)
            .find_map(|item| match item { Item::DecisionSheet(sheet) if sheet.decision == "refund-what-is-left" => Some(sheet.edit.clone()), _ => None })
            .expect("the sheet of the decision");
        assert_eq!(decision.link, decision_edit, "the decision's Edit opens the form of that decision");
        let link_of = |action: &Action| match &action.link { Some(Link::View { key }) => key.clone(), other => panic!("{other:?}") };
        let forms = [spec_keys[0].clone(), spec_keys[1].clone(), scenario_keys[0].clone(), scenario_keys[1].clone(), link_of(plain), link_of(decision)];
        let distinct: std::collections::BTreeSet<&String> = forms.iter().collect();
        assert_eq!(distinct.len(), forms.len(), "each option opens its own form: {forms:?}");
        let part_of = |parts: &[SheetPart]| parts.first().expect("a part").edit.clone();
        assert_eq!(spec.options[1].link, part_of(&partial.parts), "the diagram option opens the form of that diagram");
        let part_scenario = partial.all_scenarios().find(|scenario| scenario.id == "billing.partial/part").unwrap();
        assert_eq!(scenario.options[1].link, part_of(&part_scenario.parts), "the mockup option opens the form of that mockup");
        let form = |key: &str| shown(&planned(), Lang::En, key).sections.iter().flat_map(|section| &section.items)
            .find_map(|item| match item { Item::Form(form) => Some(form.clone()), _ => None }).expect("a form");
        let values = |form: &Form| -> Vec<(String, serde_json::Value)> { form.fields.iter().map(|field| (field.id.clone(), field.value.clone())).collect() };
        let scenario_form = form(&link_of(plain));
        let ids: Vec<&str> = scenario_form.fields.iter().map(|field| field.id.as_str()).collect();
        assert_eq!(ids, ["id", "title", "steps", "judged"], "the form of a scenario holds its title, its steps and whether it is judged");
        let held = values(&scenario_form);
        assert_eq!(held[1].1, serde_json::json!("Two refunds at the same time"));
        assert!(held[2].1.as_str().is_some_and(|steps| steps.contains("When two refunds of 20 EUR arrive together")), "{held:?}");
        assert_eq!(held[3].1, serde_json::json!(false));
        let decision_form = form(&link_of(decision));
        let ids: Vec<&str> = decision_form.fields.iter().map(|field| field.id.as_str()).collect();
        assert_eq!(ids, ["id", "title", "context", "decision", "consequences", "confirmation", "supersedes"], "the form of a decision holds its title, its four sections and what it supersedes");
        assert_eq!(values(&decision_form)[1].1, serde_json::json!("A refund never exceeds what is left of its order"));
        for (lang, wanted) in [(Lang::En, "Edit"), (Lang::Es, "Editar")] {
            let map = the_map(&with_map(&planned(), lang, "task_specs:t-1"));
            for id in ["spec:billing.partial", "scenario:billing.partial/part", "scenario:billing.partial/at-once", "decision:refund-what-is-left"] {
                assert_eq!(action(&map, id, "e").label, wanted, "{lang:?}: the action of {id}");
            }
        }
    }

    // spec: task-specs-screen.editing/add-inside
    #[test]
    fn the_action_add_adds_inside_the_node() {
        let map = plan_map();
        let drawn = sheets(&shown(&planned(), Lang::En, "task_specs:t-1"));
        let partial = drawn.iter().find(|sheet| sheet.spec == "billing.partial").expect("the sheet of billing.partial");
        let at_once = partial.all_scenarios().find(|scenario| scenario.id == "billing.partial/at-once").expect("the scenario at-once");
        let own = |references: &[SheetReference]| -> Vec<Option<Link>> { references.iter().map(|reference| reference.link.clone()).collect() };
        let view = |tail: &str| Some(Link::View { key: format!("task_specs:t-1:{tail}") });
        for (id, wanted, links) in [
            ("component:billing", vec!["A spec"], vec![view("spec:new:billing")]),
            ("spec:billing.partial", vec!["A scenario", "A diagram", "A mockup"], own(&partial.add)),
            ("scenario:billing.partial/at-once", vec!["A diagram", "A mockup"], own(&at_once.add)),
            ("decisions", vec!["A decision"], vec![view("decision:new")]),
            ("components", vec!["A spec in a new component"], vec![view("spec:new")]),
        ] {
            let add = action(&map, id, "a");
            assert_eq!((add.label.as_str(), choices(add)), ("Add", wanted), "{id}");
            let opened: Vec<Option<Link>> = add.options.iter().map(|option| option.link.clone()).collect();
            assert!(opened.iter().all(Option::is_some), "{id}: {opened:?}");
            assert_eq!(opened, links, "{id}: each choice opens the form that adds that kind inside this node");
        }
        let every: Vec<Link> = ["spec:billing.partial", "scenario:billing.partial/at-once", "component:billing", "components", "decisions"].iter()
            .flat_map(|id| action(&map, id, "a").options.iter().filter_map(|option| option.link.clone())).collect();
        let distinct: std::collections::BTreeSet<String> = every.iter().map(|link| format!("{link:?}")).collect();
        assert_eq!(distinct.len(), every.len(), "no two choices open the same form: {every:?}");
        let component_of = |key: &str| -> serde_json::Value {
            let form = shown(&planned(), Lang::En, key).sections.iter().flat_map(|section| &section.items)
                .find_map(|item| match item { Item::Form(form) => Some(form.clone()), _ => None }).expect("a form");
            form.fields.iter().find(|field| field.id == "component").expect("the component field").value.clone()
        };
        assert_eq!(component_of("task_specs:t-1:spec:new:billing"), serde_json::json!("billing"), "a spec added inside a component starts in that component");
        assert_eq!(component_of("task_specs:t-1:spec:new"), serde_json::json!(""), "a spec in a new component starts without one");
        let spanish = the_map(&with_map(&planned(), Lang::Es, "task_specs:t-1"));
        for id in ["component:billing", "spec:billing.partial", "scenario:billing.partial/at-once", "decisions", "components"] {
            assert_eq!(action(&spanish, id, "a").label, "Añadir", "{id}");
        }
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
        let held: Vec<&str> = after.nodes.iter().filter(|node| node.parent.as_deref() == Some("spec:billing.partial")).map(|node| node.id.as_str()).collect();
        assert_eq!(held, ["scenario:billing.partial/part", "scenario:billing.partial/more-than-left"], "the proposal no longer holds that scenario, and the others stay");
        for (id, left) in [("part", ["more-than-left", "at-once"]), ("more-than-left", ["part", "at-once"])] {
            let take = action(&map, &format!("scenario:billing.partial/{id}"), "x");
            let removal = alondra_view_model::action_id::ActionId::parse(&take.id).unwrap();
            let mut state = planned();
            let draft = state.tasks.get_mut(&"t-1".into()).unwrap().specs.draft.as_mut().unwrap();
            let confirmed = model_specs::removal(draft, removal.extra.as_deref().unwrap()).unwrap();
            let (_, files) = model_specs::edited(draft, &confirmed).unwrap();
            draft.files = files;
            let after = the_map(&with_map(&state, Lang::En, "task_specs:t-1"));
            let held: Vec<String> = after.nodes.iter().filter(|node| node.parent.as_deref() == Some("spec:billing.partial")).map(|node| node.id.clone()).collect();
            let wanted: Vec<String> = left.iter().map(|scenario| format!("scenario:billing.partial/{scenario}")).collect();
            assert_eq!(held, wanted, "taking out {id} leaves the others");
        }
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
            let beside: Vec<&Section> = view.sections.iter().filter(|section| !section.items.iter().any(|item| matches!(item, Item::SpecMap(_)))).collect();
            assert!(!serde_json::to_string(&beside).unwrap().contains("task_specs:t-1:"), "no list beside the map links to a form to edit: {beside:?}");
        }
    }

    // spec: task-specs-screen.from-cards/plan-card
    #[test]
    fn a_plan_card_opens_on_the_map_of_its_proposal() {
        let mut state = planned();
        let plan = "Refund part of an order in two steps.\n\n- [ ] Pay the first refund\n- [ ] Pay the second refund";
        let card = alondra_domain_model::CardSpec::new(alondra_domain_model::CardKind::Review, "Refund part of an order")
            .why("Two steps.").content(alondra_domain_model::ContentKind::Report, plan);
        let held = super::super::held_fixture(Hold::Plan, card);
        state.interactions.insert("i-1".into(), held.interactions[&"i-1".into()].clone());
        for (lang, tabs) in [(Lang::En, ["Specs", "Plan"]), (Lang::Es, ["Specs", "Plan"])] {
            let view = with_map(&state, lang, "card:i-1");
            assert_eq!(view.tabs.iter().map(|tab| tab.title.as_str()).collect::<Vec<_>>(), tabs);
            assert_eq!(view.tabs.iter().map(|tab| tab.id.as_str()).collect::<Vec<_>>(), ["specs", "plan"], "the tab titled Specs is the one that holds the map");
            let map_section = view.sections.iter().find(|section| section.items.iter().any(|item| matches!(item, Item::SpecMap(_)))).unwrap();
            assert_eq!(map_section.tab.as_deref(), Some("specs"));
            assert_eq!(the_map(&view).selected, "summary");
            let map = the_map(&view);
            let proposed: Vec<&str> = map.nodes.iter().filter(|node| node.kind == MapKind::Spec).map(|node| node.id.as_str()).collect();
            assert_eq!(proposed, ["spec:billing.partial", "spec:billing.refunds", "spec:payments.balances"], "the Specs tab holds the map of the proposal");
            let card = view.sections.iter().find(|section| section.id == "card").unwrap();
            assert_eq!(card.tab, None, "the buttons belong to the card, on both tabs");
            let plan: Vec<&Section> = view.sections.iter().filter(|section| section.id != "card" && section.id != map_section.id).collect();
            assert!(plan.iter().all(|section| section.tab.as_deref() == Some("plan")), "the card's own text is on the tab titled Plan");
            let mut without = render(&state, &LiveSnapshot::default(), Client::Tui, lang, "card:i-1", "");
            ClientCapabilities::parse("").unwrap().adapt_view(&mut without, lang);
            let held_before: Vec<&str> = without.sections.iter().filter(|section| section.id != "card" && section.id != "specs").map(|section| section.id.as_str()).collect();
            let plan_sections: Vec<&Section> = plan.clone();
            let on_plan_tab: Vec<&str> = plan.iter().map(|section| section.id.as_str()).collect();
            assert!(!held_before.is_empty(), "the card has text of its own besides its specs");
            assert_eq!(on_plan_tab, held_before, "the Plan tab holds what the card held before besides its specs");
            let in_the_plan_tab = serde_json::to_string(&plan_sections).unwrap();
            for held in ["Refund part of an order in two steps.", "Pay the first refund", "Pay the second refund"] {
                assert!(in_the_plan_tab.contains(held), "the Plan tab holds {held:?}: {in_the_plan_tab}");
            }
            let buttons = serde_json::to_string(card).unwrap();
            let (approve, request) = if lang == Lang::En { ("Approve", "Request changes") } else { ("Aprobar", "Pedir cambios") };
            assert!(buttons.contains(approve) && buttons.contains(request), "the card holds {approve} and {request}: {buttons}");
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
            assert_eq!(view.tabs.iter().map(|tab| tab.id.as_str()).collect::<Vec<_>>(), ["specs", "result"], "the tab titled Specs is the one that holds the map");
            let map = the_map(&view);
            let states: Vec<(&str, Option<Icon>)> = map.nodes.iter().filter(|node| node.kind == MapKind::Spec).map(|node| (node.id.as_str(), node.state_icon())).collect();
            assert_eq!(states, [("spec:billing.partial", Some(Icon::Warning)), ("spec:billing.refunds", Some(Icon::Check))], "one node per spec, with the state of its worst scenario");
            assert!(map.nodes.iter().all(|node| node.kind != MapKind::Scenario), "the scenarios come when a spec is opened");
        }
    }

    /// The delivered task with a change to "billing.partial" that waits on card i-2.
    fn amended() -> DomainState {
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
        state
    }

    // spec: task-specs-screen.from-cards/change-card
    #[test]
    fn a_change_to_approved_specs_opens_on_the_map_of_the_change() {
        let state = amended();
        for (lang, second, words) in [(Lang::En, "Change", ["changed", "changed", "unchanged", "new", "removed"]), (Lang::Es, "Cambio", ["cambiada", "cambiado", "sin cambios", "nuevo", "eliminado"])] {
            let view = with_map(&state, lang, "card:i-2");
            assert_eq!(view.tabs.iter().map(|tab| tab.title.as_str()).collect::<Vec<_>>(), ["Specs", second]);
            assert_eq!(view.tabs.iter().map(|tab| tab.id.as_str()).collect::<Vec<_>>(), ["specs", "change"], "the tab titled Specs is the one that holds the map");
            let map_section = view.sections.iter().find(|section| section.items.iter().any(|item| matches!(item, Item::SpecMap(_)))).unwrap();
            assert_eq!(map_section.tab.as_deref(), Some("specs"));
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

    // spec: task-specs-screen.map/other-maps-hold-everything
    #[test]
    fn the_map_of_a_plan_of_approved_specs_and_of_a_change_holds_every_node() {
        for (state, key, specs, scenarios) in [(planned(), "card:i-1", 3, 7), (delivery(), "task_specs:t-1", 3, 7), (amended(), "card:i-2", 1, 4)] {
            let map = the_map(&with_map(&state, Lang::En, key));
            assert_eq!(map.nodes.iter().filter(|node| node.kind == MapKind::Spec).count(), specs, "{key} holds a node for every spec");
            let held = map.nodes.iter().filter(|node| node.kind == MapKind::Scenario).count();
            let listed: usize = map.nodes.iter().filter(|node| node.kind == MapKind::Spec).flat_map(|spec| &spec.blocks)
                .map(|block| match block { MapBlock::Lines { label: Some(label), lines } if label == "Scenarios" => lines.len(), _ => 0 }).sum();
            assert_eq!(held, scenarios, "{key} holds a node for every scenario of every spec, the removed ones included");
            assert_eq!(held, listed, "{key}: each spec lists every scenario it holds a node for");
            assert!(map.nodes.iter().all(|node| node.detail.is_none()), "{key}: no node brings more of itself");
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
            let mut before = render(&state, &LiveSnapshot::default(), Client::Tui, Lang::En, key, "");
            ClientCapabilities::default().adapt_view(&mut before, Lang::En);
            assert!(!before.sections.is_empty() && view.sections.iter().all(|section| section.tab.is_none()), "{key}");
            assert_eq!(serde_json::to_value(&view.sections).unwrap(), serde_json::to_value(&before.sections).unwrap(), "{key}: the same sections it held before, in the same order");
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

    // spec: task-specs-screen.from-cards/plan-without-spec-changes
    #[test]
    fn a_plan_whose_level_is_none_holds_no_tab_even_if_its_proposal_kept_files() {
        let mut state = planned();
        state.tasks.get_mut(&"t-1".into()).unwrap().specs.draft.as_mut().unwrap().level = SpecLevel::None;
        let view = with_map(&state, Lang::En, "card:i-1");
        assert!(view.tabs.is_empty() && view.sections.iter().all(|section| section.tab.is_none()));
        assert!(!serde_json::to_string(&view).unwrap().contains("spec_map"));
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
        assert!(specs.items.iter().any(|item| matches!(item, Item::DecisionSheet(sheet) if sheet.decision == "refund-what-is-left")), "the decision sheets it held before");
        assert!(!serde_json::to_string(&view).unwrap().contains("spec_map"));
    }

    // spec: task-specs-screen.from-task-detail/approved-specs-read-only
    #[test]
    fn after_approval_the_map_allows_nothing() {
        let map = the_map(&with_map(&approved(), Lang::En, "task_specs:t-1"));
        assert!(map.nodes.iter().all(|node| node.actions.is_empty()));
        assert_eq!(node(&map, "spec:billing.partial").mark.as_ref().map(|mark| mark.word.as_str()), Some("new"));
        assert_eq!(node(&map, "spec:billing.refund").mark.as_ref().map(|mark| mark.word.as_str()), Some("changed"));
        let partial = node(&map, "spec:billing.partial");
        assert!(partial.blocks.iter().any(|block| matches!(block, MapBlock::Text { text, .. } if text == "Any amount up to what is left of the order comes back.")), "{partial:?}");
        let scenarios = map.nodes.iter().filter(|node| node.kind == MapKind::Scenario && node.parent.as_deref() == Some("spec:billing.partial")).count();
        assert_eq!(scenarios, 2);
    }
}
