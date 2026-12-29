use super::*;

// spec: task-specs-screen/edits-on-the-map/preview [unit]
#[test]
fn the_preview_of_an_edit_is_compared_with_the_specs_as_the_plan_left_them() {
    const RECEIPTS: &str = "specs/billing/receipts.feature";
    let repo = Repo::new(project());
    let mut s = authoring();
    proposing(&repo, &mut s, "a", &[(BILLING, REFUNDS)], false).unwrap();
    let edit = SpecFiles::from([(RECEIPTS.to_owned(), Some("Feature: Receipts\n".into()))]);

    let check = spec_checks::preview_check_with(&repo, &NoImages, &s, &TASK.into(), &edit).unwrap();

    let views = check.probata.expect("a map of the edit").views;
    assert_eq!(views["base_over"], serde_json::json!([BILLING]), "what the plan already changed is on the compared side: {views}");
    assert_eq!(views["proposed"], serde_json::json!([BILLING, RECEIPTS]), "{views}");
}
