use super::*;

// spec: validation-verdicts/person-judgment/alondra-writes-the-answer-to-the-ledger [unit]
#[test]
fn the_judgment_of_the_user_reaches_the_ledger_of_origin_as_a_persons() {
    for (met, verdict) in [(true, "met"), (false, "unmet")] {
        let project = with_a_screen();
        let judgment = judged_by_a_person(&project, met);

        judge_person(&project.root, &judgment).unwrap();

        let here = git(&project.root, &["show", &format!("{LEDGER}:{SCREEN_ENTRY}")]);
        for entry in [here, in_origin(&project)] {
            assert!(entry.contains(&format!("\"verdict\": \"{verdict}\"")) && entry.contains(&judgment.inputs), "{entry}");
        }
        let judged = std::fs::read_to_string(project.root.join(".probata/runs/judgements.jsonl")).unwrap();
        let judged: serde_json::Value = serde_json::from_str(judged.trim()).unwrap();
        assert_eq!(["verdict", "fingerprint", "by", "reasoning"].map(|field| judged[field].as_str()),
            [Some(verdict), Some(judgment.inputs.as_str()), Some("person"), Some("The total is cut")], "{judged}");
    }
}

// spec: validation-verdicts/person-judgment/a-judgment-that-could-not-be-written-is-written-the-next-time-it-is-needed [unit]
#[test]
fn a_judgment_origin_did_not_take_is_shared_once_when_written_again() {
    let project = with_a_screen();
    let judgment = judged_by_a_person(&project, true);
    let (origin, away) = (project.dir.join("origin.git"), project.dir.join("away.git"));
    std::fs::rename(&origin, &away).unwrap();

    let why = judge_person(&project.root, &judgment).unwrap_err();
    assert!(why.contains("origin"), "{why}");
    std::fs::rename(&away, &origin).unwrap();
    judge_person(&project.root, &judgment).unwrap();

    assert_eq!(in_origin(&project).matches("\"verdict\": \"met\"").count(), 1);
}

// spec: validation-verdicts/person-judgment/a-judgment-is-not-written-over-files-the-user-did-not-see [unit]
#[test]
fn a_judgment_is_not_written_once_the_files_the_card_showed_changed() {
    let project = with_a_screen();
    let judgment = judged_by_a_person(&project, true);
    write(&project.root, "captures/refund.png", "another capture");

    let why = judge_person(&project.root, &judgment).unwrap_err();

    assert!(why.contains("not the ones the card showed"), "{why}");
    assert_eq!(in_origin(&project), "");
}
