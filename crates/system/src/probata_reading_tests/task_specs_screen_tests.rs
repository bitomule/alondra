use super::*;

// spec: task-specs-screen/diagrams/linked-components
// spec: task-specs-screen/diagrams/machine-states
#[test]
fn a_map_keeps_the_state_machines_their_events_and_the_components_linked_to_a_touched_one() {
    let project = Project::new();
    let other = |title: &str| format!("Feature: {title}\n\n  @unit\n  Scenario: Keep {title}\n    When it is asked\n    Then it answers\n");
    for (path, text) in [
        ("specs/billing/billing.toml", "depends = [\"ledger\"]\n\n[machine.Order]\nverify = [\"unit\"]\nstates = [\"placed*\", \"paid!\"]\ntransitions = [{ event = \"pay\", from = \"placed\", to = \"paid\" }]\n".to_owned()),
        ("specs/ledger/ledger.feature", other("Ledger")),
        ("specs/shipping/shipping.feature", other("Shipping")), ("specs/shipping/shipping.toml", "depends = [\"billing\"]\n".to_owned()),
        ("specs/search/search.feature", other("Search")),
    ] {
        write(&project.root, path, &text);
    }
    let base = commit(&project.root, "Add the components");
    write(&project.root, "specs/billing/billing.feature", &BILLING.replace("receives 10 EUR", "receives 9 EUR"));
    let head = commit(&project.root, "Change a refund");
    let ask = |states| ProbataMapAsk { head: head.clone(), base: base.clone(), states, ..Default::default() };
    let read = map(&project.root, &ask(true)).unwrap();
    let machine = read.views["views"].as_array().unwrap().iter().find(|view| view["view"] == "state-machine").unwrap_or_else(|| panic!("{}", read.views));
    assert_eq!((&machine["ref"], &machine["edges"][0]["change"]), (&json!("billing/Order"), &json!("unchanged")));
    assert_eq!(read.events.iter().map(|event| (&event["ref"], event["state"].is_string())).collect::<Vec<_>>(), [(&json!("billing/Order/pay"), true)]);
    assert_eq!(read.links.iter().map(|component| &component["id"]).collect::<Vec<_>>(), [&json!("ledger"), &json!("shipping")]);
    assert!(map(&project.root, &ask(false)).unwrap().events.is_empty());
}

// spec: task-specs-screen/diagrams/impact
// spec: task-specs-screen/diagrams/impact-unread
#[test]
fn a_map_keeps_what_the_change_opens_again_and_says_when_it_could_not_be_read() {
    let project = Project::new();
    write(&project.root, "specs/probata.toml", JUDGED);
    write(&project.root, "specs/billing/parts.feature", PARTS);
    write(&project.root, "tests/parts_test.rs", concat!("// ", "spec: billing/parts/part\nfn part() {}\n"));
    write(&project.root, "specs/shipping/shipping.feature", "Feature: Shipping\n\n  @unit\n  Scenario: Label carries address\n    When a parcel leaves\n    Then its label carries the address\n");
    write(&project.root, "tests/label_test.rs", concat!("// ", "spec: shipping/label-carries-address\nfn labels() {}\n"));
    let base = commit(&project.root, "Refunds in parts");
    let changed = PARTS.replace("10 EUR", "9 EUR");
    let proposed = vec![("specs/billing/parts.feature".to_owned(), Some(changed.clone()))];
    let plan = ProbataMapAsk { head: base.clone(), proposed, base: base.clone(), ..Default::default() };
    let judgment = |reference: &str, title: &str, asked| ReopenedJudgment { reference: reference.into(), title: title.into(), asked };
    let by = |method: &str, by_person| ReopenedCheck::Method { method: method.into(), by_person, on: None };
    let opened = Some(ProbataImpact::Reopens {
        tests: vec!["tests/parts_test.rs".into(), "tests/refund_test.rs".into()],
        judgments: vec![
            judgment("billing/parts", "Refunds in parts", ReopenedCheck::Composition),
            judgment("billing/parts/part", "Part of an order", by("agent", false)),
            judgment("billing/parts/sheet", "The refund sheet", by("capture", true)),
        ],
    });
    assert_eq!(map(&project.root, &plan).unwrap().impact, opened);
    let same = ProbataMapAsk { head: base.clone(), base: base.clone(), ..Default::default() };
    assert_eq!(map(&project.root, &same).unwrap().impact, Some(ProbataImpact::Reopens { tests: vec![], judgments: vec![] }));

    write(&project.root, "src/orphan.rs", concat!("// ", "implements: gone\n"));
    assert_eq!(map(&project.root, &plan).unwrap().impact, Some(ProbataImpact::Unread));
    std::fs::remove_file(project.root.join("src/orphan.rs")).unwrap();

    write(&project.root, "specs/billing/parts.feature", &changed);
    let head = commit(&project.root, "Refund less");
    assert_eq!(map(&project.root, &ProbataMapAsk { head, base, states: true, ..Default::default() }).unwrap().impact, opened);
}

// spec: task-specs-screen/diagrams/removed-machine
#[test]
fn a_map_keeps_a_removed_state_machine_whole() {
    let project = Project::new();
    write(&project.root, "specs/billing/billing.toml", "[machine.Order]\nverify = [\"unit\"]\nstates = [\"placed*\", \"paid!\"]\ntransitions = [{ event = \"pay\", from = \"placed\", to = \"paid\" }]\n");
    let base = commit(&project.root, "Add the machine");
    let proposed = vec![("specs/billing/billing.toml".to_owned(), None)];
    let read = map(&project.root, &ProbataMapAsk { head: base.clone(), proposed, base, ..Default::default() }).unwrap();
    let machine = read.views["views"].as_array().unwrap().iter().find(|view| view["view"] == "state-machine").unwrap_or_else(|| panic!("{}", read.views));
    assert_eq!((&machine["change"], machine["states"].as_array().map(Vec::len), &machine["edges"][0]["change"]), (&json!("removed"), Some(2), &json!("removed")));
}
