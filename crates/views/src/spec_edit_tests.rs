//! The user's edit of the specs on the screens: the commands of a map's nodes, the preview and the
//! lines and menus of the cards, for clients with and without the editor.
use super::probata_map_tests::{approved_with, delivered_with, map, proposal, scenario};
use super::spec_map_tests::{node, planned_with, the_map};
use super::*;
use alondra_domain_model::specs::{self, EditedFile, KeptSpec, RestComponent, SpecProblem, UserSpecEdit};
use alondra_domain_model::{ProbataMap, RequestedChange, SpecCheck, SpecContent, TaskState};
use alondra_view_model::spec_editor::preview_key;
use serde_json::json;

const REFUNDS: &str = "specs/billing/refunds.feature";
const ORDER: &str = "specs/billing/order.toml";
const EDITOR: &str = "probata_map,spec_editor";
const PLAIN: &str = "probata_map";

/// The map of the fixtures with the files each thing comes from.
fn read_map() -> ProbataMap {
    let mut read = map();
    read.views["views"].as_array_mut().unwrap().push(json!({ "view": "state-machine", "ref": "billing/Order", "id": "Order", "component": "billing", "change": "unchanged", "states": [], "edges": [],
        "source": { "file": ORDER, "line": 4 } }));
    let sources = [("billing/refunds", REFUNDS, 3), ("billing/refunds/full", REFUNDS, 12), ("billing/never-exceeds", "specs/billing/adr/never-exceeds.md", 1)];
    let views = read.views["views"].as_array_mut().unwrap();
    views.push(json!({ "view": "decision", "ref": "billing/hold-payment", "component": "billing", "id": "hold-payment", "status": "accepted",
        "title": "Hold the payment", "body": "Held.", "rested_on_by": [], "change": "unchanged",
        "source": { "file": "specs/billing/adr/hold-payment.md", "line": 1 } }));
    for view in views {
        if let Some((_, file, line)) = sources.iter().find(|(reference, _, _)| view["ref"] == *reference) {
            view["source"] = json!({ "file": file, "line": line });
        }
    }
    read.views["components"][0]["files"] = json!([REFUNDS, "specs/billing/receipts.feature", "specs/billing/partial-refunds.feature"]);
    read.rest = vec![RestComponent { id: "ledger".into(), specs: vec![KeptSpec { id: "ledger.entries".into(), path: "specs/ledger/entries.feature".into(), title: "Entries".into(), scenarios: 1 }] }];
    read
}

fn with_map(read: ProbataMap) -> DomainState {
    planned_with(proposal(Some(read)))
}

fn edit_of(state: &mut DomainState, task: &str, check: SpecCheck) {
    let task = state.tasks.get_mut(&task.into()).unwrap();
    let held = |path: &str| task.specs.draft.as_ref().and_then(|draft| draft.files.get(path))
        .or_else(|| task.specs.approved.as_ref().and_then(|approved| approved.files.get(path)))
        .and_then(Option::as_ref);
    let files = [REFUNDS, "specs/billing/receipts.feature"].into_iter()
        .map(|path| (path.to_owned(), EditedFile { text: "Feature: Refunds\n".into(), from: specs::fingerprint(held(path)), removed: false }))
        .collect();
    task.specs.edit = Some(UserSpecEdit { version: 3, files, user_id: "u".into(), saved_at: 1, check: Some(Box::new(check)) });
}

fn read_check(read: ProbataMap) -> SpecCheck {
    SpecCheck { probata: Some(read.into()), ..SpecCheck::default() }
}

fn edited() -> DomainState {
    let mut state = with_map(read_map());
    edit_of(&mut state, "t-1", read_check(read_map()));
    let card = state.interactions.get_mut(&"i-1".into()).unwrap();
    card.card = alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Review, &card.body)
        .content(alondra_domain_model::ContentKind::Plan, "Refunds give back what was paid.\n\n- [ ] Refund in full");
    state
}

fn shown(state: &DomainState, lang: Lang, key: &str, capabilities: &str) -> View {
    let mut view = render(state, &LiveSnapshot::default(), Client::Tui, lang, key, "");
    ClientCapabilities::parse(capabilities).unwrap().adapt_view(&mut view, lang);
    view
}

fn plan_map(state: &DomainState, lang: Lang, capabilities: &str) -> SpecMap {
    the_map(&shown(state, lang, "task_specs:t-1", capabilities))
}

fn preview(state: &DomainState, lang: Lang, task: &str) -> View {
    shown(state, lang, &preview_key(task), EDITOR)
}

fn action<'a>(actions: &'a [Action], label: &str) -> &'a Action {
    actions.iter().find(|action| action.label == label).unwrap_or_else(|| panic!("no {label} in {actions:?}"))
}

fn has(map: &SpecMap, label: &str) -> bool {
    map.nodes.iter().flat_map(|node| &node.actions).any(|action| action.label == label)
}

fn opens(map: &SpecMap, id: &str) -> (String, u32) {
    let edit = action(&node(map, id).actions, "Edit");
    assert_eq!(edit.key.as_deref(), Some("e"), "{id}");
    match &edit.link {
        Some(Link::Local { local: LocalLink::SpecEditor { path, line, .. } }) => (path.clone(), *line),
        other => panic!("{id} opens {other:?}"),
    }
}

fn title_of(action: &Action) -> &str {
    action.confirm.as_ref().map(|confirm| confirm.title.as_str()).unwrap_or_default()
}

fn notices(view: &View) -> Vec<String> {
    view.sections.iter().flat_map(|section| &section.items).filter_map(|item| match item { Item::Notice(notice) => Some(notice.text.clone()), _ => None }).collect()
}

fn bar(view: &View) -> Vec<Action> {
    view.sections.iter().filter(|section| section.id == "spec_edit").flat_map(|section| &section.items)
        .filter_map(|item| match item { Item::Actions(bar) => Some(bar.actions.clone()), _ => None }).flatten().collect()
}

fn card_actions(view: &View) -> Vec<Action> {
    view.sections.iter().flat_map(|section| &section.items).find_map(|item| match item {
        Item::Card(card) => Some(card.actions.iter().chain(&card.reply).cloned().map(Action::from).collect()),
        _ => None,
    }).expect("a card")
}

fn labels(options: &[ActionOption]) -> Vec<(&str, &str)> {
    options.iter().map(|option| (option.id.as_str(), option.label.as_str())).collect()
}

// spec: task-specs-screen/edits-on-the-map/edit-a-node
#[test]
fn every_node_with_a_file_opens_the_editor_at_its_line() {
    let map = plan_map(&with_map(read_map()), Lang::En, EDITOR);
    assert_eq!(opens(&map, "scenario:billing/refunds/full"), (REFUNDS.into(), 12));
    assert_eq!(opens(&map, "spec:billing/refunds"), (REFUNDS.into(), 3));
    assert_eq!(opens(&map, "component:billing"), ("specs/billing/partial-refunds.feature".into(), 1));
    assert_eq!(opens(&map, "machine:billing/Order"), (ORDER.into(), 4));
    assert_eq!(opens(&map, "decision:billing/never-exceeds"), ("specs/billing/adr/never-exceeds.md".into(), 1));
    assert_eq!(opens(&map, "file:specs/probata.toml"), ("specs/probata.toml".into(), 1));
    assert_eq!(opens(&map, "component:ledger"), ("specs/ledger/entries.feature".into(), 1));
    assert_eq!(action(&node(&map, "scenario:billing/refunds/full").actions, "Request a change").key.as_deref(), Some("c"));
    let spanish = plan_map(&with_map(read_map()), Lang::Es, EDITOR);
    assert_eq!(action(&node(&spanish, "scenario:billing/refunds/full").actions, "Editar").key.as_deref(), Some("e"));
}

// spec: task-specs-screen/edits-on-the-map/add-inside
#[test]
fn adding_offers_what_fits_inside_each_node_and_asks_its_title() {
    let map = plan_map(&with_map(read_map()), Lang::Es, EDITOR);
    for (id, choices) in [
        ("spec:billing/refunds", vec![("scenario", "Un escenario")]),
        ("component:billing", vec![("spec", "Una spec"), ("decision", "Una decisión")]),
        ("components", vec![("component", "Un componente")]),
    ] {
        let add = action(&node(&map, id).actions, "Añadir");
        assert_eq!((add.key.as_deref(), labels(&add.options)), (Some("a"), choices), "{id}");
        assert!(matches!(add.presentation, Presentation::Menu), "{id}");
        for option in &add.options {
            assert!(matches!(&option.input, Input::Text { placeholder, required: true, .. } if placeholder == "Título"), "{id}: {option:?}");
        }
    }
}

// spec: task-specs-screen/edits-on-the-map/rename
#[test]
fn renaming_is_offered_on_what_has_a_name_of_its_own_and_asks_for_it() {
    let map = plan_map(&with_map(read_map()), Lang::Es, EDITOR);
    for id in ["scenario:billing/refunds/full", "decision:billing/never-exceeds", "component:billing"] {
        let held = node(&map, id);
        assert!(held.shortened.is_none(), "{id} is shown whole");
        let rename = action(&held.actions, "Renombrar");
        assert_eq!(rename.key.as_deref(), Some("R"), "{id}");
        assert!(matches!(&rename.input, Input::Text { placeholder, required: true, .. } if placeholder == "Título"), "{id}: {rename:?}");
    }
}

// spec: task-specs-screen/edits-on-the-map/take-out
#[test]
fn taking_out_asks_first() {
    let map = plan_map(&with_map(read_map()), Lang::Es, EDITOR);
    for (id, question) in [
        ("scenario:billing/refunds/full", "¿Quitar «Refund in full» de las specs?"),
        ("component:billing", "¿Quitar «billing» y sus 5 ficheros de las specs?"),
        ("decision:billing/never-exceeds", "¿Quitar «A refund never exceeds what is left» de las specs?"),
    ] {
        let out = action(&node(&map, id).actions, "Quitar");
        assert_eq!((out.key.as_deref(), title_of(out)), (Some("x"), question));
    }
}

// spec: task-specs-screen/edits-on-the-map/decision-replaced
#[test]
fn a_decision_the_project_already_has_is_replaced() {
    let map = plan_map(&with_map(read_map()), Lang::Es, EDITOR);
    let old = &node(&map, "decision:billing/hold-payment").actions;
    let replace = action(old, "Sustituir");
    assert_eq!(replace.key.as_deref(), Some("R"));
    assert!(matches!(replace.input, Input::Text { required: true, .. }));
    assert!(old.iter().all(|action| action.label != "Renombrar" && action.label != "Quitar"), "{old:?}");
}

// spec: task-specs-screen/edits-on-the-map/where-it-can-be-edited
#[test]
fn the_map_offers_to_edit_only_what_can_be_edited() {
    assert!(has(&plan_map(&with_map(read_map()), Lang::En, EDITOR), "Edit"));
    let mut approved = approved_with(Some(read_map()));
    assert!(has(&plan_map(&approved, Lang::En, EDITOR), "Edit"));
    for over in [TaskState::Done, TaskState::Cancelled] {
        approved.tasks.get_mut(&"t-1".into()).unwrap().state = over;
        let map = plan_map(&approved, Lang::En, EDITOR);
        assert!(!has(&map, "Edit") && !has(&map, "Rename") && !has(&map, "Take out"));
    }
    let previous = super::spec_map_tests::planned();
    let map = the_map(&shown(&previous, Lang::En, "task_specs:t-1", "spec_map,spec_editor"));
    assert!(map.nodes.iter().flat_map(|node| &node.actions).all(|action| !matches!(action.link, Some(Link::Local { local: LocalLink::SpecEditor { .. } }))));
}

// spec: task-specs-screen/edits-on-the-map/only-with-the-editor
// spec: task-specs-screen/probata-map/read-only
#[test]
fn a_client_without_the_editor_keeps_the_map_it_had() {
    let state = with_map(read_map());
    let (with, without) = (plan_map(&state, Lang::En, EDITOR), plan_map(&state, Lang::En, PLAIN));
    for label in ["Edit", "Add", "Rename", "Take out", "Replace", "Take out of the plan"] {
        assert!(!has(&without, label), "{label}");
    }
    assert_eq!(node(&without, "summary").actions[0].label, "Change the level");
    let mut stripped = with;
    for node in &mut stripped.nodes {
        node.actions.retain(|action| action.label == "Request a change" || action.label == "Change the level");
    }
    assert_eq!(serde_json::to_value(&stripped).unwrap(), serde_json::to_value(&without).unwrap());
    let approved = plan_map(&approved_with(Some(read_map())), Lang::En, PLAIN);
    assert!(node(&approved, "summary").actions.is_empty());
}

fn changed_map() -> ProbataMap {
    let mut read = read_map();
    let mut twice = scenario("billing/refunds/twice", "Refund twice", "new", "it is refunded again", "nothing is paid");
    twice["source"] = json!({ "file": REFUNDS, "line": 20 });
    read.views["views"].as_array_mut().unwrap().push(twice);
    read.files = vec![super::probata_map_tests::file(REFUNDS, Some("Feature: Refunds\n    Then 30 EUR\n"), Some("Feature: Refunds\n    Then 20 EUR\n"))];
    read
}

// spec: task-specs-screen/edits-on-the-map/preview
#[test]
fn the_preview_is_a_map_of_what_the_edit_changes() {
    let mut state = with_map(read_map());
    edit_of(&mut state, "t-1", read_check(changed_map()));
    let map = the_map(&preview(&state, Lang::Es, "t-1"));
    assert!(map.stage.starts_with("Tu edición, sin aplicar"), "{}", map.stage);
    assert_eq!(node(&map, "scenario:billing/refunds/twice").mark.as_ref().unwrap().word, "nuevo");
    let full = serde_json::to_string(node(&map, "scenario:billing/refunds/full")).unwrap();
    assert!(full.contains("Antes") && full.contains("Ahora"), "{full}");
    assert!(node(&map, &format!("file:{REFUNDS}")).diff.is_some());
    assert_eq!(action(&map.actions, "Aplicar").key.as_deref(), Some("p"));
    assert_eq!(action(&map.actions, "Descartar").key.as_deref(), Some("X"));
    assert!(has(&map, "Editar"));
}

// spec: task-specs-screen/edits-on-the-map/preview-with-errors
#[test]
fn the_preview_of_an_edit_with_errors_lists_them() {
    let problems = vec![SpecProblem::new("P113", REFUNDS, 12, "rule `refunds/full` needs a `then`"), SpecProblem::new("P999", REFUNDS, 4, "a sentence of a later Probata"), SpecProblem::new("P096", REFUNDS, 3, "`rests on billing/never-exceed` names no decision")];
    let mut state = with_map(read_map());
    edit_of(&mut state, "t-1", SpecCheck { problems, ..SpecCheck::default() });
    let edit = state.tasks.get_mut(&"t-1".into()).unwrap().specs.edit.as_mut().unwrap();
    edit.files.get_mut(REFUNDS).unwrap().text = format!("Feature: Refunds\n{}  Scenario: Refund in full\n", "\n".repeat(9));
    for (lang, reason, said) in [
        (Lang::En, "Correct the 3 errors first", ["What happens at the end is missing", "a sentence of a later Probata", "There is no decision with that name"]),
        (Lang::Es, "Corrige antes los 3 errores", ["Falta decir qué pasa al final", "Probata señala un error en esta línea (P999)", "No hay ninguna decisión con ese nombre"]),
    ] {
        let view = preview(&state, lang, "t-1");
        let apply = bar(&view).remove(0);
        assert_eq!((apply.enabled, apply.disabled_reason.as_deref()), (false, Some(reason)));
        let rows: Vec<&Row> = view.sections.iter().filter(|section| section.id == "errors").flat_map(|section| &section.items)
            .filter_map(|item| match item { Item::Row(row) => Some(row), _ => None }).collect();
        assert_eq!(rows.iter().map(|row| row.title.clone()).collect::<Vec<_>>(), ["Refund in full", "Refunds", "Refunds"]);
        assert_eq!(rows.iter().filter_map(|row| row.subtitle.clone()).collect::<Vec<_>>(), [format!("{} · {REFUNDS}:12", said[0]), format!("{} · {REFUNDS}:4", said[1]), format!("{} · {REFUNDS}:3", said[2])]);
        let opened: Vec<_> = rows.iter().map(|row| match &row.link {
            Some(Link::Local { local: LocalLink::SpecEditor { task, path, line } }) => (task.as_str(), path.as_str(), *line),
            other => panic!("{} opens {other:?}", row.title),
        }).collect();
        assert_eq!(opened, [("t-1", REFUNDS, 12), ("t-1", REFUNDS, 4), ("t-1", REFUNDS, 3)]);
    }
}

fn apply_of(state: &DomainState) -> Action {
    let view = preview(state, Lang::Es, "t-1");
    let map = the_map(&view);
    action(&map.actions, "Aplicar").clone()
}

fn building() -> DomainState {
    let mut state = approved_with(Some(read_map()));
    state.tasks.get_mut(&"t-1".into()).unwrap().final_presentation = None;
    edit_of(&mut state, "t-1", read_check(read_map()));
    state
}

fn validating() -> DomainState {
    let mut state = building();
    state.tasks.get_mut(&"t-1".into()).unwrap().validation.rounds.push(alondra_domain_model::ValidationRound {
        number: 1, pr: None, head: "head".into(), implemented: "head".into(), items: Default::default(), own_decisions: None, scope: vec![],
        state: alondra_domain_model::RoundState::Validating, generation: Some(1), findings: None, retried: false, returned: false,
    });
    state
}

fn delivering() -> DomainState {
    let mut state = delivered_with(Some(read_map()));
    state.tasks.get_mut(&"t-1".into()).unwrap().final_presentation = Some("i-3".into());
    edit_of(&mut state, "t-1", read_check(read_map()));
    state
}

// spec: task-specs-screen/edits-on-the-map/apply-asks-what-happens
#[test]
fn applying_says_first_what_it_does() {
    for (state, question) in [
        (edited(), "¿Cambiar la propuesta con tu edición? El plan seguirá esperando tu aprobación."),
        (building(), "¿Aplicar tu edición? Cuenta como aprobada y el agente ajustará el código."),
        (validating(), "¿Aplicar tu edición? La validación se detiene y el trabajo vuelve al agente."),
        (delivering(), "¿Aplicar tu edición? La entrega se retira y el trabajo vuelve al agente."),
    ] {
        assert_eq!(title_of(&apply_of(&state)), question);
    }
}

fn with_amendment(state: &str, card: Option<&str>) -> DomainState {
    let mut built = building();
    let amendment: alondra_domain_model::specs::SpecAmendment = serde_json::from_value(json!({ "id": "a1", "reason": "r", "state": state, "card": card })).unwrap();
    built.tasks.get_mut(&"t-1".into()).unwrap().specs.amendments.push(amendment);
    built
}

// spec: task-specs-screen/edits-on-the-map/apply-disabled
#[test]
fn applying_is_disabled_while_it_cannot_be_done_and_says_why() {
    let mut answered = edited();
    answered.holds.clear();
    let mut merging = building();
    merging.merge_authorizations.insert("auth".into(), alondra_domain_model::MergeAuthorization {
        id: "auth".into(), task_id: "t-1".into(), pr_id: "pr".into(), presentation_id: "i-3".into(), head: "head1".into(),
        method: alondra_domain_model::MergeMethod::Squash, user_id: "ana".into(), valid: true,
        attempt: alondra_domain_model::MergeAttemptState::Claimed, claimed_by: None, at_revision: 1, despite_pending_message: false, lapse: None,
    });
    let mut pr = super::presented_pr().pull_requests[&"pr".into()].clone();
    pr.task_id = "t-1".into();
    let authorization = merging.merge_authorizations.get_mut(&"auth".into()).unwrap();
    (authorization.pr_id, authorization.head) = (pr.id.clone(), pr.head.clone());
    merging.pull_requests.insert(pr.id.clone(), pr);
    let mut moved = building();
    let approved = moved.tasks.get_mut(&"t-1".into()).unwrap().specs.approved.as_mut().unwrap();
    approved.files.insert(REFUNDS.into(), Some(SpecContent::Text("Feature: Changed\n".into())));
    for (state, reason) in [
        (with_amendment("proposed", Some("i-1")), "Responde antes al cambio de specs que propone el agente"),
        (with_amendment("requested", None), "El agente está preparando un cambio de estas specs: respóndelo antes"),
        (answered, "El agente está cambiando el plan: aplícala cuando llegue el nuevo"),
        (merging, "Se está haciendo merge de una PR de esta tarea"),
        (moved, "specs/billing/refunds.feature ha cambiado desde que empezaste. Tu texto sigue guardado"),
    ] {
        let apply = apply_of(&state);
        assert_eq!((apply.enabled, apply.disabled_reason.as_deref()), (false, Some(reason)));
        let map = the_map(&preview(&state, Lang::Es, "t-1"));
        assert!(action(&map.actions, "Descartar").enabled && has(&map, "Editar"));
    }
    let linked = preview(&with_amendment("proposed", Some("i-1")), Lang::Es, "t-1");
    assert!(serde_json::to_string(&linked).unwrap().contains(r#""key":"card:i-1""#));
}

const WAITS: &str = "Tienes una edición de las specs sin aplicar (2 ficheros)";

// spec: task-specs-screen/edits-on-the-map/says-an-edit-waits
#[test]
fn the_map_and_the_cards_say_that_an_edit_waits() {
    let labels = |view: &View| bar(view).into_iter().map(|action| action.label).collect::<Vec<_>>();
    let both = ["Ver tu edición", "Descartar la edición"];
    for (state, key) in [(edited(), "card:i-1"), (delivering(), "card:i-3")] {
        for (capabilities, actions) in [(EDITOR, &both[..]), (PLAIN, &both[1..])] {
            let view = shown(&state, Lang::Es, key, capabilities);
            assert!(notices(&view).iter().any(|notice| notice == WAITS), "{key}: {view:?}");
            assert_eq!(labels(&view), actions, "{key}");
        }
    }
    let map = plan_map(&edited(), Lang::Es, EDITOR);
    assert!(node(&map, "summary").blocks.iter().any(|block| matches!(block, MapBlock::Notice { text, .. } if text == WAITS)));
    assert_eq!(map.actions.iter().filter(|action| both.contains(&action.label.as_str())).count(), 2);
}

// spec: task-specs-screen/edits-on-the-map/discard-asks
#[test]
fn discarding_asks_first() {
    let view = shown(&edited(), Lang::Es, "card:i-1", EDITOR);
    let discard = action(&bar(&view), "Descartar la edición").clone();
    assert_eq!(title_of(&discard), "¿Descartar tu edición de 2 ficheros? No se puede recuperar.");
}

// spec: task-specs-screen/edits-on-the-map/approve-disabled
#[test]
fn the_plan_cannot_be_approved_while_an_edit_waits() {
    for (lang, approve, changes, reason) in [
        (Lang::En, "Approve", "Request changes", "Your edit of the specs is not applied: apply it or discard it first"),
        (Lang::Es, "Aprobar", "Pedir cambios", "Tu edición de las specs está sin aplicar: aplícala o descártala antes"),
    ] {
        let actions = card_actions(&shown(&edited(), lang, "card:i-1", EDITOR));
        let found = action(&actions, approve);
        assert_eq!((found.enabled, found.disabled_reason.as_deref()), (false, Some(reason)));
        assert!(action(&actions, changes).enabled);
    }
}

fn three_requested(state: &mut DomainState, task: &str) {
    state.tasks.get_mut(&task.into()).unwrap().specs.requested.0 = ["c1", "c2", "c3"].map(|id| RequestedChange {
        id: id.into(), element: format!("passage:{id}"), title: id.into(), text: "Split this".into(), user_id: "u".into(), at: 1, orphaned: false,
    }).into();
}

fn delivery_with_pr() -> DomainState {
    let mut state = super::presented_pr();
    edit_of(&mut state, "t", SpecCheck::default());
    state
}

fn pr_button(state: &DomainState, capabilities: &str) -> Action {
    let actions = card_actions(&shown(state, Lang::Es, "card:d", capabilities));
    actions.into_iter().find(|action| action.id.starts_with("merge:")).expect("the card offers the merge")
}

// spec: task-specs-screen/edits-on-the-map/delivery-asks-first
#[test]
fn taking_a_delivery_as_good_with_an_edit_asks_first() {
    let merge = pr_button(&delivery_with_pr(), EDITOR);
    assert_eq!(merge.presentation, Presentation::Menu);
    assert_eq!(merge.description.as_deref(), Some("Tienes una edición de las specs sin aplicar"));
    assert_eq!(labels(&merge.options), [("back", "Volver a tu edición"), ("discard_squash", "Hacer merge y descartarla")]);
    assert_eq!(labels(&pr_button(&delivery_with_pr(), PLAIN).options), [("discard_squash", "Hacer merge y descartarla")]);

    let mut state = super::proposed_plan_fixture();
    super::sdk_told(&mut state, "t-1", "Deliver the report alone".into());
    super::execute(&mut state, alondra_domain_model::Actor::Agent { agent_id: "a-1".into() }, alondra_domain_model::Command::PresentResult {
        checklist: vec![], attachments: vec![], task_id: "t-1".into(), interaction_id: "result-2".into(), body: "Read the report".into(),
        targets: vec![alondra_domain_model::DeliveryTarget::Text { text: "Report".into() }], is_final: true, nothing_to_review: false,
        card: alondra_domain_model::CardSpec::new(alondra_domain_model::CardKind::Review, "Read why the widget is not worth it")
            .content(alondra_domain_model::ContentKind::Report, "Not worth building now."),
    });
    super::sdk_turn_ends(&mut state, "t-1");
    edit_of(&mut state, "t-1", SpecCheck::default());
    let done = action(&card_actions(&shown(&state, Lang::Es, "card:result-2", EDITOR)), "Dar por hecha").clone();
    assert_eq!(labels(&done.options), [("back", "Volver a tu edición"), ("discard", "Darla por hecha y descartarla")]);
}

// spec: task-specs-screen/edits-on-the-map/delivery-with-requested-changes-too
#[test]
fn an_edit_and_requested_changes_are_asked_about_one_after_the_other() {
    let mut state = delivery_with_pr();
    three_requested(&mut state, "t");
    let merge = pr_button(&state, EDITOR);
    let next = merge.options[1].then.as_ref().expect("a second question");
    assert_eq!(next.title, "Tienes 3 cambios pedidos sin enviar");
    assert_eq!(labels(&next.options), [("send", "Enviarlos en vez de hacer merge"), ("discard_drop_squash", "Hacer merge y descartarlos")]);
    assert_eq!(pr_button(&state, PLAIN).options[0].id, "discard_drop_squash");
}

// spec: task-specs-screen/edits-on-the-map/edited-by-the-user
#[test]
fn a_plan_whose_specs_the_user_edited_says_so() {
    let mut state = with_map(read_map());
    let draft = state.tasks.get_mut(&"t-1".into()).unwrap().specs.draft.as_mut().unwrap();
    draft.edited = true;
    draft.summary = Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds can be partial"));
    let mut applied = read_map();
    applied.views["against"] = json!({ "counts": { "rules": { "new": 7 } } });
    draft.check = read_check(applied);
    let view = shown(&state, Lang::Es, "card:i-1", EDITOR);
    let written: Vec<&str> = view.sections.iter().flat_map(|section| &section.items).filter_map(|item| match item { Item::Markdown(markdown) => Some(markdown.text.as_str()), _ => None }).collect();
    assert!(written.iter().any(|text| text.contains("7 nuevos")), "the count of the specs with the edit in: {written:?}");
    let summary = view.sections.iter().find(|section| section.id == "summary").expect("the card opens with the summary");
    let [Item::Notice(edited), Item::Markdown(written)] = &summary.items[..] else { panic!("the notice and the summary under it: {:?}", summary.items) };
    assert_eq!(edited.text, "Has editado estas specs después de este resumen");
    assert!(written.text.contains("Refunds can be partial"), "{}", written.text);
}

// spec: task-specs-screen/large-maps/edit-too-large-to-show
#[test]
fn the_preview_of_an_edit_too_large_for_a_screen_lists_its_files_and_can_be_applied() {
    let mut huge = read_map();
    huge.views["views"].as_array_mut().unwrap().push(scenario("billing/refunds/huge", "Huge", "new", "it is paid", &"a".repeat(alondra_view_model::MAP_BYTES)));
    for check in [read_check(huge.clone()), SpecCheck { probata_joined: Some(huge.into()), ..read_check(read_map()) }] {
        let mut state = with_map(read_map());
        edit_of(&mut state, "t-1", check);
        for (lang, said) in [(Lang::En, "This edit is too large to be previewed: once applied, its map opens in parts"), (Lang::Es, "Esta edición es demasiado grande para la vista previa: al aplicarla, su mapa se abre en partes")] {
            let view = preview(&state, lang, "t-1");
            assert!(view.sections.iter().all(|section| section.id != "spec_map"));
            assert!(serde_json::to_vec(&view).unwrap().len() <= 744 * 1024);
            let actions = bar(&view);
            assert!(actions[0].enabled && actions[1].enabled);
            assert!(view.sections.iter().flat_map(|section| &section.items).any(|item| matches!(item, Item::Notice(notice) if notice.text == said)));
            let rows: Vec<&Row> = view.sections.iter().filter(|section| section.id == "files").flat_map(|section| &section.items)
                .filter_map(|item| match item { Item::Row(row) => Some(row), _ => None }).collect();
            assert_eq!(rows.iter().map(|row| row.title.as_str()).collect::<Vec<_>>(), ["specs/billing/receipts.feature", REFUNDS]);
            assert!(rows.iter().all(|row| matches!(row.link, Some(Link::Local { local: LocalLink::SpecEditor { .. } }))));
        }
    }
}
