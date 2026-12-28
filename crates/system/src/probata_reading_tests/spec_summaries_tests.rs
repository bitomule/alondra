use super::*;

// spec: spec-summaries/spec-view/marked-views [unit]
// spec: spec-summaries/spec-view/problems [unit]
#[test]
fn the_views_of_a_draft_come_marked_against_the_commit_and_name_its_errors() {
    let project = Project::new();
    let rev = project.head();
    let views_of = |text: &str| views(&project.root, &rev, &[("specs/billing/billing.feature".to_owned(), Some(text.to_owned()))], Some("billing")).unwrap();
    let files = tree(&project.dir);

    let answer = views_of(&BILLING.replace("receives 10 EUR", "receives 9 EUR"));
    assert_eq!(answer["problems"], serde_json::json!([]), "{answer}");
    let refund = answer["views"].as_array().unwrap().iter()
        .find(|view| view["ref"].as_str().is_some_and(|reference| reference.ends_with("refund-what-is-left")))
        .unwrap_or_else(|| panic!("{answer}"));
    assert_eq!(refund["change"], "changed", "{refund}");
    assert!(refund["was"].to_string().contains("receives 10 EUR"), "{refund}");
    assert!(!answer.to_string().contains(&project.root.display().to_string()), "files are named from the worktree: {answer}");

    let broken = views_of(&BILLING.replace("    Then the customer receives 10 EUR\n", ""));
    assert_eq!(broken["views"], serde_json::json!([]), "{broken}");
    assert!(broken["problems"].as_array().unwrap().iter().any(|problem| problem["file"] == "specs/billing/billing.feature" && problem["line"].as_u64() > Some(0)), "{broken}");
    assert_eq!(tree(&project.dir), files);
}

// spec: spec-summaries/spec-view/problems [unit]
#[test]
fn a_narrowed_view_of_a_refused_draft_names_its_problems() {
    let project = Project::new();
    let returns = "Feature: Returns\n\n  @unit\n  Scenario: Return a parcel\n    Rests on: billing/refund-what-is-left\n    When a parcel comes back\n    Then its order is refunded\n";
    let draft = [
        ("specs/returns/returns.feature".to_owned(), Some(returns.to_owned())),
        ("specs/returns/flow.mmd".to_owned(), Some("flowchart LR\n  Parcel --> Refund\n".to_owned())),
    ];
    for only in ["returns", "billing"] {
        let answer = views(&project.root, &project.head(), &draft, Some(only)).unwrap();
        let codes: Vec<&str> = answer["problems"].as_array().unwrap().iter().filter_map(|problem| problem["code"].as_str()).collect();
        assert_eq!(codes, ["P096", "P091"], "{answer}");
    }
}
