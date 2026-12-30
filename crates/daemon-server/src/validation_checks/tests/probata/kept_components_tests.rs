use super::*;

// spec: kept-components/probata-map/kept-with-the-proposal
// spec: kept-components/probata-map/approved-change-joins
#[test]
fn a_proposal_keeps_what_probata_reads_of_it_against_what_its_card_compares_with() {
    let repo = Repo::new(project());
    let mut s = authoring();
    proposing(&repo, &mut s, "a", &[(BILLING, REFUNDS)], false).unwrap();
    let draft = s.tasks[&TaskId::from(TASK)].specs.draft.as_ref().unwrap();
    let plan = &draft.check.probata.as_ref().expect("the plan keeps Probata's reading").read().views;
    assert_eq!((&plan["base"], &plan["proposed"], &plan["base_over"], &plan["states"]), (&serde_json::json!(sha('0')), &serde_json::json!([BILLING]), &serde_json::json!([]), &serde_json::json!(false)));
    assert_eq!(draft.check.probata_joined, None);

    let mut s = implementing();
    must(&mut s, node("i2"), Command::RequestSpecChange { task_id: TASK.into(), reason: "A refund of zero is not covered".into() });
    hand_over(&mut s, "a3", 3);
    proposing(&repo, &mut s, "a3", &[(BILLING, REFUNDS)], true).unwrap();
    let amendment = s.tasks[&TaskId::from(TASK)].specs.amendments[0].check.as_deref().unwrap();
    let shown = &amendment.probata.as_ref().unwrap().read().views;
    let joined = &amendment.probata_joined.as_ref().unwrap().read().views;
    assert_eq!(shown["base"], shown["head"], "the change is marked against the specs the user approved: {shown}");
    assert_eq!(joined["base"], sha('0'), "what the task keeps once approved, against where the branch left its base: {joined}");

    answer_change(&mut s, "approve");
    let approved = s.tasks[&TaskId::from(TASK)].specs.approved.as_ref().expect("the change joins what was approved");
    let kept = &approved.probata.as_ref().expect("the task keeps Probata's reading").read().views;
    assert_eq!(kept["base"], sha('0'), "what the task keeps is compared against where the branch left its base: {kept}");
}

// spec: kept-components/probata-map/kept-with-the-delivery
#[test]
fn a_delivery_keeps_what_probata_reads_of_its_commit_with_the_states() {
    let (repo, c1) = at_c1(all_valid());
    let state = with_pr(round_at(&c1, &all_valid(), &[]), "ana/app", 12, &c1);

    let shown = super::super::super::delivered_with(&repo, &alondra_domain_model::specs::NoImages, &state, &"t".into(), &delivery()).unwrap().expect("its card shows the specs");

    let kept = shown.probata.expect("the delivery keeps Probata's reading").read();
    assert_eq!(kept.commit.as_deref(), Some(c1.as_str()));
    assert_eq!((&kept.views["head"], &kept.views["base"], &kept.views["states"]), (&serde_json::json!(c1), &serde_json::json!(sha('0')), &serde_json::json!(true)));
}
