//! The views suite of the component `task-specs-screen`: the button of a task's detail to its
//! specs and the screen it opens.
use super::*;
use alondra_domain_model::specs::SpecDirs;
use alondra_domain_model::{AmendmentState, Hold, InteractionId, SpecAmendment, SpecCheck, SpecDraft, SpecFiles, SpecLevel, SpecMode, TaskState};

const BOUNDARY: &str = include_str!("../../../specs/task-specs-screen/boundary.toml");
const OWNED: [(&str, &str); 1] = [("crates/views/src/specs.rs", include_str!("specs.rs"))];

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
    let running = approved();
    let before = sheets(&shown(&running, Lang::En, "task_specs:t-1"));
    assert_eq!(before.len(), 2);
    for ended in [TaskState::Done, TaskState::Cancelled] {
        let mut state = running.clone();
        let task = state.tasks.get_mut(&"t-1".into()).unwrap();
        task.state = ended;
        task.worktrees.clear();
        assert_one_button(&state, Lang::En, "See the specs");
        assert_eq!(sheets(&shown(&state, Lang::En, "task_specs:t-1")), before, "{ended:?}");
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
