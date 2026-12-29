use super::*;

// spec: validation-verdicts/rejected-test/a-rejected-test-is-listed-again [unit]
#[test]
fn a_rejected_test_is_listed_again_although_the_ledger_holds_its_pass() {
    let (repo, c1) = at_c1(all_valid());
    let state = after_rejecting(ExecutionRole::Implementer, &c1);
    let listed = |repo: &Repo| ready(repo, &state).unwrap();

    let (head, items) = listed(&repo);
    assert_eq!((head, named(&items)), (c1.clone(), vec![format!("{LEFT} check")]));

    let c2 = repo.commit('2', repo.tree(&c1).with(TEST_FILE, "fn refunds_more_than_what_is_left() {}\n"));
    repo.read_as(&c2, of(vec![ProbataCheck { fingerprint: Some("sha256:changed".into()), ..left(ProbataState::Valid) }, review(ProbataState::Valid)]));
    let (head, items) = listed(&repo);
    assert_eq!((head, named(&items), items[0].inputs.as_str()), (c2, vec![format!("{LEFT} check")], "sha256:changed"));
}

// spec: validation-verdicts/rejected-test/a-rejected-test-holds-the-delivery [unit]
#[test]
fn a_rejected_test_holds_the_delivery_of_its_implementer() {
    let (repo, c1) = at_c1(all_valid());

    assert_refused(deliver(&repo, after_rejecting(ExecutionRole::Implementer, &c1), &c1), "validation_required", &[LEFT, "ready_for_validation"]);
}

// spec: validation-verdicts/rejected-test/a-removed-test-is-not-asked [unit]
#[test]
fn a_rejected_test_whose_rule_is_gone_is_no_longer_asked() {
    let (repo, c1) = at_c1(all_valid());
    let c2 = repo.commit('2', repo.tree(&c1).with(TEST_FILE, "fn refunds_in_full() {}\n"));
    repo.read_as(&c2, of(vec![one(FULL, ProbataKind::Test, ProbataState::Valid)]));
    let state = after_rejecting(ExecutionRole::Implementer, &c1);

    assert_eq!(named(&ready(&repo, &state).unwrap().1), Vec::<String>::new(), "which the domain refuses with nothing_to_validate");
    assert_eq!(deliver(&repo, state, &c2), Ok(()));
}

// spec: validation-verdicts/person-judgment/the-card-holds-the-rule-and-its-evidence [unit]
#[test]
fn the_card_of_a_persons_judgment_holds_the_rule_and_the_capture_of_the_commit() {
    let home = crate::test_support::Directory::new();
    home.create_subdirectory("files");
    let (repo, c1, found) = screen_at_c1();
    let state = round_at(&c1, &found, &[LOOK]);
    let asked_of = |judges: &str| {
        let mut command = asking(judges);
        stamp_judgment(&repo, &CommitReadings::default(), &HomeImages::new(&home), &state, &mut command, &Tips::new()).unwrap();
        let Command::AskJudgment { asked, .. } = command else { unreachable!() };
        asked
    };

    let asked = asked_of(LOOK).expect("Alondra reads the rule");

    assert_eq!(asked.inputs, format!("sha256:{LOOK}"));
    let image = asked.evidence[0].image.as_ref().expect("the image is kept");
    for (lang, options) in [(Lang::En, ["It holds", "It does not hold"]), (Lang::Es, ["Se cumple", "No se cumple"])] {
        let card = asked.card("", lang);
        assert_eq!(card.title.as_deref(), Some("The refund screen shows what is left"));
        let shown = serde_json::to_string(&card).unwrap();
        for wanted in ["Then it shows 12 EUR", "The whole amount is readable", CAPTURE, &image.route()] {
            assert!(shown.contains(wanted), "the card shows «{wanted}»: {shown}");
        }
        assert_eq!(JudgedRule::options(lang).into_iter().map(|option| option.label).collect::<Vec<_>>(), options);
    }
    assert_eq!((asked_of(LEFT), asked_of("billing/no-such-rule [look]")), (None, None), "what an agent says of a check no person judges is never kept");
}

// spec: validation-verdicts/person-judgment/the-delivery-waits [unit]
#[test]
fn the_delivery_waits_for_the_judgment_of_the_user() {
    let (repo, c1, found) = screen_at_c1();

    assert_refused(deliver(&repo, round_at(&c1, &found, &[LOOK]), &c1), "validation_pending", &[LOOK]);
}

// spec: validation-verdicts/person-judgment/a-changed-screen-is-judged-again [unit]
#[test]
fn a_judgment_counts_only_for_the_capture_the_user_saw() {
    let (repo, c1, found) = screen_at_c1();
    let mut state = round_at(&c1, &found, &[]);
    state.tasks.get_mut(&TaskId::from("t")).unwrap().validation.rounds[0].state = RoundState::Blocked;
    let judged = of(vec![left(ProbataState::Valid), look(ProbataState::Valid)]);
    repo.read_as(&c1, judged);
    assert_eq!(named(&ready(&repo, &state).unwrap().1), Vec::<String>::new(), "what the user judged holds on the same commit");
    let c2 = repo.commit('2', repo.tree(&c1).with_bytes(CAPTURE, [PNG, b"another"].concat()));
    repo.read_as(&c2, of(vec![left(ProbataState::Valid), ProbataCheck { fingerprint: Some("sha256:another".into()), ..look(ProbataState::Pending) }]));

    let (head, items) = ready(&repo, &state).unwrap();

    assert_eq!((head, named(&items), items[0].inputs.as_str()), (c2, vec![format!("{LOOK} person")], "sha256:another"));
}
