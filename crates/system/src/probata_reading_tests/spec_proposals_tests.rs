use super::*;

// spec: spec-proposals/probata-proposals/a-proposal-probata-reads [unit]
#[test]
fn a_diagram_no_rule_lists_is_part_of_a_proposal() {
    let project = Project::new();
    write(&project.root, "specs/billing/levels.mmd", "flowchart LR\n  A --> B\n");
    commit(&project.root, "Levels");
    let changes: SpecFiles = [("specs/billing/levels.mmd", "flowchart LR\n  A --> C\n"), ("specs/billing/flow.mmd", "flowchart LR\n  Order --> Refund\n")]
        .iter().map(|(path, text)| ((*path).to_owned(), Some((*text).into()))).collect();
    assert_eq!(proposal(&project.root, &changes).unwrap(), []);
}

// spec: spec-proposals/probata-proposals/a-decision-is-an-adr [unit]
#[test]
fn the_record_of_a_decision_is_one_probata_reads() {
    let project = Project::new();
    write(&project.root, "specs/billing/adr/refund-everything.md", OLD_DECISION);
    let head = commit(&project.root, "Decide on refunds");
    let decision = specs::DecisionFields {
        id: "billing/refund-in-parts".into(), title: "Refund \"what is left\"".into(), context: "Orders grew.".into(), decision: "A refund gives back what is left.".into(),
        consequences: "Partial refunds exist.".into(), confirmation: "A test refunds twice.".into(), supersedes: vec!["billing/refund-everything".into()],
    };
    let written = specs::decision_record_files(&decision, Some("specs/billing"), &Commit::of(&project.root, "HEAD").unwrap()).unwrap();
    assert_eq!(written.keys().collect::<Vec<_>>(), ["specs/billing/adr/refund-in-parts.md"]);

    assert_eq!(proposal(&project.root, &written).unwrap(), []);
    let proposed = written.iter().map(|(path, content)| (path.clone(), content.as_ref().and_then(SpecContent::text).map(str::to_owned))).collect();
    let read = map(&project.root, &ProbataMapAsk { head: head.clone(), proposed, base: head, base_over: vec![], states: false }).unwrap();

    let shown = read.views["views"].as_array().unwrap().iter()
        .find(|view| view["view"] == "decision" && view["ref"].as_str().is_some_and(|reference| reference.ends_with("refund-in-parts")))
        .unwrap_or_else(|| panic!("{}", read.views)).to_string();
    for wanted in ["Refund \\\"what is left\\\"", "\"new\"", "refund-everything", "Orders grew.", "A refund gives back what is left.", "Partial refunds exist.", "A test refunds twice."] {
        assert!(shown.contains(wanted), "it lacks «{wanted}»: {shown}");
    }
}
