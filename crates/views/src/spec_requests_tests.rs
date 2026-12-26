//! The changes asked of the agent on the map of a waiting card, the views suite of the component
//! `task-specs-screen`: the action on every node, each change on its node, the summary and the
//! way to send them.
use super::spec_map_tests::{delivery, node, planned, the_map, with_map};
use super::{action_id::{ActionId, Verb}, *};
use alondra_domain_model::{RequestedChange, SpecLevel};

fn change(id: &str, element: &str, title: &str, text: &str) -> RequestedChange {
    RequestedChange { id: id.into(), element: element.into(), title: title.into(), text: text.into(), user_id: "u".into(), at: 1, orphaned: false }
}

fn holding(mut state: DomainState, changes: Vec<RequestedChange>) -> DomainState {
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.requested.0 = changes;
    state
}

fn three() -> Vec<RequestedChange> {
    vec![
        change("c1", "scenario:billing.partial/at-once", "Two refunds at the same time", "What if a partial refund already exists?"),
        change("c2", "spec:billing.partial", "Partial refunds", "Split this spec"),
        change("c3", "passage:Point 2: keep the ledger in sync", "Point 2: keep the ledger in sync", "Split this point in two"),
    ]
}

fn requested_action<'a>(actions: &'a [Action], extra: &str) -> Option<&'a Action> {
    actions.iter().find(|action| ActionId::parse(&action.id).is_ok_and(|id| id.verb == Verb::RequestedChange && id.extra.as_deref() == Some(extra)))
}

fn requested_blocks(node: &MapNode) -> Vec<(&str, &str, bool, Vec<&str>)> {
    node.blocks.iter().filter_map(|block| match block {
        MapBlock::Requested { label, text, orphaned, actions, .. } => Some((label.as_str(), text.as_str(), *orphaned, actions.iter().map(|action| action.label.as_str()).collect())),
        _ => None,
    }).collect()
}

// spec: task-specs-screen/requested-changes/action-on-every-node [unit]
#[test]
fn every_node_of_a_waiting_card_can_carry_a_requested_change() {
    for (state, key) in [(planned(), "task_specs:t-1"), (delivery(), "card:i-3")] {
        for (lang, label) in [(Lang::En, "Request a change"), (Lang::Es, "Pedir un cambio")] {
            let map = the_map(&with_map(&state, lang, key));
            assert!(map.nodes.len() > 10, "{}", map.nodes.len());
            for node in &map.nodes {
                let ask = requested_action(&node.actions, "ask").unwrap_or_else(|| panic!("{} has no action", node.id));
                assert_eq!((ask.label.as_str(), ask.key.as_deref()), (label, Some("c")), "{}", node.id);
            }
            assert!(requested_action(&map.actions, "ask").is_some(), "the map itself can ask, for the card's own text");
        }
    }
}

// spec: task-specs-screen/requested-changes/none-once-answered [unit]
#[test]
fn an_answered_cards_map_carries_no_requested_change() {
    let mut answered_plan = holding(planned(), three());
    match &mut answered_plan.interactions.get_mut(&"i-1".into()).unwrap().payload {
        InteractionPayload::Question { answer, .. } => *answer = Some(alondra_domain_model::Answer { attachments: vec![], option_id: "approve".into(), inputs: Default::default(), responder: "u".into(), at_revision: 9, decision: None }),
        other => panic!("the plan is a question: {other:?}"),
    }
    let mut accepted_delivery = holding(delivery(), three());
    match &mut accepted_delivery.interactions.get_mut(&"i-3".into()).unwrap().payload {
        InteractionPayload::Delivery { acceptance, .. } => *acceptance = Some(alondra_domain_model::Acceptance { user_id: "u".into(), at_revision: 1, valid: true }),
        other => panic!("the delivery is a delivery: {other:?}"),
    }
    for (state, key) in [(answered_plan, "card:i-1"), (accepted_delivery, "card:i-3")] {
        let view = with_map(&state, Lang::En, key);
        let card = render(&state, &LiveSnapshot::default(), Client::Tui, Lang::En, key, "");
        for shown in [serde_json::to_string(&view).unwrap(), serde_json::to_string(&card).unwrap()] {
            assert!(!shown.contains("Request a change"), "{key}: an answered card takes no requested change: {shown}");
        }
    }
    let mut approved = holding(planned(), three());
    approved.holds.clear();
    let (files, check) = super::spec_map_tests::proposal();
    let task = approved.tasks.get_mut(&"t-1".into()).unwrap();
    task.specs.draft = None;
    task.specs.approve(&"i-1".into(), 8, SpecLevel::Light, &files, &check);
    let map = the_map(&with_map(&approved, Lang::En, "task_specs:t-1"));
    assert!(map.nodes.iter().all(|node| requested_action(&node.actions, "ask").is_none() && requested_blocks(node).is_empty()), "the approved specs ask nothing");
    assert!(map.actions.is_empty());
}

// spec: task-specs-screen/requested-changes/shown-on-its-node [unit]
#[test]
fn a_requested_change_shows_on_its_node_and_in_the_summary() {
    let state = holding(planned(), three()[..1].to_vec());
    let map = the_map(&with_map(&state, Lang::Es, "task_specs:t-1"));
    assert!(map.summary.ends_with("1 cambio pedido sin enviar · s lo envía"), "{}", map.summary);
    let scenario = node(&map, "scenario:billing.partial/at-once");
    assert_eq!(requested_blocks(scenario), [("Tu petición", "What if a partial refund already exists?", false, vec!["Editar la petición", "Quitar la petición"])]);
    let summary = node(&map, "summary");
    let listed = summary.blocks.iter().find_map(|block| match block {
        MapBlock::Lines { label: Some(label), lines } if label == "Cambios pedidos" => Some(lines),
        _ => None,
    }).expect("the summary lists the requested changes");
    assert_eq!((listed[0].text.as_str(), listed[0].node.as_deref()), ("Two refunds at the same time", Some("scenario:billing.partial/at-once")));
    let send = requested_action(&map.actions, "send").expect("the map sends them");
    assert_eq!(send.key.as_deref(), Some("s"));
}

// spec: task-specs-screen/requested-changes/passage-of-the-text [unit]
#[test]
fn a_passage_of_the_cards_text_is_listed_under_in_the_plan() {
    let state = holding(planned(), three()[2..].to_vec());
    let map = the_map(&with_map(&state, Lang::Es, "task_specs:t-1"));
    let summary = node(&map, "summary");
    let in_the_plan = summary.blocks.iter().find_map(|block| match block {
        MapBlock::Lines { label: Some(label), lines } if label == "En el plan" => Some(lines),
        _ => None,
    }).expect("a passage is listed under «En el plan»");
    assert_eq!(in_the_plan[0].text, "Point 2: keep the ledger in sync");
    assert_eq!(in_the_plan[0].detail.as_deref(), Some("Split this point in two"));
    assert!(requested_action(&summary.actions, "ask").is_some());
    assert!(requested_blocks(summary).iter().any(|(_, text, _, actions)| *text == "Split this point in two" && actions.len() == 2), "it can be edited and removed from the summary");
}

// spec: task-specs-screen/requested-changes/send-asks-first [unit]
#[test]
fn sending_asks_first_and_names_every_change() {
    let state = holding(planned(), three());
    for (lang, title) in [(Lang::Es, "¿Enviar los 3 cambios pedidos al agente?"), (Lang::En, "Send the 3 requested changes to the agent?")] {
        let map = the_map(&with_map(&state, lang, "task_specs:t-1"));
        let send = requested_action(&map.actions, "send").expect("send");
        assert_eq!(send.confirm.as_ref().map(|confirm| confirm.title.as_str()), Some(title));
    }
}

fn card_of(state: &DomainState) -> View {
    render(state, &LiveSnapshot::default(), Client::Tui, Lang::Es, "card:i-1", "")
}

fn approve_of(view: &View) -> Action {
    view.sections.iter().flat_map(|section| section.items.iter()).find_map(|item| match item {
        Item::Card(card) => card.actions.iter().cloned().map(Action::from).find(|action| ActionId::parse(&action.id).is_ok_and(|id| id.verb == Verb::Accept)),
        _ => None,
    }).expect("an approve action")
}

// spec: task-specs-screen/requested-changes/approve-asks-first [unit]
#[test]
fn approving_with_unsent_changes_becomes_a_menu() {
    let state = holding(planned(), three());
    let approve = approve_of(&card_of(&state));
    assert_eq!(approve.presentation, Presentation::Menu);
    assert_eq!(approve.description.as_deref(), Some("Tienes 3 cambios pedidos sin enviar"));
    assert_eq!(approve.options.iter().map(|option| (option.id.as_str(), option.label.as_str())).collect::<Vec<_>>(),
        [("send", "Enviarlos en vez de aprobar"), ("drop", "Aprobar y descartarlos")]);
    let single = approve_of(&card_of(&holding(planned(), three().into_iter().take(1).collect())));
    assert_eq!(single.options.iter().map(|option| option.label.as_str()).collect::<Vec<_>>(), ["Enviarlo en vez de aprobar", "Aprobar y descartarlo"]);
    let clean = approve_of(&card_of(&planned()));
    assert_eq!(clean.presentation, Presentation::Button);
}

// spec: task-specs-screen/requested-changes/orphan-marked [unit]
#[test]
fn a_change_whose_element_is_gone_is_listed_marked_and_can_still_be_edited_and_removed() {
    let mut gone = change("c1", "scenario:billing.partial/gone", "Two refunds at the same time", "What if a partial refund already exists?");
    gone.orphaned = true;
    let state = holding(planned(), vec![gone]);
    let map = the_map(&with_map(&state, Lang::Es, "task_specs:t-1"));
    let summary = node(&map, "summary");
    let listed = summary.blocks.iter().find_map(|block| match block {
        MapBlock::Lines { label: Some(label), lines } if label == "Cambios pedidos" => Some(lines),
        _ => None,
    }).unwrap();
    assert_eq!(listed[0].text, "Two refunds at the same time");
    assert!(listed[0].detail.as_deref().unwrap().starts_with("su elemento ya no está"), "{:?}", listed[0].detail);
    assert_eq!(listed[0].node, None);
    assert!(requested_blocks(summary).iter().any(|(_, _, orphaned, actions)| *orphaned && actions.len() == 2));
    assert!(summary.blocks.iter().any(|block| matches!(block, MapBlock::Requested { about: Some(title), .. } if title == "Two refunds at the same time")), "it says what it was about");
    assert!(requested_action(&map.actions, "send").is_some(), "it can still be sent");
}

// spec: task-specs-screen/requested-changes/client-without-map-asks-too [unit]
#[test]
fn a_client_without_the_map_also_asks_before_approving() {
    let state = holding(planned(), three());
    let view = render(&state, &LiveSnapshot::default(), Client::Tui, Lang::Es, "card:i-1", "");
    let approve = approve_of(&view);
    assert_eq!(approve.presentation, Presentation::Menu);
    assert_eq!(approve.description.as_deref(), Some("Tienes 3 cambios pedidos sin enviar"));
    assert_eq!(approve.options.iter().map(|option| option.label.as_str()).collect::<Vec<_>>(), ["Enviarlos en vez de aprobar", "Aprobar y descartarlos"]);
}
