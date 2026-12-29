use super::*;

// spec: kept-components/kept-components/kept-when-proposed [unit]
#[test]
fn proposing_specs_keeps_each_component_they_touch() {
    let mut s = unstaged();
    let partial = feature("billing.partial", "Partial refunds", 3);
    let proposed = changes(&[(PARTIAL_PATH, Some(&partial)), (REFUNDS_PATH, Some(&refunds()))]);
    let files = proposed.iter().map(|(path, content)| SpecFile::of(path.clone(), content.clone())).collect();
    let check = specs::check(&billing_project(), &proposed, &specs::NoImages);
    must(&mut s, node("a"), Command::ProposeSpecs { task_id: "t".into(), level: SpecLevel::Light, files, check, summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) });
    let kept = the(&s, "t").specs.draft.expect("the task holds the proposal").check.kept;
    let billing = &kept["billing"];
    assert!(billing.boundary.contains("src/billing/**") && billing.boundary.contains("depends_on = [\"payments\"]"), "{}", billing.boundary);
    let others: Vec<(&str, &str, usize)> = billing.specs.iter().map(|spec| (spec.id.as_str(), spec.title.as_str(), spec.scenarios)).collect();
    assert_eq!(others, [("billing.receipts", "Refund receipts", 4), ("billing.reports", "Refund reports", 2)]);
    assert!(!kept.contains_key("payments"));
}

// spec: kept-components/kept-components/kept-boundary-is-the-proposed-one [unit]
#[test]
fn a_proposal_that_changes_a_boundary_keeps_the_boundary_it_proposes() {
    let boundary = "id = \"billing\"\nowns = [\"src/billing/**\"]\nregenerates = [\"src/billing/gen/**\"]\ndepends_on = [\"payments\"]\n";
    let check = specs::check(&billing_project(), &changes(&[("specs/billing/boundary.toml", Some(boundary))]), &specs::NoImages);
    assert!(check.clean(), "{}", check.summary());
    assert!(check.kept["billing"].boundary.contains("src/billing/gen/**"));
}

// spec: kept-components/kept-components/edit-keeps-the-new-component [unit]
#[test]
fn an_edit_that_touches_another_component_keeps_it_too() {
    let mut s = unstaged();
    let partial = feature("billing.partial", "Partial refunds", 3);
    let proposed = changes(&[(PARTIAL_PATH, Some(&partial))]);
    let check = specs::check(&billing_project(), &proposed, &specs::NoImages);
    must(&mut s, node("a"), Command::ProposeSpecs { task_id: "t".into(), level: SpecLevel::Light, files: vec![SpecFile::of(PARTIAL_PATH.into(), Some(partial.clone().into()))], check, summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) });
    must(&mut s, Actor::System, plan_card());
    let draft = the(&s, "t").specs.draft.clone().expect("a draft waits for approval");
    assert!(draft.check.kept.contains_key("billing") && !draft.check.kept.contains_key("payments"));
    let holds = feature("payments.holds", "Holds", 1);
    let mut edited = proposed;
    edited.insert("specs/payments/holds.feature".into(), Some(specs::SpecContent::Text(holds.clone())));
    let files = vec![SpecFile::of(PARTIAL_PATH.into(), Some(partial.into())), SpecFile::of("specs/payments/holds.feature".into(), Some(holds.into()))];
    let check = specs::check(&billing_project(), &edited, &specs::NoImages);
    must(&mut s, user(), Command::ReviseSpecs { task_id: "t".into(), expected: draft.revision, level: SpecLevel::Light, files, check });
    let draft = the(&s, "t").specs.draft.clone().expect("the edited draft");
    assert!(draft.edited);
    assert!(draft.check.kept.contains_key("billing"), "the component the proposal touched stays kept");
    assert!(draft.check.kept["payments"].specs.iter().any(|spec| spec.id == "payments.balances"), "the edit keeps the component it touches, read from the worktree");
}

// spec: kept-components/kept-components/edit-keeps-the-new-component [unit]
#[test]
fn what_the_user_edits_on_the_card_is_the_check_the_approval_keeps() {
    let mut s = unstaged();
    let partial = feature("billing.partial", "Partial refunds", 3);
    let proposed = changes(&[(PARTIAL_PATH, Some(&partial))]);
    let files = proposed.iter().map(|(path, content)| SpecFile::of(path.clone(), content.clone())).collect();
    must(&mut s, node("a"), Command::ProposeSpecs { task_id: "t".into(), level: SpecLevel::Light, files, check: specs::check(&billing_project(), &proposed, &specs::NoImages), summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) });
    must(&mut s, Actor::System, plan_card());
    let draft = the(&s, "t").specs.draft.expect("proposed");
    assert!(!draft.check.kept.contains_key("payments"));
    let mut edited = proposed;
    edited.insert("specs/payments/holds.feature".into(), Some(specs::SpecContent::Text(feature("payments.holds", "Holds", 1))));
    let files = edited.iter().map(|(path, content)| SpecFile::of(path.clone(), content.clone())).collect();
    let check = specs::check(&billing_project(), &edited, &specs::NoImages);
    must(&mut s, Actor::User { user_id: "u".into() }, Command::ReviseSpecs { task_id: "t".into(), expected: draft.revision, level: SpecLevel::Light, files, check });
    answer(&mut s, plan_id(), Hold::APPROVE, None).unwrap();
    let approved = the(&s, "t").specs.approved.expect("approved");
    assert!(approved.kept.contains_key("billing") && approved.kept["payments"].specs.iter().any(|spec| spec.id == "payments.balances"));
}

// spec: kept-components/kept-components/approval-keeps-them [unit]
#[test]
fn approving_keeps_the_components_with_the_approved_specs() {
    let mut s = unstaged();
    let entries = [(REFUNDS_PATH, Some(refunds()))];
    let files = entries.iter().map(|(path, text)| SpecFile::of((*path).into(), text.clone().map(specs::SpecContent::Text))).collect();
    let check = specs::check(&billing_project(), &changes(&[(REFUNDS_PATH, Some(&refunds()))]), &specs::NoImages);
    must(&mut s, node("a"), Command::ProposeSpecs { task_id: "t".into(), level: SpecLevel::Light, files, check, summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) });
    must(&mut s, Actor::System, plan_card());
    answer(&mut s, plan_id(), Hold::APPROVE, None).unwrap();
    let approved = the(&s, "t").specs.approved.expect("approved");
    assert!(approved.kept["billing"].boundary.contains("src/billing/**"));
    assert_eq!(approved.kept["billing"].specs.len(), 2);
}

// spec: kept-components/kept-components/older-task-reads [unit]
#[test]
fn a_task_stored_before_components_were_kept_reads_as_it_was() {
    let mut approved = approved().tasks[&TaskId::from("t")].specs.approved.clone().expect("approved");
    approved.kept.clear();
    let stored = serde_json::to_value(&approved).unwrap();
    assert!(stored.get("kept").is_none(), "an approved task without kept components stores no field");
    let read: specs::ApprovedSpecs = serde_json::from_value(stored).unwrap();
    assert_eq!(read, approved);
    assert!(read.kept.is_empty());
}

// spec: kept-components/kept-components/at-most-fifty [unit]
#[test]
fn a_component_keeps_at_most_fifty_of_its_other_specs() {
    let mut project = billing_project();
    for n in 0..67 {
        let file = format!("specs/billing/file{:02}.feature", 66 - n);
        project = project.with(&file, &feature(&format!("billing.more{n:02}"), &format!("More {n}"), 1));
    }
    let partial = feature("billing.partial", "Partial refunds", 1);
    let check = specs::check(&project, &changes(&[(PARTIAL_PATH, Some(&partial))]), &specs::NoImages);
    let billing = &check.kept["billing"];
    assert_eq!(billing.specs.len(), 50);
    assert_eq!(billing.more, 20, "70 other specs: 67 added here and the 3 the project already had, 50 kept");
    let ids: Vec<String> = billing.specs.iter().map(|spec| spec.id.clone()).collect();
    let first: Vec<String> = (0..50).map(|n| format!("billing.more{n:02}")).collect();
    assert_eq!(ids, first, "the first 50 in the order of their identifiers");
}

// spec: kept-components/probata-map/older-tasks-read [unit]
#[test]
fn a_task_stored_before_the_probata_map_reads_with_its_files_and_is_approved_and_accepted() {
    let read = |state: &DomainState| {
        let stored = serde_json::to_value(state).unwrap();
        let specs = stored["tasks"]["t"]["specs"].to_string();
        for field in ["\"probata\":{", "probata_joined", "requested"] {
            assert!(!specs.contains(field), "{field} is not part of what 0.3.109 stored: {specs}");
        }
        let read: DomainState = serde_json::from_value(stored).expect("the state stored by 0.3.109 still reads");
        assert_eq!(the(&read, "t").specs, the(state, "t").specs);
        read
    };
    let mut waiting = read(&proposed());
    let draft = the(&waiting, "t").specs.draft.expect("proposed specs");
    assert!(!draft.files.is_empty() && draft.check.probata.is_none());
    answer(&mut waiting, plan_id(), Hold::APPROVE, None).expect("the plan can be approved");

    let mut delivering = world();
    task(&mut delivering, "t", Some("a"));
    deliver(&mut delivering, "t", "a", "d1");
    delivering.tasks.get_mut(&TaskId::from("t")).unwrap().specs = approved().tasks[&TaskId::from("t")].specs.clone();
    let mut delivering = read(&delivering);
    let kept = the(&delivering, "t").specs.approved.expect("approved specs");
    assert!(!kept.files.is_empty() && kept.probata.is_none());
    must(&mut delivering, user(), Command::AcceptDelivery { presentation_id: "d1".into(), targets: vec![DeliveryTarget::Text { text: "Done".into() }] });
}
