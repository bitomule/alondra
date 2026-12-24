// spec: task-specs-screen/requested-changes/send-together [unit]
#[tokio::test]
async fn sending_the_requested_changes_answers_the_card_once_with_all_of_them_and_leaves_none() {
    let (home, domain, client) = action_home();
    presented_plan(&*domain);
    asked(&home, &*domain, &client, FIRST, "scenario:billing.refunds/full", "Full refund", "What if a partial refund already exists?").await;
    asked(&home, &*domain, &client, SECOND, "spec:billing.refunds", "Refunds", "Split this spec").await;
    asked(&home, &*domain, &client, THIRD, "passage:Point 2", "Point 2", "Split this point in two").await;
    let feedback_of = |domain: &dyn alondra_engine_ports::Runtime| {
        let state = domain.state();
        let delivery = state.tasks[&"task".into()].final_presentation.clone().unwrap();
        let InteractionPayload::Delivery { feedback, .. } = &state.interactions[&delivery].payload else { unreachable!() };
        feedback.clone()
    };
    assert!(feedback_of(&*domain).is_empty());

    let sent = requested(&home, &*domain, &client, FOURTH, "send", json!({}), "").await;
    assert_eq!((sent["outcome"].as_str(), sent["stamp"].as_str()), (Some("applied"), Some("Cambios enviados")), "{sent}");
    let feedback = feedback_of(&*domain);
    assert_eq!(feedback.len(), 1, "the card is answered once: {feedback:?}");
    let text = format!("{feedback:?}");
    for wanted in ["What if a partial refund already exists?", "Split this spec", "Split this point in two"] {
        assert!(text.contains(wanted), "{wanted} is in {text}");
    }
    assert!(domain.state().tasks[&"task".into()].specs.requested.is_empty(), "the map holds none");

    let again = requested(&home, &*domain, &client, FIFTH, "send", json!({}), "").await;
    assert_eq!(again["outcome"], "rejected", "{again}");
    assert_eq!(feedback_of(&*domain).len(), 1, "sending again answers nothing");
}

// spec: task-specs-screen/requested-changes/passage-of-the-text [unit]
#[tokio::test]
async fn a_passage_of_more_than_200_characters_waits_cut_to_its_first_200() {
    let (home, domain, client, _) = waiting_plan_home();
    let passage: String = ('a'..='z').cycle().take(300).collect();
    asked(&home, &*domain, &client, FIRST, &format!("passage:{passage}"), &passage, "Split this point in two").await;
    let state = domain.state();
    let [change] = &state.tasks[&"task".into()].specs.requested.0[..] else { panic!("one change waits") };
    assert_eq!(change.element, format!("passage:{}", &passage[..200]));
    assert_eq!(change.title, passage[..200]);
    assert_eq!(change.text, "Split this point in two");
}

// spec: task-specs-screen/requested-changes/approve-asks-first [unit]
#[tokio::test]
async fn approving_with_unsent_changes_sends_them_instead_or_approves_dropping_them() {
    let (home, domain, client, card) = waiting_plan_home();
    for (command_id, text) in [(FIRST, "One"), (SECOND, "Two"), (THIRD, "Three")] {
        asked(&home, &*domain, &client, command_id, "spec:billing.refunds", "Refunds", text).await;
    }
    let state = domain.state();
    let approve = ActionId::new(Verb::Accept, &card.0, state.revision, None).unwrap();
    let choose = |option: Option<&str>| {
        let request = action_request(&*domain, FOURTH, "es", approve.to_string(), option, json!({}));
        mapped(&state, &approve, &request, &[], Lang::Es)
    };
    let Some((Command::SendRequestedChanges { task_id, change_ids }, stamp)) = choose(Some("send")) else { panic!("sending them instead of approving") };
    assert_eq!((task_id.0.as_str(), change_ids.len(), stamp.as_str()), ("task", 3, "Cambios solicitados"));
    let Some((Command::ApproveDroppingRequestedChanges { interaction_id }, stamp)) = choose(Some("drop")) else { panic!("approving and dropping them") };
    assert_eq!((interaction_id, stamp.as_str()), (card, "Aprobado"));
}
