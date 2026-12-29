use super::*;

// spec: probata-delivery/probata-delivery/the-card-shows-the-rules [unit]
#[test]
fn the_delivery_of_a_probata_project_shows_each_rule_with_its_test_and_what_was_judged() {
    let mut state = delivered(true);
    let reasoning = "The refund screen shows what is left";
    state.tasks.get_mut(&"t-1".into()).unwrap().validation.delivered[0].specs = vec![DeliveredSpec { id: "billing".into(), path: BILLING_PATH.into(), title: "billing".into(),
        scenarios: vec![DeliveredScenario { id: "billing/refund-what-is-left".into(), title: "Refund what is left".into(),
            steps: ["Given a paid order of 30 EUR with 18 EUR refunded", "When the rest is refunded", "Then the customer receives 12 EUR"].map(String::from).into(),
            states: vec![("check:unit".into(), "valid".into()), ("judged:review".into(), "valid".into())],
            tests: vec![alondra_domain_model::DeclaringTest { path: "tests/refund_test.rs".into(), line: 12, name: None, suites: vec![] }], judged: Some("judged".into()),
            verdicts: vec![alondra_domain_model::DeliveredVerdict { kind: alondra_domain_model::ValidationKind::Judged, verdict: alondra_domain_model::ValidationVerdict::Met, reasoning: Some(reasoning.into()), nearest_wrong: None, evidence: vec![], captures: vec![] }] }],
        source: None, base: None, parts: Default::default(), base_parts: Default::default(), decisions: Default::default() }];
    for lang in [Lang::En, Lang::Es] {
        let card = render(&state, &LiveSnapshot::default(), Client::Tui, lang, "card:i-3", "");
        let opened = card.sections.iter().filter(|section| section.id == "specs").flat_map(|section| &section.items)
            .find_map(|item| match item { Item::Facts(facts) => facts.items.iter().find(|fact| fact.label == "billing"), _ => None });
        let Some(Link::View { key }) = opened.and_then(|fact| fact.link.clone()) else { panic!("the section Specs opens billing: {card:?}") };
        let specs = shown(&render(&state, &LiveSnapshot::default(), Client::Tui, lang, &key, ""), "spec");
        for wanted in ["Refund what is left", "a paid order of 30 EUR with 18 EUR refunded", "the rest is refunded", "the customer receives 12 EUR", "tests/refund_test.rs", reasoning] {
            assert!(specs.contains(wanted), "{lang:?} lacks «{wanted}»: {specs}");
        }
    }
}
