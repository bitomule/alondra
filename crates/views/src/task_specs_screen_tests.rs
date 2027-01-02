//! The views suite of the component `task-specs-screen`: the button of a task's detail to its
//! specs and the screen it opens.
use super::*;
use alondra_domain_model::specs::SpecDirs;
use alondra_domain_model::{AmendmentState, Hold, InteractionId, SpecAmendment, SpecCheck, SpecDraft, SpecFiles, SpecLevel, SpecMode, TaskState};

const OWNED: [(&str, &str); 6] = [
    ("crates/views/src/specs.rs", include_str!("specs.rs")),
    ("crates/views/src/spec_map.rs", include_str!("spec_map.rs")),
    ("crates/views/src/spec_requests.rs", include_str!("spec_requests.rs")),
    ("crates/views/src/probata_map.rs", include_str!("probata_map.rs")),
    ("crates/view-model/src/spec_map.rs", include_str!("../../view-model/src/spec_map.rs")),
    ("crates/cli-tui/src/tui/spec_map.rs", include_str!("../../cli-tui/src/tui/spec_map.rs")),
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
    task.specs.draft = Some(SpecDraft { level: SpecLevel::Light, files, check, revision: 7, edited: false, summary: None });
    state
}

/// The same task once the user approved the plan.
pub(super) fn approved() -> DomainState {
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

// spec: task-specs-screen/from-task-detail/one-button-per-state
#[test]
fn the_detail_of_a_task_has_one_button_to_its_specs_named_by_what_it_allows() {
    for (lang, edit, see) in [(Lang::En, "Edit the specs", "See the specs"), (Lang::Es, "Editar las specs", "Ver las specs")] {
        assert_one_button(&proposed(), lang, edit);
        assert_one_button(&approved(), lang, see);
        assert_one_button(&probata_map_tests::waiting(), lang, see);
        assert_one_button(&probata_map_tests::approved_with(Some(probata_map_tests::map())), lang, see);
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

// spec: task-specs-screen/from-task-detail/approved-specs-read-only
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

// spec: task-specs-screen/from-task-detail/finished-task-keeps-its-specs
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

// spec: task-specs-screen/from-task-detail/pending-change-notice
#[test]
fn a_change_that_waits_for_the_user_is_named_above_the_approved_specs() {
    let mut state = approved();
    let before = sheets(&shown(&state, Lang::En, "task_specs:t-1"));
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.amended(SpecAmendment {
        id: "a-1".into(), reason: "Refunds need a limit".into(), state: AmendmentState::Proposed, files: SpecFiles::new(),
        before: SpecFiles::new(), check: None, card: Some("i-1".into()), words: None, summary: None, by_user: None,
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

// spec: task-specs-screen/boundary/reaches-nothing-outside
#[test]
fn the_screens_never_reach_the_disk_the_network_a_program_or_a_thread() {
    for (path, source) in OWNED {
        for reached in ["std::fs", "std::process", "std::net", "std::thread"] {
            assert!(!source.contains(reached), "{path} uses {reached}");
        }
    }
}

// ---- The map: editing it and the cards that open on it ----

mod from_the_map {
    use super::super::spec_map_tests::{delivery, node, planned, the_map, with_map, DECISION_PATH, PARTIAL_PATH};
    use super::*;
    use alondra_domain_model::specs::{self as model_specs, SpecContent, SpecEdit};

    fn action<'a>(map: &'a SpecMap, id: &str, key: &str) -> &'a Action {
        node(map, id).actions.iter().find(|action| action.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{id} has no action {key}: {:?}", node(map, id).actions))
    }

    fn choices(action: &Action) -> Vec<&str> {
        action.options.iter().map(|option| option.label.as_str()).collect()
    }

    fn links(action: &Action) -> Vec<&str> {
        action.options.iter().map(|option| match &option.link {
            Some(Link::View { key }) => key.as_str(),
            other => panic!("{:?} does not open a form: {other:?}", option.label),
        }).collect()
    }

    fn handle_after<'a>(key: &'a str, marker: &str) -> &'a str {
        key.split_once(marker).unwrap_or_else(|| panic!("{key} has no {marker}")).1
    }

    fn opened_form(action: &Action) -> String {
        match &action.link {
            Some(Link::View { key }) => key.clone(),
            other => panic!("{:?} does not open a form: {other:?}", action.label),
        }
    }

    fn form_of(state: &DomainState, key: &str) -> FormShown {
        let view = shown(state, Lang::En, key);
        let Some(Item::Form(form)) = view.sections.iter().flat_map(|section| &section.items).find(|item| matches!(item, Item::Form(_))).cloned() else { panic!("{key} shows no form: {view:?}") };
        FormShown { title: view.title.clone(), fields: form.fields }
    }

    struct FormShown {
        title: Option<String>,
        fields: Vec<alondra_view_model::Field>,
    }

    fn field_value(form: &FormShown, id: &str) -> serde_json::Value {
        form.fields.iter().find(|field| field.id == id).unwrap_or_else(|| panic!("the form has no field {id}")).value.clone()
    }

    fn plan_map() -> SpecMap {
        the_map(&with_map(&planned(), Lang::En, "task_specs:t-1"))
    }

    // spec: task-specs-screen/editing/edit-selected
    #[test]
    fn the_action_edit_opens_the_form_of_the_node_or_of_one_of_its_parts() {
        let map = plan_map();
        let spec = action(&map, "spec:billing.partial", "e");
        assert_eq!((spec.label.as_str(), choices(spec)), ("Edit", vec!["The spec", "Diagram “Refund flow”"]));
        let spec_links = links(spec);
        let spec_handle = handle_after(spec_links[0], "task_specs:t-1:spec:");
        assert_eq!(spec_links[1].split_once(":part:diagram:s").map(|(editor, _)| editor), Some("task_specs:t-1"), "{spec_links:?}");
        assert!(spec_links[1].contains(&format!(":part:diagram:s{spec_handle}:")), "{spec_links:?}");
        let scenario = action(&map, "scenario:billing.partial/part", "e");
        assert_eq!(choices(scenario), ["The scenario", "Mockup “Refund sheet”"]);
        let scenario_links = links(scenario);
        let scenario_handle = handle_after(scenario_links[0], "task_specs:t-1:scenario:");
        assert!(scenario_links[1].starts_with(&format!("task_specs:t-1:part:mockup:c{scenario_handle}:")), "{scenario_links:?}");
        let all = [spec_links.clone(), scenario_links.clone()].concat();
        assert_eq!(all.iter().collect::<std::collections::BTreeSet<_>>().len(), all.len(), "each option opens its own form: {all:?}");
        let plain = action(&map, "scenario:billing.partial/at-once", "e");
        assert!(plain.options.is_empty(), "{plain:?}");
        let at_once_key = opened_form(plain);
        let at_once_handle = handle_after(&at_once_key, "task_specs:t-1:scenario:");
        assert!(at_once_handle != scenario_handle && !at_once_handle.starts_with("new-"), "{at_once_key}: the form of its own scenario, not of another or a blank one");
        let at_once = form_of(&planned(), &at_once_key);
        assert_eq!(at_once.title.as_deref(), Some("Two refunds at the same time"));
        assert_eq!(field_value(&at_once, "id"), "at-once");
        assert_eq!(field_value(&at_once, "title"), "Two refunds at the same time");
        assert_eq!(field_value(&at_once, "steps"), "Given an order with 20 EUR left\nWhen two refunds of 20 EUR arrive together\nThen only one is paid");
        assert_eq!(field_value(&at_once, "judged"), false, "it carries no judgment");
        let mut judged = planned();
        let draft = judged.tasks.get_mut(&"t-1".into()).unwrap().specs.draft.as_mut().unwrap();
        let Some(SpecContent::Text(feature)) = draft.files.get_mut(PARTIAL_PATH).unwrap() else { panic!("the feature is text") };
        *feature = feature.replace("  @id:at-once\n", "  @id:at-once @judged\n");
        assert_eq!(field_value(&form_of(&judged, &at_once_key), "judged"), true, "the form says it is judged");
        let part_form = form_of(&planned(), scenario_links[0]);
        assert_eq!(field_value(&part_form, "id"), "part");
        assert_eq!(field_value(&part_form, "title"), "Part of an order");
        let decision = action(&map, "decision:refund-what-is-left", "e");
        assert!(decision.options.is_empty(), "{decision:?}");
        let decision_key = opened_form(decision);
        let decision_handle = handle_after(&decision_key, "task_specs:t-1:decision:");
        assert!(decision_handle != "new" && !all.contains(&decision_key.as_str()), "{decision_key}: the form of its own decision, not a blank one");
        let mut superseding = planned();
        let draft = superseding.tasks.get_mut(&"t-1".into()).unwrap().specs.draft.as_mut().unwrap();
        let decision_fields = alondra_domain_model::DecisionFields {
            id: "refund-what-is-left".into(), title: "A refund never exceeds what is left of its order".into(), context: "Why".into(),
            decision: "What".into(), consequences: "Then".into(), confirmation: "A test".into(), supersedes: vec!["refund-whatever".into()],
        };
        draft.files.insert(DECISION_PATH.into(), Some(SpecContent::Text(model_specs::decision_text(&decision_fields, "proposed", "2026-11-30"))));
        let decision_form = form_of(&superseding, &decision_key);
        assert_eq!(decision_form.title.as_deref(), Some("A refund never exceeds what is left of its order"));
        let sections: Vec<_> = ["id", "title", "context", "decision", "consequences", "confirmation", "supersedes"].iter().map(|id| (*id, field_value(&decision_form, id))).collect();
        assert_eq!(sections, [
            ("id", "refund-what-is-left".into()), ("title", "A refund never exceeds what is left of its order".into()), ("context", "Why".into()),
            ("decision", "What".into()), ("consequences", "Then".into()), ("confirmation", "A test".into()), ("supersedes", "refund-whatever".into()),
        ]);
        let spanish = the_map(&with_map(&planned(), Lang::Es, "task_specs:t-1"));
        assert_eq!(action(&spanish, "spec:billing.partial", "e").label, "Editar");
        assert_eq!(action(&spanish, "scenario:billing.partial/part", "e").label, "Editar");
    }

    // spec: task-specs-screen/editing/add-inside
    #[test]
    fn the_action_add_adds_inside_the_node() {
        let map = plan_map();
        let spec_handle = handle_after(links(action(&map, "spec:billing.partial", "e"))[0], "task_specs:t-1:spec:").to_owned();
        let scenario_handle = match &action(&map, "scenario:billing.partial/at-once", "e").link {
            Some(Link::View { key }) => handle_after(key, "task_specs:t-1:scenario:").to_owned(),
            other => panic!("{other:?}"),
        };
        let nodes: [(&str, Vec<&str>, Vec<String>); 5] = [
            ("component:billing", vec!["A spec"], vec!["task_specs:t-1:spec:new".into()]),
            ("spec:billing.partial", vec!["A scenario", "A diagram", "A mockup"], vec![
                format!("task_specs:t-1:scenario:new-{spec_handle}"),
                format!("task_specs:t-1:part:diagram:s{spec_handle}:new"),
                format!("task_specs:t-1:part:mockup:s{spec_handle}:new"),
            ]),
            ("scenario:billing.partial/at-once", vec!["A diagram", "A mockup"], vec![
                format!("task_specs:t-1:part:diagram:c{scenario_handle}:new"),
                format!("task_specs:t-1:part:mockup:c{scenario_handle}:new"),
            ]),
            ("decisions", vec!["A decision"], vec!["task_specs:t-1:decision:new".into()]),
            ("components", vec!["A spec in a new component"], vec!["task_specs:t-1:spec:new".into()]),
        ];
        let spanish = the_map(&with_map(&planned(), Lang::Es, "task_specs:t-1"));
        for (id, wanted, opens) in nodes {
            let add = action(&map, id, "a");
            assert_eq!((add.label.as_str(), choices(add)), ("Add", wanted), "{id}");
            assert_eq!(links(add), opens, "{id}");
            assert_eq!(action(&spanish, id, "a").label, "Añadir", "{id}");
        }
    }

    // spec: task-specs-screen/editing/take-out
    // spec: task-specs-screen/editing/take-out-2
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

    // spec: task-specs-screen/editing/change-level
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

    // spec: task-specs-screen/editing/no-separate-list
    #[test]
    fn there_is_no_separate_list_of_what_to_edit() {
        for (lang, title) in [(Lang::En, "Choose what to edit"), (Lang::Es, "Elegir qué editar")] {
            let view = with_map(&planned(), lang, "task_specs:t-1");
            assert!(view.sections.iter().all(|section| section.title.as_deref() != Some(title)), "{:?}", view.sections.iter().map(|s| &s.id).collect::<Vec<_>>());
            assert!(!serde_json::to_string(&view).unwrap().contains(title));
            let map_section = view.sections.iter().find(|section| section.items.iter().any(|item| matches!(item, Item::SpecMap(_)))).unwrap();
            let others: Vec<&str> = view.sections.iter().filter(|section| section.id != map_section.id).map(|section| section.id.as_str()).collect();
            assert!(others.iter().all(|id| !["documents", "specs", "decisions", "files"].contains(id)), "{others:?}");
            let listings = view.sections.iter().flat_map(|section| &section.items).filter(|item| matches!(item, Item::Facts(_) | Item::Row(_))).count();
            assert_eq!(listings, 0, "no item lists the files to edit");
        }
    }

    fn card_view(state: &DomainState, lang: Lang, key: &str) -> View {
        render(state, &LiveSnapshot::default(), Client::Tui, lang, key, "")
    }

    fn section_of(view: &View) -> &Section {
        view.sections.iter().find(|section| section.id == "specs").unwrap_or_else(|| panic!("no section of specs: {view:?}"))
    }

    fn says_the_way(view: &View, label: &str, key: &str) {
        let shown = serde_json::to_string(view).unwrap();
        let linked = section_of(view).items.iter().filter_map(|item| match item { Item::Actions(bar) => Some(&bar.actions), _ => None }).flatten()
            .filter(|action| action.label == label && matches!(&action.link, Some(Link::View { key: found }) if found == key)).count();
        assert_eq!(linked, 1, "{label} → {key}: {shown}");
    }

    fn says_the_way_once_with_the_cards_buttons(view: &View, label: &str, key: &str) {
        let shown = serde_json::to_string(view).unwrap();
        let leads = |action: &&crate::CardAction| matches!(&action.link, Some(Link::View { key: found }) if found == key);
        let buttons = view.sections.iter().flat_map(|section| &section.items).filter_map(|item| match item { Item::Card(card) => Some(&card.actions), _ => None }).flatten()
            .filter(|action| action.label == label).filter(leads).count();
        assert_eq!((buttons, shown.matches(&format!(r#""key":"{key}""#)).count()), (1, 1), "{label} → {key}: {shown}");
    }

    fn no_map_nor_tab(view: &View) {
        assert!(view.tabs.is_empty() && view.sections.iter().all(|section| section.tab.is_none()), "{:?}", view.tabs);
        let shown = serde_json::to_string(view).unwrap();
        assert!(!shown.contains(r#""type":"spec_map""#) && !shown.contains("spec_sheet") && !shown.contains("decision_sheet") && !shown.contains("specs/billing"), "{shown}");
    }

    fn summed_up(mut state: DomainState) -> DomainState {
        let draft = state.tasks.get_mut(&"t-1".into()).unwrap().specs.draft.as_mut().unwrap();
        draft.summary = Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left"));
        state
    }

    // spec: task-specs-screen/from-cards/plan-card
    #[test]
    fn a_plan_card_says_the_count_the_summary_and_leads_to_the_specs() {
        for (state, lang, button) in [
            (crate::tests::probata_map_tests::waiting(), Lang::En, "See the specs"),
            (crate::tests::probata_map_tests::waiting(), Lang::Es, "Ver las specs"),
            (planned(), Lang::En, "Edit the specs"),
            (planned(), Lang::Es, "Editar las specs"),
        ] {
            let view = card_view(&summed_up(state), lang, "card:i-1");
            no_map_nor_tab(&view);
            let items = &section_of(&view).items;
            let [Item::Markdown(count)] = &items[..] else { panic!("{items:?}") };
            assert!(count.text.to_lowercase().contains("spec"), "{items:?}");
            let order: Vec<&str> = view.sections.iter().map(|section| section.id.as_str()).collect();
            assert_eq!(&order[..2], ["card", "summary"], "{order:?}");
            assert!(order.iter().position(|id| *id == "content") < order.iter().position(|id| *id == "specs"), "{order:?}");
            let [Item::Markdown(summary)] = &view.sections[1].items[..] else { panic!("{:?}", view.sections[1]) };
            assert!(summary.text.starts_with("**Refunds give back what is left**") && !summary.text.contains(alondra_domain_model::spec_summary::SpecSummary::origin(lang)) && summary.commentable, "{summary:?}");
            says_the_way_once_with_the_cards_buttons(&view, button, "task_specs:t-1");
        }
    }

    // spec: task-specs-screen/from-cards/plan-stored-before
    #[test]
    fn a_plan_proposed_before_summaries_still_leads_to_its_specs() {
        let view = card_view(&planned(), Lang::En, "card:i-1");
        let items = &section_of(&view).items;
        assert!(matches!(&items[..], [Item::Markdown(_)]), "{items:?}");
        says_the_way_once_with_the_cards_buttons(&view, "Edit the specs", "task_specs:t-1");
    }

    // spec: delivery-card/folded-parts/a-folded-part-opens-in-every-client
    #[test]
    fn a_delivery_with_every_scenario_validated_matches_goldens() {
        let mut state = delivery();
        let delivered = &mut state.tasks.get_mut(&"t-1".into()).unwrap().validation.delivered[0];
        for spec in &mut delivered.specs {
            let one = spec.scenarios[0].clone();
            spec.scenarios = (0..13).map(|n| alondra_domain_model::DeliveredScenario {
                id: format!("{}/s{n}", spec.id), title: format!("s{n}"), states: vec![("passes".into(), "valid".into())], judged: None, verdicts: vec![], ..one.clone()
            }).collect();
        }
        for (filename, client, expected) in [
            ("card-delivery-folded.json", Client::Ios, include_str!("../../../fixtures/views/cards/card-delivery-folded.json")),
            ("card-delivery-folded-mac.json", Client::Mac, include_str!("../../../fixtures/views/cards/card-delivery-folded-mac.json")),
            ("card-delivery-folded-tui.json", Client::Tui, include_str!("../../../fixtures/views/cards/card-delivery-folded-tui.json")),
        ] {
            let view = render(&state, &LiveSnapshot::default(), client, Lang::En, "card:i-3", "2026-09-30T10:00:00Z");
            let specs = section_of(&view);
            assert_eq!((specs.collapsed, specs.title.as_deref()), (true, Some("Specs · 26 validated")), "{client:?}");
            crate::tests::assert_golden(filename, &view, expected);
        }
    }

    // spec: task-specs-screen/from-cards/delivery-card
    // spec: delivery-card/folded-parts/a-folded-part-opens-in-every-client
    #[test]
    fn a_final_delivery_keeps_its_rows_and_leads_to_the_specs() {
        for client in [Client::Tui, Client::Ios, Client::Mac] {
            let view = render(&delivery(), &LiveSnapshot::default(), client, Lang::En, "card:i-3", "");
            let specs = section_of(&view);
            assert!(matches!(specs.items.last(), Some(Item::Actions(_))), "{client:?}: {specs:?}");
            says_the_way(&view, "See the specs", "task_specs:t-1:card:i-3");
        }
        let view = card_view(&delivery(), Lang::En, "card:i-3");
        no_map_nor_tab(&view);
        let items = &section_of(&view).items;
        assert!(items.len() > 1 && matches!(items.last(), Some(Item::Actions(_))), "{items:?}");
        says_the_way(&view, "See the specs", "task_specs:t-1:card:i-3");
    }

    fn system_card(state: &mut DomainState, spec_card: alondra_domain_model::spec_card::SpecCard) {
        use alondra_domain_model::{Author, CardSpec, SystemCard};
        let own = CardSpec { system: Some(SystemCard::SpecChange), ..spec_card.card(&state.tasks[&"t-1".into()], Lang::En) };
        let card = state.interactions.get_mut(&"i-2".into()).unwrap();
        card.author = Author::System;
        card.system_card = Some(SystemCard::SpecChange);
        card.card = own;
        card.payload = InteractionPayload::Question { options: spec_card.options(Lang::En), answer: None };
        card.body = spec_card.to_body();
    }

    fn changing() -> DomainState {
        let mut state = delivery();
        let task = state.tasks.get_mut(&"t-1".into()).unwrap();
        task.validation.delivered.clear();
        let was = task.specs.approved.as_ref().unwrap().files[PARTIAL_PATH].clone();
        let now = super::super::spec_map_tests::PARTIAL.replace("    When 10 EUR are refunded\n", "    When 15 EUR are refunded\n");
        task.specs.amended(SpecAmendment {
            id: "a1".into(), reason: "Refund in two steps".into(), state: AmendmentState::Proposed,
            files: [(PARTIAL_PATH.to_owned(), Some(SpecContent::Text(now)))].into(),
            before: [(PARTIAL_PATH.to_owned(), was)].into(), check: None, card: Some("i-2".into()), words: None, summary: None, by_user: None,
        });
        system_card(&mut state, alondra_domain_model::spec_card::SpecCard::Amendment { task: "t-1".into(), id: "a1".into() });
        state
    }

    fn deciding() -> DomainState {
        let mut state = delivery();
        let task = state.tasks.get_mut(&"t-1".into()).unwrap();
        task.validation.delivered.clear();
        let approved = task.specs.approved.clone().unwrap();
        task.specs.proposed_decisions.push(alondra_domain_model::ProposedDecision {
            id: "refund-what-is-left".into(), title: "A refund never exceeds what is left".into(), card: "i-2".into(),
            files: [(DECISION_PATH.to_owned(), approved.files[DECISION_PATH].clone())].into(), before: Default::default(),
            dirs: approved.dirs.clone(), mode: approved.mode, summary: None, probata: None, probata_joined: None,
        });
        system_card(&mut state, alondra_domain_model::spec_card::SpecCard::Decision { task: "t-1".into(), id: "refund-what-is-left".into() });
        state
    }

    // spec: task-specs-screen/from-cards/change-card
    #[test]
    fn the_card_of_a_change_or_of_a_decision_leads_to_its_specs() {
        for (state, buttons) in [(changing(), ["Approve the change", "Keep the approved specs"]), (deciding(), ["Accept the decision", "Reject the decision"])] {
            let view = card_view(&state, Lang::En, "card:i-2");
            no_map_nor_tab(&view);
            let shown = serde_json::to_string(&view).unwrap();
            assert!(buttons.iter().all(|button| shown.contains(button)), "{buttons:?}: {shown}");
            assert!(shown.contains("See the specs") && shown.contains("task_specs:t-1:card:i-2"), "{shown}");
        }
    }

    // spec: task-specs-screen/from-cards/opened-from-a-card
    #[test]
    fn the_specs_of_a_card_open_on_its_own_map() {
        let changed = the_map(&with_map(&changing(), Lang::En, "card:i-2"));
        assert_eq!(node(&changed, "scenario:billing.partial/part").mark.as_ref().unwrap().word, "changed");
        let decided = the_map(&with_map(&deciding(), Lang::En, "card:i-2"));
        assert_eq!(node(&decided, "decision:refund-what-is-left").mark.as_ref().unwrap().word, "new");
        let delivered = the_map(&with_map(&delivery(), Lang::En, "card:i-3"));
        assert_eq!(delivered.nodes.iter().filter(|node| node.kind == MapKind::Scenario && node.state.is_some()).count(), 6);
    }

    // spec: task-specs-screen/from-cards/project-without-specs
    #[test]
    fn in_a_project_without_specs_a_card_holds_nothing_about_specs() {
        let mut state = fixture();
        state.holds.insert("i-1".into(), Hold::Plan);
        for key in ["card:i-1", "card:i-3"] {
            let view = card_view(&state, Lang::En, key);
            let shown = serde_json::to_string(&view).unwrap();
            assert!(view.tabs.is_empty() && view.sections.iter().all(|section| section.id != "specs"), "{key}: {shown}");
            assert!(!shown.contains("task_specs:"), "{key}: {shown}");
        }
    }

    // spec: task-specs-screen/from-cards/plan-without-spec-changes
    #[test]
    fn a_plan_that_changes_no_spec_only_says_so() {
        let state = planned_empty();
        for (lang, said) in [(Lang::En, "This plan changes no spec"), (Lang::Es, "Este plan no cambia ninguna spec")] {
            let view = card_view(&state, lang, "card:i-1");
            let section = section_of(&view);
            assert!(matches!(&section.items[..], [Item::Markdown(markdown)] if markdown.text.contains(said)), "{section:?}");
        }
    }

    fn planned_empty() -> DomainState {
        let mut state = planned();
        let draft = state.tasks.get_mut(&"t-1".into()).unwrap().specs.draft.as_mut().unwrap();
        draft.level = SpecLevel::None;
        draft.files.clear();
        state
    }

    // spec: task-specs-screen/from-task-detail/approved-specs-read-only
    #[test]
    fn after_approval_the_map_allows_nothing() {
        let map = the_map(&with_map(&approved(), Lang::En, "task_specs:t-1"));
        assert!(map.nodes.iter().all(|node| node.actions.is_empty()));
        assert_eq!(node(&map, "spec:billing.partial").mark.as_ref().map(|mark| mark.word.as_str()), Some("new"));
        assert_eq!(node(&map, "spec:billing.refund").mark.as_ref().map(|mark| mark.word.as_str()), Some("changed"));
    }
}
