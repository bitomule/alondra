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
    for (option, stamp) in [("send", "Cambios solicitados"), ("drop", "Aprobado")] {
        let (home, domain, client, card) = waiting_plan_home();
        let approve = ActionId::new(Verb::Accept, &card.0, domain.state().interactions[&card].revision, None).unwrap();
        for (command_id, text) in [(FIRST, "One"), (SECOND, "Two"), (THIRD, "Three")] {
            asked(&home, &*domain, &client, command_id, "spec:billing.refunds", "Refunds", text).await;
        }
        let mut state = (*domain.state()).clone();
        let request = action_request(&*domain, FOURTH, "es", approve.to_string(), Some(option), json!({}));
        let (command, said) = mapped(&state, &approve, &request, &[], Lang::Es).unwrap_or_else(|| panic!("{option} maps to nothing"));
        assert_eq!(said, stamp, "{option}");
        let envelope = CommandEnvelope {
            protocol_version: 2, data_epoch: state.data_epoch.clone(), command_id: FOURTH.into(),
            expected_revision: expected_revision(&state, &command, &approve), command,
        };
        state.execute(&Actor::User { user_id: "user".into() }, &envelope).unwrap_or_else(|error| panic!("{option}: {error}"));

        assert!(state.tasks[&"task".into()].specs.requested.is_empty(), "{option}");
        let InteractionPayload::Question { answer, .. } = &state.interactions[&card].payload else { panic!("the card of a plan") };
        let answer = answer.as_ref().unwrap_or_else(|| panic!("{option} answers the card"));
        assert_eq!(answer.option_id == Hold::APPROVE, option == "drop", "{answer:?}");
        let text = format!("{answer:?}");
        assert_eq!(["One", "Two", "Three"].iter().all(|change| text.contains(change)), option == "send", "{text}");
    }
}

/// A final delivery that waits for the user with 3 requested changes, and the keys of its cards.
fn delivery_with_changes(numbers: usize, plan: bool) -> (ActionHome, std::sync::Arc<dyn alondra_engine_ports::Runtime>, std::sync::Arc<crate::client_routes::Client>, Vec<String>) {
    let (home, domain, client) = action_home();
    let cards = match numbers {
        0 => {
            presented_result(&*domain, plan);
            vec!["card:result".to_owned()]
        }
        1 => {
            presented_pr(&*domain);
            vec!["card:result".to_owned()]
        }
        _ => {
            let (app, site) = presented_two_prs(&*domain);
            apply_seed_command(&*domain, Actor::Agent { agent_id: "agent-a".into() }, "present-both", Command::PresentResult {
                checklist: Vec::new(), attachments: vec![], task_id: "task".into(), interaction_id: "result-2".into(), body: "Ready".into(),
                targets: [&app, &site].map(|pr_id| alondra_domain_model::DeliveryTarget::PullRequest { pr_id: pr_id.clone(), head: String::new() }).to_vec(),
                is_final: true, nothing_to_review: false, card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true),
            });
            checked_on_github(&*domain);
            for (pr_id, head) in [(&app, "0123456789abcdef"), (&site, "fedcba9876543210")] {
                apply_seed_command(&*domain, Actor::System, &format!("verdict-{pr_id}"), Command::ObserveMergeVerdict {
                    pr_id: pr_id.clone(), head: head.into(), verdict: alondra_domain_model::MergeVerdict::mergeable(),
                });
            }
            vec![format!("card:{app}"), format!("card:{site}")]
        }
    };
    for n in 1..=3 {
        apply_seed_command(&*domain, Actor::User { user_id: "user".into() }, &format!("ask-{n}"), Command::AskRequestedChange {
            task_id: "task".into(), change_id: format!("c{n}"), element: "spec:billing.refunds".into(), title: "Refunds".into(), text: format!("Change {n}"), at: 1,
        });
    }
    (home, domain, client, cards)
}

fn presented_result(domain: &dyn alondra_engine_ports::Runtime, plan: bool) {
    if plan {
        return presented_plan(domain);
    }
    apply_seed_command(domain, Actor::System, "register-agent", Command::RegisterAgent { agent_id: "agent-a".into(), name: "Agent A".into(), at: 0 });
    apply_seed_command(domain, Actor::User { user_id: "user".into() }, "create-request", Command::CreateRequest {
        request_id: "request".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false,
    });
    apply_seed_command(domain, Actor::Orchestrator { generation: 0 }, "create-task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: "task".into(), request_id: "request".into(), title: "Task".into(), agent_id: Some("agent-a".into()),
        review_prs: false, dependencies: Default::default(), stack: None, launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
    });
    let targets = vec![alondra_domain_model::DeliveryTarget::Text { text: "Done".into() }];
    apply_seed_command(domain, Actor::Agent { agent_id: "agent-a".into() }, "present", Command::PresentResult {
        checklist: Vec::new(), attachments: vec![], task_id: "task".into(), interaction_id: "result".into(), body: "Done".into(),
        card: alondra_domain_model::CardSpec::delivery("Review the result", &targets, true), targets, is_final: true, nothing_to_review: false,
    });
}

/// The button of the card at `key` that takes its delivery as good, in Spanish.
fn taking_button(domain: &dyn alondra_engine_ports::Runtime, key: &str, announces: bool) -> alondra_view_model::Action {
    use alondra_view_model::{Client, ClientCapabilities, Item, LiveSnapshot, RenderContext, Transport};
    let state = domain.state();
    let index = alondra_domain_model::ReadIndex::build(&state);
    let live = LiveSnapshot::default();
    let mut view = alondra_views::build(key, RenderContext {
        domain: &state, index: &index, live: &live, client: Client::Tui, lang: Lang::Es,
        transport: Transport::Loopback, cursor: "cursor", rendered_at: "2026-11-01T10:00:00Z",
    }).unwrap();
    if announces {
        ClientCapabilities::parse("probata_map").unwrap().adapt_view(&mut view, Lang::Es);
    }
    view.sections.iter().flat_map(|section| &section.items)
        .filter_map(|item| match item { Item::Card(card) => Some(card), _ => None })
        .flat_map(|card| card.actions.iter().cloned().map(alondra_view_model::Action::from))
        .find(|action| ActionId::parse(&action.id).is_ok_and(|id| matches!(id.verb, Verb::Accept | Verb::Merge)))
        .unwrap_or_else(|| panic!("{key} has no button that takes the delivery"))
}

// spec: task-specs-screen/requested-changes/delivery-asks-first [unit]
#[test]
fn taking_a_final_delivery_as_good_with_unsent_changes_asks_first() {
    for (numbers, plan, label, send, drop) in [
        (0, false, "Dar por hecha", "Enviarlos en vez de darla por hecha", "Darla por hecha y descartarlos"),
        (1, false, "Squash y merge", "Enviarlos en vez de hacer merge", "Hacer merge y descartarlos"),
        (0, true, "Aprobar", "Enviarlos en vez de aprobar", "Aprobar y descartarlos"),
    ] {
        let (_home, domain, _, cards) = delivery_with_changes(numbers, plan);
        for announces in [true, false] {
            let button = taking_button(&*domain, &cards[0], announces);
            assert_eq!((button.label.as_str(), button.presentation, button.option_id.as_deref()), (label, alondra_view_model::Presentation::Menu, None), "{label} {announces}");
            assert_eq!(button.stamp, None, "{label}: sending the changes takes nothing as good");
            assert_eq!(button.description.as_deref(), Some("Tienes 3 cambios pedidos sin enviar"), "{label}");
            assert_eq!(button.options.iter().map(|option| option.label.as_str()).collect::<Vec<_>>(), [send, drop], "{label}");
        }
        assert_eq!(domain.state().tasks[&"task".into()].specs.requested.len(), 3, "nothing is sent yet");
    }
}

// spec: task-specs-screen/requested-changes/delivery-choice [unit]
#[tokio::test]
async fn the_choice_on_a_final_delivery_sends_the_changes_or_drops_them() {
    for (numbers, plan) in [(0, false), (1, false), (0, true)] {
        for sending in [true, false] {
            let (home, domain, client, cards) = delivery_with_changes(numbers, plan);
            let button = taking_button(&*domain, &cards[0], false);
            let option = &button.options[usize::from(!sending)];
            let answered = act(&home, &*domain, &client, FIRST, ActionId::parse(&button.id).unwrap(), Some(&option.id), None).await;
            assert_eq!(answered["outcome"], "applied", "{}: {answered}", option.label);

            let state = domain.state();
            let InteractionPayload::Delivery { acceptance, feedback, .. } = &state.interactions[&"result".into()].payload else { unreachable!() };
            assert!(state.tasks.get(&"task".into()).is_none_or(|task| task.specs.requested.is_empty()), "{}", option.label);
            if sending {
                assert!(acceptance.is_none() && state.merge_authorizations.is_empty(), "{}", option.label);
                let [sent] = feedback.as_slice() else { panic!("one answer: {feedback:?}") };
                assert!(["Change 1", "Change 2", "Change 3"].iter().all(|change| sent.body.contains(change)), "{}", sent.body);
                assert!(state.requests.get(&"implement-result".into()).is_none(), "the plan is not approved");
            } else {
                assert!(acceptance.as_ref().is_some_and(|acceptance| acceptance.valid), "{}", option.label);
                assert_eq!(state.merge_authorizations.len(), numbers, "{}", option.label);
                assert_eq!(state.requests.contains_key(&"implement-result".into()), plan, "{}", option.label);
                assert!(feedback.is_empty(), "{}", option.label);
            }
        }
    }
}

// spec: task-specs-screen/requested-changes/every-pull-request-asks [unit]
#[test]
fn the_merge_button_of_every_pull_request_asks_while_changes_wait() {
    let (_home, domain, _, cards) = delivery_with_changes(2, false);
    assert_eq!(cards.len(), 2);
    for key in &cards {
        let button = taking_button(&*domain, key, false);
        assert!(ActionId::parse(&button.id).is_ok_and(|id| id.verb == Verb::Merge), "{key}: {button:?}");
        assert_eq!((button.presentation, button.description.as_deref()), (alondra_view_model::Presentation::Menu, Some("Tienes 3 cambios pedidos sin enviar")), "{key}");
    }
}
