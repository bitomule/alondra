use super::*;

// spec: delivery-coverage/delivery-evidence/unreadable-delivery [unit]
#[test]
fn the_card_of_a_delivery_whose_evidence_could_not_be_kept_says_it_is_not_available() {
    let mut state = delivered(true);
    let validation = &mut state.tasks.get_mut(&"t-1".into()).unwrap().validation;
    validation.delivered.clear();
    validation.push_round(serde_json::from_value(serde_json::json!({
        "number": 1, "head": "0123456789abcdef0123456789abcdef01234567", "implemented": "0123456789abcdef0123456789abcdef01234567", "items": [], "state": "blocked",
    })).expect("a round as stored"));
    for (lang, said) in [(Lang::En, "Evidence not available: Alondra did not keep what this delivery showed of its specs."), (Lang::Es, "Evidencia no disponible: Alondra no guardó lo que esta entrega mostraba de sus specs.")] {
        assert_eq!(shown(&render(&state, &LiveSnapshot::default(), Client::Tui, lang, "card:i-3", ""), "specs"), said, "{lang:?}");
    }
}
