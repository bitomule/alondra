use crate::{Client, ClientCapabilities, Item, Lang, Link, LiveSnapshot, LocalLink, RenderContext, Transport, View};
use alondra_domain_model::{DomainState, ReadSnapshot};
use std::sync::Arc;

#[test]
fn modern_model_forms_use_an_action_kind_a_legacy_daemon_cannot_misinterpret() {
    let domain = Arc::new(DomainState::new("epoch"));
    let snapshot = ReadSnapshot::build(domain.clone());
    let live = LiveSnapshot::default();
    let mut legacy = crate::build("new_request", RenderContext { domain: &domain, index: snapshot.index(), live: &live,
        client: Client::Ios, lang: Lang::En, transport: Transport::Loopback, cursor: "", rendered_at: "" }).unwrap();
    let mut modern = legacy.clone();
    ClientCapabilities::default().adapt_view(&mut legacy, Lang::En);
    ClientCapabilities::parse("model_selection").unwrap().adapt_view(&mut modern, Lang::En);
    let submit = |view: &View| view.sections.iter().flat_map(|section| &section.items).find_map(|item| match item { Item::Form(form) => Some(form.submit.id.clone()), _ => None }).unwrap();
    assert!(submit(&legacy).starts_with("new_request:"));
    assert!(submit(&modern).starts_with("new_request_selection:"));
    let fields = |view: &View| view.sections.iter().flat_map(|section| &section.items).find_map(|item| match item { Item::Form(form) => Some(form.fields.iter().map(|field| field.id.clone()).collect::<Vec<_>>()), _ => None }).unwrap();
    assert!(!fields(&legacy).iter().any(|id| id == "model"));
    assert!(fields(&modern).iter().any(|id| id == "model"));
}

#[test]
fn an_old_client_keeps_a_meaningful_disabled_account_action_instead_of_running_claude() {
    let read = ReadSnapshot::build(Arc::new(DomainState::new("epoch")));
    let live = LiveSnapshot::default();
    let mut view = crate::build("accounts", RenderContext {
        domain: read.state(), index: read.index(), live: &live, client: Client::Tui,
        lang: Lang::En, transport: Transport::Loopback, cursor: "", rendered_at: "",
    }).unwrap();
    let row = view.sections.iter_mut().flat_map(|section| &mut section.items).find_map(|item| match item {
        Item::Row(row) if !row.actions.is_empty() => Some(row), _ => None,
    }).unwrap();
    let action = &mut row.actions[0];
    action.link = Some(Link::Local { local: LocalLink::AccountAdd {
        command: "alondra accounts add --provider codex".into(), provider: Some("codex".into()),
        argv: Some(vec!["accounts".into(), "add".into(), "--provider".into(), "codex".into()]),
    } });
    let label = action.label.clone();
    let mut modern = view.clone();
    ClientCapabilities::parse("provider_accounts").unwrap().adapt_view(&mut modern, Lang::En);
    ClientCapabilities::default().adapt_view(&mut view, Lang::En);
    let action = view.sections.iter().flat_map(|section| &section.items).find_map(|item| match item {
        Item::Row(row) => row.actions.iter().find(|action| action.label == label), _ => None,
    }).unwrap();
    assert!(!action.enabled);
    assert!(action.link.is_none());
    assert!(action.disabled_reason.as_deref().unwrap().contains("Update Alondra"));
    assert_ne!(view.version, modern.version);
}


#[test]
fn an_old_client_is_not_offered_the_account_actions_of_a_provider_it_does_not_know() {
    let read = ReadSnapshot::build(Arc::new(DomainState::new("epoch")));
    let live = LiveSnapshot::default();
    let mut view = crate::build("accounts", RenderContext {
        domain: read.state(), index: read.index(), live: &live, client: Client::Tui,
        lang: Lang::En, transport: Transport::Loopback, cursor: "", rendered_at: "",
    }).unwrap();
    let action = view.sections.iter_mut().flat_map(|section| &mut section.items).find_map(|item| match item {
        Item::Row(row) if !row.actions.is_empty() => Some(&mut row.actions[0]), _ => None,
    }).unwrap();
    let label = action.label.clone();
    action.enabled = true;
    action.id = crate::action_id::ActionId::new(crate::action_id::Verb::AccountEnable, "work", 1, Some("antigravity".into())).unwrap().to_string();
    let mut modern = view.clone();
    ClientCapabilities::parse("provider_accounts").unwrap().adapt_view(&mut modern, Lang::En);
    ClientCapabilities::default().adapt_view(&mut view, Lang::En);
    let find = |view: &View| view.sections.iter().flat_map(|section| &section.items).find_map(|item| match item {
        Item::Row(row) => row.actions.iter().find(|action| action.label == label).cloned(), _ => None,
    }).unwrap();
    assert!(!find(&view).enabled);
    assert!(find(&view).disabled_reason.as_deref().unwrap().contains("Update Alondra"));
    assert!(find(&modern).enabled);
}

#[test]
fn a_client_announces_the_map_of_specs_and_the_daemon_only_sends_it_to_that_client() {
    assert!(ClientCapabilities::SUPPORTED.contains(&"spec_map"));
    assert!(ClientCapabilities::parse("spec_map").unwrap().contains("spec_map"));
    assert!(!ClientCapabilities::default().contains("spec_map"));
    assert_eq!(ClientCapabilities::parse("spec_map,future").unwrap().query(), "spec_map");
}

const PROTOCOL_BOUNDARY: &str = include_str!("../../../specs/view-protocol/boundary.toml");
const PROTOCOL_OWNED: [(&str, &str); 4] = [
    ("crates/view-model/src/components.rs", include_str!("../../view-model/src/components.rs")),
    ("crates/view-model/src/lib.rs", include_str!("../../view-model/src/lib.rs")),
    ("crates/view-model/src/capabilities.rs", include_str!("../../view-model/src/capabilities.rs")),
    ("crates/views/src/lib.rs", include_str!("lib.rs")),
];

fn protocol_boundary() -> toml::Table {
    PROTOCOL_BOUNDARY.parse().expect("the boundary of view-protocol reads")
}

fn protocol_list(key: &str) -> Vec<String> {
    protocol_boundary()[key].as_array().unwrap().iter().map(|value| value.as_str().unwrap().to_owned()).collect()
}

// spec: view-protocol/boundary/reaches-nothing-outside [unit]
#[test]
fn the_protocol_never_reaches_the_disk_the_network_a_program_or_a_thread() {
    let owned: Vec<String> = PROTOCOL_OWNED.iter().map(|(path, _)| (*path).to_owned()).collect();
    assert_eq!(owned, protocol_list("owns"), "every file the component owns is searched");
    for (path, source) in PROTOCOL_OWNED {
        for reached in ["std::fs", "std::process", "std::net", "std::thread"] {
            assert!(!source.contains(reached), "{path} uses {reached}");
        }
    }
}

// spec: view-protocol/boundary/depends-on-no-component [unit]
#[test]
fn the_protocol_depends_on_no_other_component() {
    assert!(protocol_list("depends_on").is_empty());
}
