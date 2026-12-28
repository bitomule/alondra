use super::*;

// spec: probata-delivery/probata-delivery/an-update-that-reopens-checks [unit]
#[test]
fn a_delivery_whose_update_reopened_a_check_goes_back_naming_it() {
    let mut s = asked();
    answer(&mut s, "judge-1".into(), "holds", None).unwrap();
    must(&mut s, node("c"), judged(REVIEW, ValidationKind::Judged, ValidationVerdict::Met));
    must(&mut s, Actor::System, probata_reading(C1, vec![]));
    let mut present = present_pr("result-1", C1);
    if let Command::PresentResult { checklist, .. } = &mut present { checklist[0].evidence[0] = Evidence { kind: EvidenceKind::Scenario, value: PART.into(), detail: None }; }
    must(&mut s, node("c"), present);

    let what = alondra_domain_model::expired_entries(&[LEFT.to_owned()]);
    let text = alondra_domain_model::refreshed_but_expired_text(1, "https://github.com/owner/repo/pull/1", "main", C2, &what, the(&s, "t").validation.by_probata());
    must(&mut s, Actor::System, Command::SubmitFeedback { attachments: vec![], presentation_id: "result-1".into(), targets: vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: C1.into() }],
        body: text.clone(), instruction: Instruction::Conflicts, merge_failure: Some(MergeFailure { number: 1, reason: alondra_domain_model::refreshed_but_expired_reason("main", &what) }) });

    assert!(text.contains(LEFT) && !text.contains(REVIEW) && text.contains("nothing to commit") && !text.contains("commit the ledger"), "{text}");
    assert!(told(&s).iter().any(|told| told.contains(LEFT)) || handover(&s).is_some_and(|owed| owed.cause == HandoverCause::WorkReturned), "the task goes back to its work");
}

// spec: probata-delivery/probata-delivery/older-tasks-still-read [unit]
#[test]
fn validations_stored_by_version_0_3_97_read_with_the_same_kind_state_and_fingerprint() {
    let kinds = [("suite", ValidationKind::Suite), ("adequate", ValidationKind::Adequate), ("judged", ValidationKind::Judged), ("reference", ValidationKind::Reference)];
    let mut stored = serde_json::to_value(unstaged()).unwrap();
    stored["tasks"]["t"]["validation"] = serde_json::json!({ "rounds": [{
        "number": 1, "head": C1, "implemented": C1, "state": "validating", "generation": 3,
        "items": kinds.map(|(kind, _)| serde_json::json!({ "subject": format!("billing/{kind}"), "kind": kind, "inputs": format!("sha256:{kind}"), "state": "met" })),
    }] });

    let read: DomainState = serde_json::from_value(stored).expect("the state stored by 0.3.97 still reads");

    let items: Vec<_> = validation(&read).current().unwrap().items.iter().map(|item| (item.subject.clone(), item.kind, item.state, item.inputs.clone())).collect();
    assert_eq!(items, kinds.map(|(name, kind)| (format!("billing/{name}"), kind, ValidationState::Met, format!("sha256:{name}"))));
    assert!(!validation(&read).by_probata());
}
