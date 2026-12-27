// implements: spec-summaries/captures
//! The plan, the specs, the plan without specs and the result the captures of the three apps show,
//! all of an invented Spanish shop: `tools/card_gallery.py --gallery visual-summaries` joins them.
use super::probata_map_tests::proposal;
use super::spec_map_tests::planned_with;
use super::spec_summary_tests::resulting;
use super::*;
use alondra_domain_model::spec_summary::SpecSummary;
use alondra_domain_model::{CardKind, CardSpec, ContentKind, ProbataMap};
use alondra_view_model::ClientCapabilities;
use serde_json::{Value, json};

const REFUND_FLOW: &str = "flowchart TD\n  pide[Pide devolver 10 €] --> queda{¿Queda bastante?}\n  queda -->|Sí| paga[Devuelve 10 €]\n  queda -->|No| avisa[Dice cuánto queda]";

fn refunds_summary() -> SpecSummary {
    serde_json::from_value(json!({
        "headline": "Se puede devolver una parte de un pedido",
        "why": "Hoy hay que devolver el pedido entero y volver a cobrar el resto", "language": "es",
        "blocks": [
            { "kind": "before_after", "rows": [
                { "case": "Devolver 10 € de 30 €", "before": "No se puede", "after": "Devuelve 10 €" },
                { "case": "Pedir más de lo que queda", "before": "No se puede", "after": "Dice cuánto queda" }] },
            { "kind": "mermaid", "mermaid": REFUND_FLOW }],
    })).unwrap()
}

fn rule(reference: &str, title: &str, parent: Option<&str>, change: &str) -> Value {
    json!({ "view": "rule", "ref": reference, "id": reference.rsplit('/').next(), "component": "devoluciones", "title": title, "parent": parent,
        "rests_on": [], "background": [], "given": [], "examples": null, "properties": {}, "change": change })
}

fn refunds_map() -> ProbataMap {
    let parts = "devoluciones/parciales";
    let views = json!({
        "schema": "probata.views/0",
        "components": [{ "id": "devoluciones", "depends": [], "change": "changed" }],
        "views": [
            rule(parts, "Devolver una parte", None, "new"),
            rule("devoluciones/parciales/una-parte", "Una parte del pedido", Some(parts), "new"),
            rule("devoluciones/parciales/de-mas", "Más de lo que queda", Some(parts), "new"),
        ],
        "against": { "counts": { "rules": { "new": 3, "changed": 0, "moved": 0, "renamed": 0, "removed": 0, "unchanged": 0 }, "decisions": { "new": 0, "changed": 0, "removed": 0 } } },
    });
    ProbataMap { views, graph: vec![], assets: vec![], files: vec![], commit: None, rest: vec![] }
}

fn plan(title: &str, body: &str, mut state: DomainState) -> DomainState {
    state.tasks.get_mut(&"t-1".into()).unwrap().title = title.into();
    state.interactions.retain(|id, _| id.0 == "i-1");
    state.interactions.get_mut(&"i-1".into()).unwrap().card = CardSpec::derived(CardKind::Review, title).content(ContentKind::Plan, body);
    state
}

fn plan_with_specs() -> DomainState {
    let mut state = plan("Devolver una parte de un pedido", "## Puntos\n\n- [ ] Devolver una parte del pedido\n- [ ] Decir cuánto queda cuando se pide de más", planned_with(proposal(Some(refunds_map()))));
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.draft.as_mut().unwrap().summary = Some(refunds_summary());
    state
}

fn plan_without_specs() -> DomainState {
    let mut state = fixture();
    super::tests::hold_plan(&mut state);
    plan("Avisar cuando un pedido sale del almacén", "Quien compra recibirá un correo en cuanto su pedido salga del almacén.\n\nHoy solo se entera si entra a mirarlo, y soporte responde esa pregunta a mano.\n\n```mermaid\nflowchart TD\n  sale[El pedido sale] --> correo{¿Tiene correo?}\n  correo -->|Sí| avisa[Recibe el aviso]\n  correo -->|No| web[Lo ve en la web]\n```\n\n## Puntos\n\n- [ ] Enviar el correo cuando sale el pedido\n- [ ] Mostrar la fecha de salida en la web", state)
}

fn result() -> DomainState {
    let mut state = resulting(fixture(), Some(refunds_summary()));
    state.interactions.retain(|id, _| id.0 == "i-3");
    state.tasks.get_mut(&"t-1".into()).unwrap().title = "Devoluciones parciales".into();
    let delivery = state.interactions.get_mut(&"i-3".into()).unwrap();
    delivery.card.title = Some("Devolver una parte de un pedido".into());
    delivery.card.content.as_mut().unwrap().body = "## Lo que se ha hecho\n\n- El recibo dice cuánto se devolvió y cuánto queda.\n- Dos devoluciones a la vez nunca pagan de más.".into();
    state
}

fn screens(client: Client) -> Value {
    [("plan con specs", plan_with_specs(), "card:i-1"), ("specs del plan", plan_with_specs(), "task_specs:t-1"), ("plan sin specs", plan_without_specs(), "card:i-1"), ("resultado", result(), "card:i-3")]
        .into_iter().map(|(name, state, key)| {
            let mut view = render(&state, &LiveSnapshot::default(), client, Lang::Es, key, "2026-10-15T10:00:00Z");
            ClientCapabilities::parse("probata_map").unwrap().adapt_view(&mut view, Lang::Es);
            json!({ "name": name, "view": view })
        }).collect()
}

/// `ALONDRA_GOLDEN_OUT=<dir>` writes there the three files instead of comparing them.
#[test]
fn the_captured_plan_specs_and_result_match_their_goldens() {
    for (client, name, stored) in [
        (Client::Ios, "ios", include_str!("../../../fixtures/views/card-catalog/visual-summaries-ios.json")),
        (Client::Mac, "mac", include_str!("../../../fixtures/views/card-catalog/visual-summaries-mac.json")),
        (Client::Tui, "tui", include_str!("../../../fixtures/views/card-catalog/visual-summaries-tui.json")),
    ] {
        let shown = screens(client);
        if let Ok(dir) = std::env::var("ALONDRA_GOLDEN_OUT") {
            std::fs::write(std::path::Path::new(&dir).join(format!("visual-summaries-{name}.json")), format!("{}\n", serde_json::to_string_pretty(&shown).unwrap())).unwrap();
        } else {
            assert_eq!(shown, serde_json::from_str::<Value>(stored).unwrap(), "{name}");
        }
    }
}
