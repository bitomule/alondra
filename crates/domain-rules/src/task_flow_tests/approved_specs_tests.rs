use super::*;

// spec: approved-specs/approved-reference-sections/other-lines-from-main [unit]
#[test]
fn the_base_branch_adding_an_input_does_not_refuse_the_boundary_with_the_approved_owned_file() {
    let before = billing_boundary(&["crates/billing/src/invoices.rs"], &["docs/invoices.md"]);
    let approved = billing_boundary(&["crates/billing/src/invoices.rs", REFUNDS_FILE], &["docs/invoices.md"]);
    let s = file_approved(BILLING_BOUNDARY, Some(&approved), Some(&before));
    let base = billing_boundary(&["crates/billing/src/invoices.rs"], &["docs/invoices.md", "docs/billing.md"]);
    let head = billing_boundary(&["crates/billing/src/invoices.rs", REFUNDS_FILE], &["docs/invoices.md", "docs/billing.md"]);
    assert_eq!(delivered_file(&s, BILLING_BOUNDARY, Some(&head), Some(&base)), None);
    assert!(s.tasks.get(&TaskId::from("t")).unwrap().specs.requested().is_none(), "no change of specs is asked");
}

// spec: approved-specs/approved-reference-sections/bringing-main-in-twice [unit]
#[test]
fn bringing_the_base_branch_in_twice_asks_for_no_new_approval() {
    let before = billing_boundary(&["crates/billing/src/invoices.rs"], &["docs/invoices.md"]);
    let approved = billing_boundary(&["crates/billing/src/invoices.rs", REFUNDS_FILE], &["docs/invoices.md"]);
    let s = file_approved(BILLING_BOUNDARY, Some(&approved), Some(&before));
    let first = billing_boundary(&["crates/billing/src/invoices.rs"], &["docs/invoices.md", "docs/billing.md"]);
    let merged_once = billing_boundary(&["crates/billing/src/invoices.rs", REFUNDS_FILE], &["docs/invoices.md", "docs/billing.md"]);
    assert_eq!(delivered_file(&s, BILLING_BOUNDARY, Some(&merged_once), Some(&first)), None);
    let second = billing_boundary(&["crates/billing/src/invoices.rs"], &["docs/invoices.md", "docs/billing.md", "docs/credits.md"]);
    let merged_twice = billing_boundary(&["crates/billing/src/invoices.rs", REFUNDS_FILE], &["docs/invoices.md", "docs/billing.md", "docs/credits.md"]);
    assert_eq!(delivered_file(&s, BILLING_BOUNDARY, Some(&merged_twice), Some(&second)), None);
    assert!(s.tasks.get(&TaskId::from("t")).unwrap().specs.requested().is_none(), "no change of specs is asked");
}

// spec: approved-specs/approved-reference-sections/approved-change-already-on-main [unit]
#[test]
fn the_base_branch_already_holding_the_approved_boundary_does_not_refuse_the_delivery() {
    let before = billing_boundary(&["crates/billing/src/invoices.rs"], &["docs/invoices.md"]);
    let approved = billing_boundary(&["crates/billing/src/invoices.rs", REFUNDS_FILE], &["docs/invoices.md"]);
    let s = file_approved(BILLING_BOUNDARY, Some(&approved), Some(&before));
    assert_eq!(delivered_file(&s, BILLING_BOUNDARY, Some(&approved), Some(&approved)), None);
}

// spec: approved-specs/approved-reference-sections/same-lines-changed-on-main [unit]
#[test]
fn the_base_branch_changing_the_approved_boundary_line_is_refused_naming_it() {
    let before = billing_boundary(&[REFUNDS_FILE], &["docs/invoices.md"]);
    let approved = billing_boundary(&["crates/billing/src/refunds/mod.rs"], &["docs/invoices.md"]);
    let s = file_approved(BILLING_BOUNDARY, Some(&approved), Some(&before));
    let base = billing_boundary(&["crates/billing/src/refund.rs"], &["docs/invoices.md"]);
    refused_naming(BILLING_BOUNDARY, delivered_file(&s, BILLING_BOUNDARY, Some(&approved), Some(&base)),
        &["crates/billing/src/refund.rs", "crates/billing/src/refunds/mod.rs", BASE_CHANGED, "a change of specs approves them again"]);
}

// spec: approved-specs/approved-reference-sections/unapproved-change-by-the-task [unit]
#[test]
fn a_line_the_task_added_to_an_approved_boundary_without_approval_is_named() {
    let before = billing_boundary(&["crates/billing/src/invoices.rs"], &["docs/invoices.md"]);
    let approved = billing_boundary(&["crates/billing/src/invoices.rs", REFUNDS_FILE], &["docs/invoices.md"]);
    let s = file_approved(BILLING_BOUNDARY, Some(&approved), Some(&before));
    let head = billing_boundary(&["crates/billing/src/invoices.rs", REFUNDS_FILE, "crates/billing/src/credits.rs"], &["docs/invoices.md"]);
    refused_naming(BILLING_BOUNDARY, delivered_file(&s, BILLING_BOUNDARY, Some(&head), Some(&before)), &["crates/billing/src/credits.rs"]);
}

// spec: approved-specs/approved-reference-sections/removed-file-changed-on-main [unit]
#[test]
fn the_base_branch_changing_a_file_the_task_removes_is_refused_naming_it() {
    let credits = feature("billing.credits", "Credits", 1);
    let s = file_approved(CREDITS_FEATURE, None, Some(&credits));
    let changed = feature("billing.credits", "Credits and more", 1);
    refused_naming(CREDITS_FEATURE, delivered_file(&s, CREDITS_FEATURE, None, Some(&changed)), &[BASE_CHANGED]);
    assert_eq!(delivered_file(&s, CREDITS_FEATURE, None, Some(&credits)), None);
}

// spec: approved-specs/approved-reference-sections/removed-file-already-gone-on-main [unit]
#[test]
fn the_base_branch_already_without_the_file_the_task_removes_does_not_refuse_the_delivery() {
    let s = file_approved(CREDITS_FEATURE, None, Some(&feature("billing.credits", "Credits", 1)));
    assert_eq!(delivered_file(&s, CREDITS_FEATURE, None, None), None);
}

// spec: approved-specs/approved-reference-sections/other-section-from-main [unit]
#[test]
fn the_base_branch_changing_another_section_and_the_title_does_not_refuse_the_approved_page() {
    let s = page_approved(&page("Billing", NEW_OVERVIEW), &page("Billing", BEFORE));
    let base = page("Billing page", &[("billing.refunds-overview", "Old."), ("billing.invoices", "Invoices changed on main."), ("billing.credits", "Credits.")]);
    let head = page("Billing page", &[("billing.refunds-overview", "New."), ("billing.invoices", "Invoices changed on main."), ("billing.credits", "Credits.")]);
    assert_eq!(delivered_tree(&s, repository(&head), repository(&base)), None);
}

// spec: approved-specs/approved-reference-sections/other-section-from-main [unit]
#[test]
fn a_task_stacked_on_the_one_that_approved_a_section_is_compared_by_its_lines_too() {
    let mut s = page_approved(&page("Billing", NEW_OVERVIEW), &page("Billing", BEFORE));
    task(&mut s, "upper", None);
    s.tasks.get_mut(&TaskId::from("upper")).unwrap().stack = Some(StackDependency { upstream_task: "t".into(), presentation_id: "result-t".into(), pr_id: PR.into(), head: HEAD.into() });
    let base = page("Billing page", BEFORE);
    let head = page("Billing page", NEW_OVERVIEW);
    let tree = alondra_domain_model::DeliveredTree { head: Box::new(repository(&head)), base: Box::new(repository(&base)), pull_request: None };
    assert_eq!(s.specs_delivery_refusal(&the(&s, "upper"), [Ok(tree)], &|_, _| true), None);
}

// spec: approved-specs/approved-reference-sections/approved-section-not-as-approved [unit]
#[test]
fn a_section_the_task_changed_that_is_not_as_approved_is_named_with_its_page_and_line() {
    let before = page("Billing", BEFORE);
    let s = page_approved(&page("Billing", NEW_OVERVIEW), &before);
    let head = page("Billing", &[("billing.refunds-overview", "New.\nOne more line."), ("billing.invoices", "Invoices."), ("billing.credits", "Credits.")]);
    refused_naming(PAGE, delivered_tree(&s, repository(&head), repository(&before)), &["One more line."]);
}

// spec: approved-specs/approved-reference-sections/unapproved-change-elsewhere-on-the-page [unit]
#[test]
fn a_section_the_task_changed_without_proposing_it_is_named_with_its_page_and_line() {
    let before = page("Billing", BEFORE);
    let s = page_approved(&page("Billing", NEW_OVERVIEW), &before);
    let head = page("Billing", &[("billing.refunds-overview", "New."), ("billing.invoices", "Sneaked in."), ("billing.credits", "Credits.")]);
    refused_naming(PAGE, delivered_tree(&s, repository(&head), repository(&before)), &["Sneaked in."]);
}

// spec: approved-specs/approved-reference-sections/removed-and-added-sections [unit]
#[test]
fn sections_the_task_removed_or_added_are_held_as_approved_whatever_the_base_branch_changed_elsewhere() {
    let approved = page("Billing", &[("billing.refunds-overview", "Old."), ("billing.invoices", "Invoices."), ("billing.disputes", "Disputes.")]);
    let s = page_approved(&approved, &page("Billing", BEFORE));
    let base = page("Billing", &[("billing.refunds-overview", "Old."), ("billing.invoices", "Invoices changed on main."), ("billing.credits", "Credits.")]);
    let delivery = |sections: &[(&str, &str)]| delivered_tree(&s, repository(&page("Billing", sections)), repository(&base));
    let (overview, invoices) = (("billing.refunds-overview", "Old."), ("billing.invoices", "Invoices changed on main."));
    let (credits, disputes) = (("billing.credits", "Credits."), ("billing.disputes", "Disputes."));
    assert_eq!(delivery(&[overview, invoices, disputes]), None);
    refused_naming(PAGE, delivery(&[overview, invoices, credits, disputes]), &["Credits."]);
    refused_naming(PAGE, delivery(&[overview, invoices, credits]), &["Disputes."]);
}

// spec: approved-specs/approved-reference-sections/same-section-already-as-approved-on-main [unit]
#[test]
fn the_base_branch_already_holding_the_approved_section_does_not_refuse_the_delivery() {
    let approved = page("Billing", NEW_OVERVIEW);
    let s = page_approved(&approved, &page("Billing", BEFORE));
    assert_eq!(delivered_tree(&s, repository(&approved), repository(&approved)), None);
    refused_naming(PAGE, delivered_tree(&s, repository(&page("Billing", BEFORE)), repository(&approved)), &["Old."]);
}

// spec: approved-specs/approved-reference-sections/removed-section-already-gone-on-main [unit]
#[test]
fn the_base_branch_no_longer_holding_a_section_the_task_removed_does_not_refuse_the_delivery() {
    let without_credits = page("Billing", &BEFORE[..2]);
    let s = page_approved(&without_credits, &page("Billing", BEFORE));
    assert_eq!(delivered_tree(&s, repository(&without_credits), repository(&without_credits)), None);
    refused_naming(PAGE, delivered_tree(&s, repository(&page("Billing", BEFORE)), repository(&without_credits)), &["Credits."]);
}

// spec: approved-specs/approved-reference-sections/same-section-changed-on-main [unit]
#[test]
fn the_base_branch_changing_the_approved_section_is_refused_asking_for_an_amendment() {
    let approved = page("Billing", NEW_OVERVIEW);
    let s = page_approved(&approved, &page("Billing", BEFORE));
    let base = page("Billing", &[("billing.refunds-overview", "Changed on main."), ("billing.invoices", "Invoices."), ("billing.credits", "Credits.")]);
    refused_naming(PAGE, delivered_tree(&s, repository(&approved), repository(&base)),
        &["New.", "Changed on main.", BASE_CHANGED, "a change of specs approves them again"]);
}

// spec: approved-specs/approved-reference-sections/same-lines-changed-on-main [unit]
#[test]
fn a_change_of_specs_approves_again_the_lines_the_base_branch_changed() {
    let mut s = page_approved(&page("Billing", NEW_OVERVIEW), &page("Billing", BEFORE));
    let base = page("Billing", &[("billing.refunds-overview", "Changed on main."), ("billing.invoices", "Invoices changed on main."), ("billing.credits", "Credits.")]);
    let merged = page("Billing", &[("billing.refunds-overview", "Both."), ("billing.invoices", "Invoices changed on main."), ("billing.credits", "Credits.")]);
    page_approved_again(&mut s, "a1", &merged, &base);
    assert_eq!(delivered_tree(&s, repository(&merged), repository(&base)), None);
    let later = page("Billing", &[("billing.refunds-overview", "Changed on main."), ("billing.invoices", "Invoices changed again."), ("billing.credits", "Credits.")]);
    let head = page("Billing", &[("billing.refunds-overview", "Both."), ("billing.invoices", "Invoices changed again."), ("billing.credits", "Credits.")]);
    assert_eq!(delivered_tree(&s, repository(&head), repository(&later)), None, "what the base branch holds now is not the task's");
}

// spec: approved-specs/approved-reference-sections/unapproved-change-elsewhere-on-the-page [unit]
#[test]
fn a_change_of_specs_keeps_what_earlier_approvals_changed() {
    let first = page("Billing", &[("billing.refunds-overview", "New."), ("billing.invoices", "Invoices."), ("billing.disputes", "Disputes.")]);
    let mut s = page_approved(&first, &page("Billing", BEFORE));
    let second = page("Billing", &[("billing.refunds-overview", "New."), ("billing.invoices", "Invoices, reworded."), ("billing.disputes", "Disputes.")]);
    let base = page("Billing", BEFORE);
    page_approved_again(&mut s, "a1", &second, &base);
    assert_eq!(delivered_tree(&s, repository(&second), repository(&base)), None);
    refused_naming(PAGE, delivered_tree(&s, repository(&base), repository(&base)), &["Old.", "New."]);
}
