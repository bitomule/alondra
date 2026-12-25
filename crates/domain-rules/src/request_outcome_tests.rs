//! Every request the user made hears how it ended from Alondra, once: its answer when it needed no
//! task, «Done» when its tasks are over. Nobody else's requests get a card, and the orchestrator
//! cannot send a second one.
use super::*;
use crate::request_outcome::{DoneCard, TasksCard};
use std::collections::BTreeSet;

fn user() -> Actor {
    Actor::User { user_id: "u".into() }
}
fn orchestrator() -> Actor {
    Actor::Orchestrator { generation: 0 }
}
fn exec(s: &mut DomainState, a: Actor, c: Command) -> Result<CommandOutcome, DomainError> {
    let envelope = CommandEnvelope {
        protocol_version: 2,
        data_epoch: s.data_epoch.clone(),
        command_id: format!("c-{}", s.revision).into(),
        expected_revision: s.revision,
        command: c,
    };
    s.execute(&a, &envelope)
}
fn ok(s: &mut DomainState, a: Actor, c: Command) -> CommandOutcome {
    exec(s, a, c).unwrap()
}
fn state() -> DomainState {
    DomainState::new("epoch")
}
fn asked(s: &mut DomainState, actor: Actor, id: &str, maintenance: bool) {
    ok(s, actor, Command::CreateRequest { request_id: id.into(), body: "Several Claude accounts".into(), auto_merge: false, maintenance, message: false });
    ok(s, orchestrator(), Command::TitleRequest { request_id: id.into(), title: "Claude accounts".into() });
}
fn task(s: &mut DomainState, id: &str, request: &str) {
    ok(s, orchestrator(), Command::CreateTask { priority: Default::default(),
        plan_items: None, continues: None, task_id: id.into(), request_id: request.into(), title: format!("Task {id}"), agent_id: None,
        review_prs: false, dependencies: BTreeSet::new(), stack: None, launch: Some(LaunchPlan::new("node", "/tmp/project")),
    });
}
fn text() -> Vec<DeliveryTarget> {
    vec![DeliveryTarget::Text { text: "The design".into() }]
}
fn done(s: &mut DomainState, task_id: &str, pr: Option<u64>) {
    let node = format!("node-{task_id}");
    ok(s, Actor::System, Command::RegisterAgent { agent_id: node.as_str().into(), name: node.clone(), at: 0 });
    ok(s, orchestrator(), Command::AssignTask { task_id: task_id.into(), agent_id: node.as_str().into(), model: None });
    let id = format!("final-{task_id}");
    ok(s, Actor::Agent { agent_id: node.as_str().into() }, Command::PresentResult {
        checklist: vec![], attachments: vec![], task_id: task_id.into(), interaction_id: id.as_str().into(), body: "The design".into(),
        targets: text(), is_final: true, nothing_to_review: false, card: CardSpec::delivery("The design", &text(), true),
    });
    ok(s, user(), Command::AcceptDelivery { presentation_id: id.as_str().into(), targets: text() });
    ok(s, Actor::System, Command::RecordNodeEnd { task_id: task_id.into(), end: NodeEnd::Closed, agent_id: None });
    assert_eq!(s.tasks[&task_id.into()].state, TaskState::Done);
    if let Some(number) = pr {
        merged(s, task_id, number);
    }
}
/// The PR the task's node merged, as Alondra records it once GitHub says so.
fn merged(s: &mut DomainState, task_id: &str, number: u64) {
    let id = PrId::from(format!("pr-{number}"));
    s.pull_requests.insert(id.clone(), PullRequest {
        id: id.clone(), task_id: task_id.into(), host: "github.com".into(), repository: "owner/repo".into(), number,
        head: "head1".into(), base: "main".into(), state: PrState::Merged, merged_head: Some("head1".into()),
        allowed_methods: vec![MergeMethod::Squash], review: None, aliases: Default::default(), address_read_at: 0, identity: Default::default(), tracking: Default::default(), missing: None, relocation_asked_at: None, branch: None,
    });
    s.tasks.get_mut(&task_id.into()).unwrap().pr_id = Some(id);
}
fn cancel(s: &mut DomainState, task_id: &str) {
    ok(s, user(), Command::CancelTask { task_id: task_id.into(), reason: None });
}
fn close(s: &mut DomainState, request: &str, answer: Option<&str>, headline: Option<&str>) -> CommandOutcome {
    let outcome = if s.tasks.values().any(|task| task.request_id.0 == request) { CloseOutcome::TasksEnded } else { CloseOutcome::Answered };
    ok(s, orchestrator(), Command::CloseRequest { covered_by: vec![], outcome: Some(outcome),
        request_id: request.into(), answer: answer.map(String::from), withdrawn: false, title: None, headline: headline.map(String::from), folded_into: None })
}
fn cards(s: &DomainState, request: &str) -> Vec<Interaction> {
    s.interactions.values()
        .filter(|i| i.recipient == Recipient::User && i.scope == Scope::Orchestrator { request_id: Some(request.into()) })
        .cloned()
        .collect()
}
fn the_card(s: &DomainState, request: &str) -> Interaction {
    let cards = cards(s, request);
    assert_eq!(cards.len(), 1, "{cards:?}");
    cards.into_iter().next().unwrap()
}
fn notified(outcome: &CommandOutcome, card: &Interaction) -> bool {
    outcome.effects.iter().any(|e| matches!(e, DomainEffect::NotifyUser { interaction_id, .. } if *interaction_id == card.id))
}
fn inform(id: &str, scope: Scope) -> Command {
    Command::PublishInformation {
        attachments: vec![], interaction_id: id.into(), scope, recipient: Recipient::User, body: "Yes, with R2".into(),
        card: CardSpec::new(CardKind::Know, "Images are encrypted with R2"),
    }
}

#[test]
fn an_answer_without_tasks_reaches_the_user_under_its_headline() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    let out = close(&mut s, "r", Some("Yes, since Monday: PR #1159 merged it."), Some("Already in review"));
    let card = the_card(&s, "r");
    assert_eq!((card.author.clone(), card.card.kind), (Author::System, CardKind::Know));
    assert_eq!((card.card.effective_title(), card.card.why.as_str()), ("Already in review", "Yes, since Monday: PR #1159 merged it."));
    assert!(matches!(card.payload, InteractionPayload::Information { ref read_by } if read_by.is_empty()));
    assert!(notified(&out, &card));
}

#[test]
fn the_done_card_names_the_pr_that_merged_instead_of_the_first_closed_pr() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    task(&mut s, "design", "r");
    done(&mut s, "design", Some(65));
    s.pull_requests.get_mut(&"pr-65".into()).unwrap().state = PrState::Closed;
    s.pull_requests.get_mut(&"pr-65".into()).unwrap().merged_head = None;
    let mut landed = s.pull_requests[&"pr-65".into()].clone();
    landed.id = "pr-14".into();
    landed.repository = "owner/site".into();
    landed.number = 14;
    landed.state = PrState::Merged;
    landed.merged_head = Some(landed.head.clone());
    s.tasks.get_mut(&"design".into()).unwrap().later_prs.push(landed.id.clone());
    s.pull_requests.insert(landed.id.clone(), landed);
    close(&mut s, "r", None, None);
    let done = DoneCard::from_body(&the_card(&s, "r").body).unwrap();
    assert_eq!(done.tasks[0].pr, Some(14));
}

#[test]
fn a_long_answer_keeps_its_headline_and_goes_whole_in_the_detail() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    let answer = format!("It is on main.\n\n{}", "Every step of the release is covered. ".repeat(10));
    close(&mut s, "r", Some(&answer), Some("Already on main"));
    let card = the_card(&s, "r");
    assert_eq!(card.card.effective_title(), "Already on main");
    assert_eq!(card.card.content.as_ref().map(|c| (c.kind, c.body.as_str())), Some((ContentKind::Report, answer.trim())));
}

#[test]
fn an_answer_without_a_headline_uses_request_metadata_and_keeps_the_body() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    close(&mut s, "r", Some("Main is green\nThe last run passed at 9:00."), None);
    let card = the_card(&s, "r");
    assert_eq!((card.card.effective_title(), card.card.why.as_str()), ("Claude accounts", ""));
    assert_eq!(card.card.content.as_ref().unwrap().body, "Main is green\nThe last run passed at 9:00.");
}

#[test]
fn a_request_whose_tasks_are_done_tells_the_user_it_is_done() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    task(&mut s, "design", "r");
    task(&mut s, "build", "r");
    done(&mut s, "design", None);
    done(&mut s, "build", Some(1290));
    let out = close(&mut s, "r", Some("Both accounts work and the switch is in Settings."), None);
    let card = the_card(&s, "r");
    assert_eq!(card.id.0, DoneCard::id("r"));
    assert_eq!((card.author.clone(), card.card.effective_title()), (Author::System, "The 2 tasks of your request are done"));
    assert_eq!(card.card.why, "The changes are merged: PR #1290.");
    let body = DoneCard::from_body(&card.body).unwrap();
    assert_eq!(body.tasks.iter().map(|t| (t.id.as_str(), t.cancelled, t.pr)).collect::<Vec<_>>(),
        [("design", false, None), ("build", false, Some(1290))]);
    assert!(notified(&out, &card));
}

#[test]
fn a_request_with_cancelled_tasks_says_how_much_was_done() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    task(&mut s, "design", "r");
    task(&mut s, "build", "r");
    done(&mut s, "design", None);
    cancel(&mut s, "build");
    close(&mut s, "r", None, None);
    let card = the_card(&s, "r");
    assert_eq!((card.card.effective_title(), card.card.why.as_str()), ("Done in part: 1 of 2 tasks was cancelled", "Only part of its work was finished; the rest was cancelled."));

    let mut s = state();
    asked(&mut s, user(), "r", false);
    task(&mut s, "design", "r");
    cancel(&mut s, "design");
    close(&mut s, "r", Some("Not needed after all"), None);
    let card = the_card(&s, "r");
    assert_eq!((card.card.effective_title(), card.card.why.as_str()), ("Not done: its task was cancelled", "Nothing of it was finished."));
}

#[test]
fn only_the_users_own_requests_hear_how_they_ended() {
    for (who, maintenance) in [(orchestrator(), false), (user(), true)] {
        let mut s = state();
        asked(&mut s, who, "r", maintenance);
        task(&mut s, "design", "r");
        done(&mut s, "design", None);
        let out = close(&mut s, "r", Some("Done"), None);
        assert!(cards(&s, "r").is_empty());
        assert!(!out.effects.iter().any(|e| matches!(e, DomainEffect::NotifyUser { .. })), "{:?}", out.effects);
    }
    let mut s = state();
    asked(&mut s, user(), "r", false);
    task(&mut s, "design", "r");
    cancel(&mut s, "design");
    let withdrawn = exec(&mut s, user(), Command::CloseRequest { covered_by: vec![], outcome: None, request_id: "r".into(), answer: None, withdrawn: true, title: None, headline: None, folded_into: None });
    assert_eq!(withdrawn.unwrap_err().code, "no_effect", "cancelling its only task already withdrew it");
    assert!(cards(&s, "r").is_empty(), "the user withdrew it: they know how it ended");
}

#[test]
fn the_orchestrator_cannot_send_its_own_card_about_a_users_request() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    task(&mut s, "design", "r");
    for scope in [Scope::Orchestrator { request_id: Some("r".into()) }, Scope::Task { task_id: "design".into() }] {
        let before = s.clone();
        let error = exec(&mut s, orchestrator(), inform("info", scope)).unwrap_err();
        assert_eq!((error.code.as_str(), error.subject.as_deref()), ("outcome_card", Some("scope")));
        assert_eq!(s, before);
    }
    asked(&mut s, orchestrator(), "mine", false);
    ok(&mut s, orchestrator(), inform("about-mine", Scope::Orchestrator { request_id: Some("mine".into()) }));
    ok(&mut s, orchestrator(), inform("general", Scope::Orchestrator { request_id: None }));
    ok(&mut s, Actor::System, inform("system", Scope::Task { task_id: "design".into() }));
}

#[test]
fn a_card_the_orchestrator_sent_before_the_upgrade_is_not_repeated() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    let scope = Scope::Orchestrator { request_id: Some("r".into()) };
    s.interactions.insert("old".into(), Interaction { system_card: None,
        attachments: vec![], id: "old".into(), scope, author: Author::Orchestrator { generation: 0 }, recipient: Recipient::User,
        body: "Yes, with R2".into(), blocking: false, subject: None,
        payload: InteractionPayload::Information { read_by: BTreeSet::new() }, revision: s.revision, order: s.revision,
        withdrawn: false, card: CardSpec::new(CardKind::Know, "Images are encrypted with R2"), clarification: None, snoozed_until: None, resurfaced_at_revision: None, shortened: false,
    });
    close(&mut s, "r", Some("Yes, with R2"), None);
    assert_eq!(the_card(&s, "r").id.0, "old");
}

fn planned(s: &mut DomainState, id: &str, request: &str, after: &[&str]) {
    ok(s, orchestrator(), Command::CreateTask { priority: Default::default(),
        plan_items: None, continues: None, task_id: id.into(), request_id: request.into(), title: format!("Task {id}"), agent_id: None,
        review_prs: false, dependencies: after.iter().map(|d| TaskId::from(*d)).collect(), stack: None,
        launch: Some(LaunchPlan::new("node", "/tmp/project")),
    });
}
fn announce(s: &mut DomainState) -> CommandOutcome {
    ok(s, Actor::System, Command::AnnounceRequestTasks)
}
fn tasks_cards(s: &DomainState, request: &str) -> Vec<(Interaction, TasksCard)> {
    let mut cards: Vec<_> = cards(s, request).into_iter()
        .filter(|i| i.id.0.starts_with(crate::request_outcome::TASKS_PREFIX))
        .map(|i| { let card = TasksCard::from_body(&i.body).unwrap(); (i, card) })
        .collect();
    cards.sort_by_key(|(i, _)| i.order);
    cards
}
fn ids(card: &TasksCard) -> Vec<&str> {
    card.tasks.iter().map(|t| t.id.as_str()).collect()
}

#[test]
fn the_tasks_a_turn_made_reach_the_user_on_one_card_in_the_order_they_run() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    planned(&mut s, "ship", "r", &[]);
    planned(&mut s, "design", "r", &[]);
    planned(&mut s, "docs", "r", &["design"]);
    planned(&mut s, "build", "r", &["design"]);
    ok(&mut s, orchestrator(), Command::SetDependencies { task_id: "ship".into(), dependencies: ["build".into(), "docs".into()].into(), stack: None, reason: None });
    ok(&mut s, orchestrator(), Command::SetPriority { task_id: "build".into(), priority: TaskPriority::High });
    ok(&mut s, orchestrator(), Command::SetPriority { task_id: "docs".into(), priority: TaskPriority::Low });
    let out = announce(&mut s);
    let [(interaction, card)] = tasks_cards(&s, "r").try_into().unwrap();
    assert_eq!(interaction.id.0, TasksCard::id("r", 1));
    assert_eq!((interaction.author.clone(), interaction.card.kind), (Author::System, CardKind::Know));
    assert_eq!(ids(&card), ["design", "build", "docs", "ship"]);
    assert_eq!(card.tasks[1].priority, TaskPriority::High);
    assert_eq!(interaction.card.effective_title(), "I created 4 tasks");
    assert_eq!(interaction.card.why, "First “Task design”; then “Task build” and “Task docs”, in parallel; then “Task ship”.");
    assert_eq!(card.task_line(3, alondra_core::text::Lang::Es), ("4.".into(), "Task ship · después de 2 y 3".into()));
    assert_eq!(card.task_line(1, alondra_core::text::Lang::En), ("2.".into(), "Task build · High priority · after 1".into()));
    assert!(notified(&out, &interaction));
}

#[test]
fn announcing_again_tells_nothing_new() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    planned(&mut s, "design", "r", &[]);
    announce(&mut s);
    assert!(s.unannounced_tasks().is_empty());
    let before = tasks_cards(&s, "r");
    let out = announce(&mut s);
    assert_eq!(tasks_cards(&s, "r"), before);
    assert!(!out.effects.iter().any(|e| matches!(e, DomainEffect::NotifyUser { .. })), "{:?}", out.effects);
    assert_eq!(before[0].0.card.effective_title(), "I created the task for your request");
}

#[test]
fn a_second_batch_names_only_its_new_tasks() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    planned(&mut s, "design", "r", &[]);
    announce(&mut s);
    planned(&mut s, "build", "r", &["design"]);
    planned(&mut s, "docs", "r", &[]);
    announce(&mut s);
    let cards = tasks_cards(&s, "r");
    assert_eq!(cards.len(), 2);
    let (interaction, card) = &cards[1];
    assert_eq!(interaction.id.0, TasksCard::id("r", 2));
    assert!(card.more);
    assert_eq!(ids(card), ["build", "docs"]);
    assert_eq!(interaction.card.effective_title(), "I created 2 more tasks");
    assert_eq!(card.task_line(0, alondra_core::text::Lang::Es).1, "Task build · después de «Task design»");
    assert_eq!(card.text(alondra_core::text::Lang::Es).0, "He creado 2 tareas más");
}

#[test]
fn schedules_nodes_messages_and_maintenance_get_no_tasks_card() {
    let mut s = state();
    asked(&mut s, orchestrator(), "own", false);
    asked(&mut s, user(), "maintenance", true);
    asked(&mut s, user(), "scheduled", false);
    s.requests.get_mut(&RequestId::from("scheduled")).unwrap().origin = RequestOrigin::Schedule;
    ok(&mut s, user(), Command::CreateRequest { request_id: "message".into(), body: "From Claude".into(), auto_merge: false, maintenance: false, message: true });
    ok(&mut s, orchestrator(), Command::TitleRequest { request_id: "message".into(), title: "From Claude".into() });
    s.requests.get_mut(&RequestId::from("own")).unwrap().origin = RequestOrigin::Node { agent_id: "n".into() };
    for request in ["own", "maintenance", "scheduled", "message"] {
        planned(&mut s, &format!("{request}-task"), request, &[]);
    }
    assert!(s.unannounced_tasks().is_empty());
    let out = announce(&mut s);
    assert!(s.interactions.is_empty(), "{:?}", s.interactions.keys().collect::<Vec<_>>());
    assert!(!out.effects.iter().any(|e| matches!(e, DomainEffect::NotifyUser { .. })));
}

#[test]
fn done_takes_the_place_of_an_unread_tasks_card() {
    for read in [false, true] {
        let mut s = state();
        asked(&mut s, user(), "r", false);
        planned(&mut s, "design", "r", &[]);
        announce(&mut s);
        let id = TasksCard::id("r", 1);
        if read {
            ok(&mut s, user(), Command::MarkRead { interaction_id: id.as_str().into() });
        }
        done(&mut s, "design", None);
        close(&mut s, "r", Some("The design is ready."), None);
        assert_eq!(s.interactions[&InteractionId::from(id.as_str())].withdrawn, !read);
        assert!(!s.interactions[&InteractionId::from(DoneCard::id("r").as_str())].withdrawn);
    }
}

#[test]
fn only_alondra_announces_tasks() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    planned(&mut s, "design", "r", &[]);
    for actor in [user(), orchestrator(), Actor::Agent { agent_id: "n".into() }] {
        let before = s.clone();
        assert_eq!(exec(&mut s, actor, Command::AnnounceRequestTasks).unwrap_err().code, "forbidden");
        assert_eq!(s, before);
    }
}

#[test]
fn tasks_the_daemon_finds_when_it_opens_count_as_told_without_a_card() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    planned(&mut s, "design", "r", &[]);
    let out = ok(&mut s, Actor::System, Command::AcknowledgeRequestTasks);
    assert!(!out.effects.iter().any(|e| matches!(e, DomainEffect::NotifyUser { .. })), "{:?}", out.effects);
    assert!(s.unannounced_tasks().is_empty());
    assert!(tasks_cards(&s, "r").iter().all(|(i, _)| i.withdrawn));
    planned(&mut s, "build", "r", &["design"]);
    announce(&mut s);
    let cards = tasks_cards(&s, "r");
    let (interaction, card) = cards.last().unwrap();
    assert!(!interaction.withdrawn);
    assert_eq!(ids(card), ["build"]);
    assert_eq!(interaction.card.effective_title(), "I created one more task for your request");
    assert_eq!(interaction.card.why, "It starts once “Task design” is done.");
}

#[test]
fn card_title_contract_request_answer_fields_are_checked_before_closing() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    let mut cases = Vec::new();
    for headline in ["x".repeat(91), "First\nSecond".into(), "First\rSecond".into(), String::new(), " ".into()] {
        cases.push(("headline", Some("Complete answer.".to_owned()), None, Some(headline)));
    }
    cases.push(("answer", Some(" ".into()), None, Some("Release result".into())));
    cases.push(("title", Some("Complete answer.".into()), Some(" ".into()), None));
    for (field, answer, title, headline) in cases {
        let error = exec(&mut s, orchestrator(), Command::CloseRequest { covered_by: vec![], outcome: Some(CloseOutcome::Answered),
            request_id: "r".into(), answer, title, headline, withdrawn: false, folded_into: None }).unwrap_err();
        assert_eq!(error.code, "invalid_input");
        assert_eq!(error.subject.as_deref(), Some(field));
        assert!(!s.requests[&"r".into()].closed, "a malformed {field} must not close the request");
    }
    let body = "# Release result\n\nKeep this authored heading.";
    close(&mut s, "r", Some(body), Some("Release result"));
    let card = the_card(&s, "r");
    assert_eq!(card.card.title.as_deref(), Some("Release result"));
    assert_eq!(card.card.content.as_ref().unwrap().body, body);
}

#[test]
fn card_title_contract_request_subject_bounds_metadata_without_changing_the_answer() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    let metadata = format!("{}\nSecond line", "Request metadata ".repeat(20));
    let body = "# A different heading\n\nKeep this answer literally.";
    ok(&mut s, orchestrator(), Command::CloseRequest { covered_by: vec![], outcome: Some(CloseOutcome::Answered),
        request_id: "r".into(), answer: Some(body.into()), title: Some(metadata.clone()), headline: None, withdrawn: false, folded_into: None });
    let card = the_card(&s, "r");
    let title = card.card.title.as_deref().unwrap();
    assert!(title.starts_with("Request metadata Request metadata"));
    assert!(title.chars().count() <= CardSpec::TITLE_MAX);
    assert!(!title.contains(['\n', '\r']));
    assert_eq!(card.card.content.as_ref().unwrap().body, body);
    assert_eq!(s.requests[&"r".into()].title.as_deref(), Some(metadata.as_str()));
}

fn fold(s: &mut DomainState, request: &str, task: &str) -> Result<CommandOutcome, DomainError> {
    exec(s, orchestrator(), Command::CloseRequest { covered_by: vec![], outcome: Some(CloseOutcome::Folded),
        request_id: request.into(), answer: Some("Task «Release an idle node» already does this.".into()), withdrawn: false, title: None,
        headline: Some("Added to an open task".into()), folded_into: Some(task.into()),
    })
}

#[test]
fn a_request_an_open_task_covers_closes_folded_into_it_without_a_task_of_its_own() {
    let mut s = state();
    asked(&mut s, user(), "r-idle", false);
    task(&mut s, "t-idle", "r-idle");
    asked(&mut s, user(), "r-waiting", false);
    let out = fold(&mut s, "r-waiting", "t-idle").unwrap();
    let request = &s.requests[&"r-waiting".into()];
    assert!(request.closed && !request.withdrawn);
    assert_eq!(request.folded_into, Some("t-idle".into()));
    assert!(s.tasks.values().all(|t| t.request_id != "r-waiting".into()));
    let card = the_card(&s, "r-waiting");
    assert_eq!(card.card.effective_title(), "Added to an open task");
    assert!(notified(&out, &card));
}

#[test]
fn folding_into_a_missing_or_finished_task_is_refused() {
    let mut s = state();
    asked(&mut s, user(), "r-idle", false);
    task(&mut s, "t-idle", "r-idle");
    done(&mut s, "t-idle", None);
    asked(&mut s, user(), "r-waiting", false);
    for (task, code) in [("t-nobody", "not_found"), ("t-idle", "fold_target_over")] {
        let error = fold(&mut s, "r-waiting", task).unwrap_err();
        assert_eq!((error.code.as_str(), error.subject.as_deref()), (code, Some("folded_into")));
    }
    assert!(!s.requests[&"r-waiting".into()].closed);
}

fn cover(s: &mut DomainState, request: &str, tasks: &[&str]) -> Result<CommandOutcome, DomainError> {
    exec(s, orchestrator(), Command::CloseRequest {
        request_id: request.into(), answer: Some("Task «Release an idle node» already did this.".into()), withdrawn: false, title: None,
        headline: Some("Already done".into()), folded_into: None, covered_by: tasks.iter().map(|task| (*task).into()).collect(),
        outcome: Some(CloseOutcome::Covered),
    })
}

/// A Request closed because Tasks that exist already did its work names them, and each must be a
/// Task Alondra knows: a finished or archived one counts, an id no Task has never does.
#[test]
fn a_request_covered_by_existing_tasks_names_them_and_a_made_up_one_is_refused() {
    let mut s = state();
    asked(&mut s, user(), "r-idle", false);
    task(&mut s, "t-idle", "r-idle");
    done(&mut s, "t-idle", None);
    s.tasks.get_mut(&"t-idle".into()).unwrap().archived = true;
    asked(&mut s, user(), "r-again", false);
    let error = cover(&mut s, "r-again", &["t-idle", "t-nobody"]).unwrap_err();
    assert_eq!((error.code.as_str(), error.subject.as_deref()), ("not_found", Some("covered_by")));
    assert!(error.message.contains("t-nobody"), "{}", error.message);
    assert!(!s.requests[&"r-again".into()].closed, "nothing closes on a made-up reference");
    cover(&mut s, "r-again", &["t-idle"]).unwrap();
    assert!(s.requests[&"r-again".into()].closed, "an archived, finished Task covers it");
    asked(&mut s, user(), "r-gone", false);
    let error = exec(&mut s, user(), Command::CloseRequest {
        request_id: "r-gone".into(), answer: None, withdrawn: true, title: None, headline: None, folded_into: None, covered_by: vec!["t-idle".into()],
        outcome: Some(CloseOutcome::Withdrawn),
    }).unwrap_err();
    assert_eq!((error.code.as_str(), error.subject.as_deref()), ("close_outcome_mismatch", Some("outcome")), "{error:?}");
}

/// The orchestrator may settle a Request of the user's itself, with no Task, but never in silence:
/// whatever the outcome, even withdrawn, its answer reaches the user on the Request's card.
#[test]
fn the_orchestrator_never_closes_a_request_of_the_user_without_an_answer_the_user_reads() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    let close = |answer: Option<&str>, outcome: CloseOutcome| Command::CloseRequest {
        request_id: "r".into(), answer: answer.map(Into::into), withdrawn: outcome == CloseOutcome::Withdrawn, title: None,
        headline: Some("It no longer applies".into()), folded_into: None, covered_by: vec![], outcome: Some(outcome),
    };
    for outcome in [CloseOutcome::Answered, CloseOutcome::Withdrawn] {
        let error = exec(&mut s, orchestrator(), close(None, outcome)).unwrap_err();
        assert_eq!((error.code.as_str(), error.subject.as_deref()), ("close_answer_required", Some("answer")), "{outcome:?}");
        assert!(!s.requests[&"r".into()].closed);
    }
    exec(&mut s, orchestrator(), close(Some("The flag was removed upstream, so there is nothing to change."), CloseOutcome::Withdrawn)).unwrap();
    let request = &s.requests[&"r".into()];
    assert!(request.closed && request.withdrawn);
    assert_eq!(the_card(&s, "r").card.effective_title(), "It no longer applies", "the user reads why on the Request's card");

    asked(&mut s, user(), "r-work", false);
    task(&mut s, "t-work", "r-work");
    done(&mut s, "t-work", None);
    let withdraw = |answer: Option<&str>| Command::CloseRequest {
        request_id: "r-work".into(), answer: answer.map(Into::into), withdrawn: true, title: None, headline: Some("Not needed after all".into()),
        folded_into: None, covered_by: vec![], outcome: Some(CloseOutcome::Withdrawn),
    };
    exec(&mut s, orchestrator(), withdraw(None)).unwrap();
    let error = exec(&mut s, orchestrator(), withdraw(Some("The design changed and this work no longer applies."))).unwrap_err();
    assert_eq!(error.code, "no_effect", "free text cannot replace a recorded task outcome");
    assert_eq!(the_card(&s, "r-work").card.effective_title(), "Request withdrawn");
    assert!(DoneCard::from_body(&the_card(&s, "r-work").body).unwrap().withdrawn);
}

/// The orchestrator always says what came of a Request it closes, and the domain checks it against
/// the Request: no outcome, or one the Request or the other fields contradict, closes nothing.
#[test]
fn the_orchestrator_closes_a_request_only_with_an_outcome_the_request_bears_out() {
    let mut s = state();
    asked(&mut s, user(), "r-idle", false);
    task(&mut s, "t-idle", "r-idle");
    asked(&mut s, user(), "r", false);
    let close = |outcome: Option<CloseOutcome>, withdrawn: bool, folded_into: Option<&str>, covered_by: &[&str]| Command::CloseRequest {
        request_id: "r".into(), answer: Some("Main is green".into()), withdrawn, title: None, headline: Some("Main is green".into()),
        folded_into: folded_into.map(Into::into), covered_by: covered_by.iter().map(|task| (*task).into()).collect(), outcome,
    };
    let refused = [
        (close(None, false, None, &[]), "close_outcome_required"),
        (close(Some(CloseOutcome::TasksEnded), false, None, &[]), "close_outcome_mismatch"),
        (close(Some(CloseOutcome::Covered), false, None, &[]), "close_outcome_mismatch"),
        (close(Some(CloseOutcome::Answered), false, None, &["t-idle"]), "close_outcome_mismatch"),
        (close(Some(CloseOutcome::Answered), false, Some("t-idle"), &[]), "close_outcome_mismatch"),
        (close(Some(CloseOutcome::Folded), false, None, &[]), "close_outcome_mismatch"),
        (close(Some(CloseOutcome::Answered), true, None, &[]), "close_outcome_mismatch"),
    ];
    for (command, code) in refused {
        let error = exec(&mut s, orchestrator(), command.clone()).unwrap_err();
        assert_eq!((error.code.as_str(), error.subject.as_deref()), (code, Some("outcome")), "{command:?}");
        assert!(!s.requests[&"r".into()].closed, "{command:?} closed it");
    }
    exec(&mut s, orchestrator(), close(Some(CloseOutcome::Answered), false, None, &[])).unwrap();
    assert!(s.requests[&"r".into()].closed);
    asked(&mut s, user(), "r-work", false);
    task(&mut s, "t-work", "r-work");
    done(&mut s, "t-work", None);
    let ended = |outcome| Command::CloseRequest {
        request_id: "r-work".into(), answer: Some("Shipped".into()), withdrawn: false, title: None, headline: None, folded_into: None, covered_by: vec![], outcome: Some(outcome),
    };
    let error = exec(&mut s, orchestrator(), ended(CloseOutcome::Answered)).unwrap_err();
    assert_eq!(error.code, "close_outcome_mismatch", "a Request with Tasks of its own closes as tasks_ended");
    exec(&mut s, orchestrator(), ended(CloseOutcome::TasksEnded)).unwrap();
    assert!(s.requests[&"r-work".into()].closed);
}

#[test]
fn a_request_with_its_own_tasks_cannot_be_folded() {
    let mut s = state();
    asked(&mut s, user(), "r-idle", false);
    task(&mut s, "t-idle", "r-idle");
    asked(&mut s, user(), "r-waiting", false);
    task(&mut s, "t-waiting", "r-waiting");
    cancel(&mut s, "t-waiting");
    let error = fold(&mut s, "r-waiting", "t-idle").unwrap_err();
    assert_eq!(error.code, "fold_request_has_tasks");
}

#[test]
fn a_withdrawn_request_folds_into_no_task() {
    let mut s = state();
    asked(&mut s, user(), "r-idle", false);
    task(&mut s, "t-idle", "r-idle");
    asked(&mut s, user(), "r-waiting", false);
    let error = exec(&mut s, user(), Command::CloseRequest { covered_by: vec![], outcome: None,
        request_id: "r-waiting".into(), answer: None, withdrawn: true, title: None, headline: None, folded_into: Some("t-idle".into()),
    }).unwrap_err();
    assert_eq!((error.code.as_str(), error.subject.as_deref()), ("invalid_input", Some("folded_into")));
}

#[test]
fn a_folded_request_gets_no_task_afterwards() {
    let mut s = state();
    asked(&mut s, user(), "r-idle", false);
    task(&mut s, "t-idle", "r-idle");
    asked(&mut s, user(), "r-waiting", false);
    fold(&mut s, "r-waiting", "t-idle").unwrap();
    let error = exec(&mut s, orchestrator(), Command::CreateTask { priority: Default::default(),
        plan_items: None, continues: None, task_id: "t-waiting".into(), request_id: "r-waiting".into(), title: "Waiting".into(), agent_id: None,
        review_prs: false, dependencies: BTreeSet::new(), stack: None, launch: Some(LaunchPlan::new("node", "/tmp/project")),
    }).unwrap_err();
    assert_eq!(error.code, "not_found");
}

#[test]
fn a_request_stored_before_folding_existed_reads_as_not_folded() {
    let old = serde_json::json!({"id": "r", "body": "Work", "closed": true});
    let request: Request = serde_json::from_value(old).unwrap();
    assert_eq!(request.folded_into, None);
    assert!(!serde_json::to_value(&request).unwrap().as_object().unwrap().contains_key("folded_into"));
}

fn new_batch(s: &mut DomainState, session: &str) {
    ok(s, Actor::System, Command::BindOrchestratorSession { session_id: session.into() });
}
fn another_task(s: &mut DomainState, id: &str, request: &str, continues: Option<&str>) -> Result<CommandOutcome, DomainError> {
    exec(s, orchestrator(), Command::CreateTask { priority: Default::default(),
        plan_items: None, continues: continues.map(Into::into), task_id: id.into(), request_id: request.into(), title: format!("Task {id}"), agent_id: None,
        review_prs: false, dependencies: BTreeSet::new(), stack: None, launch: Some(LaunchPlan::new("node", "/tmp/project")),
    })
}

#[test]
fn a_later_batch_never_gives_a_request_with_open_tasks_more_tasks() {
    let mut s = state();
    new_batch(&mut s, "batch-1");
    asked(&mut s, user(), "r", false);
    task(&mut s, "t-first", "r");
    new_batch(&mut s, "batch-2");
    let error = another_task(&mut s, "t-again", "r", None).unwrap_err();
    assert_eq!((error.code.as_str(), error.subject.as_deref()), ("request_has_tasks", Some("request_id")));
    assert!(!s.tasks.contains_key(&"t-again".into()));
}

#[test]
fn one_batch_splits_a_request_into_several_tasks() {
    let mut s = state();
    new_batch(&mut s, "batch-1");
    asked(&mut s, user(), "r", false);
    task(&mut s, "t-first", "r");
    another_task(&mut s, "t-second", "r", None).unwrap();
}

#[test]
fn a_later_batch_carries_on_a_task_or_follows_tasks_that_all_ended() {
    let mut s = state();
    new_batch(&mut s, "batch-1");
    asked(&mut s, user(), "r", false);
    task(&mut s, "t-first", "r");
    new_batch(&mut s, "batch-2");
    another_task(&mut s, "t-carry", "r", Some("t-first")).unwrap();
    asked(&mut s, user(), "r-ended", false);
    task(&mut s, "t-ended", "r-ended");
    new_batch(&mut s, "batch-3");
    done(&mut s, "t-ended", None);
    another_task(&mut s, "t-next", "r-ended", None).unwrap();
}

#[test]
fn a_task_stored_before_creation_was_recorded_reads_as_created_at_zero() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    task(&mut s, "t", "r");
    let mut stored = serde_json::to_value(&s.tasks[&"t".into()]).unwrap();
    stored.as_object_mut().unwrap().remove("created_revision");
    let task: Task = serde_json::from_value(stored).unwrap();
    assert_eq!(task.created_revision, 0);
}

#[test]
fn six_cancelled_card_tasks_cannot_report_unwritten_fixes() {
    let cases = [
        ("t-card-without-decision", "La tarjeta ya muestra el resultado sin pedir una decisión."),
        ("t-question-card-short-buttons", "Las opciones de las tarjetas de pregunta usan ahora etiquetas breves."),
        ("t-pr-registered-in-other-repo", "La tarea ha terminado: el PR ya se registra en el repositorio correcto."),
        ("t-cards-spanish-i18n-test", "Las tarjetas ya se muestran en español."),
        ("t-done-card-carries-result", "La tarea ha terminado: la tarjeta «Hecho» ya incluye el resultado."),
        ("t-question-card-not-review", "Las tarjetas de pregunta ya no se muestran como revisión."),
    ];
    let mut s = state();
    asked(&mut s, user(), "contracts", false);
    task(&mut s, "t-card-type-contracts", "contracts");
    let mut false_results = Vec::new();
    for (id, claim) in cases {
        asked(&mut s, user(), id, false);
        task(&mut s, id, id);
        ok(&mut s, orchestrator(), Command::CancelTask { task_id: id.into(), reason: None });
        close(&mut s, id, Some(claim), None);
        let card = the_card(&s, id);
        let result = DoneCard::from_body(&card.body).unwrap();
        if result.summary.as_deref().is_some_and(|summary| summary.contains(claim)) || card.card.why.contains(claim) {
            false_results.push(id);
        }
        assert!(result.tasks[0].cancelled);
        assert!(s.requests[&id.into()].answer.is_none());
    }
    assert!(false_results.is_empty(), "cancelled tasks published unwritten fixes: {false_results:?}");
}

#[test]
fn legacy_cancelled_outcomes_do_not_display_an_unverified_summary() {
    let body = serde_json::json!({
        "request_id": "r",
        "summary": "La tarea ha terminado: la tarjeta «Hecho» ya incluye el resultado.",
        "tasks": [{"id": "t", "title": "Mostrar el resultado", "cancelled": true, "pr": null}]
    }).to_string();
    let card = DoneCard::from_body(&body).unwrap();
    for lang in [alondra_core::text::Lang::En, alondra_core::text::Lang::Es] {
        let (_, why) = card.text(lang);
        assert!(!why.contains("La tarea ha terminado"));
    }
}

#[test]
fn grouped_cancellations_cannot_claim_unblocking_delivery_or_obsolete_work() {
    let cases = [
        ("request-done-8669f8d4", 1, "Ya no queda bloqueada"),
        ("request-done-99cc5300", 3, "Terminaron todas las tareas y el plan quedó entregado"),
        ("request-done-9ac15f0f", 1, "El arreglo está hecho, incluida la fila de espera de la cola de Bazel"),
    ];
    for (request, count, claim) in cases {
        let mut s = state();
        asked(&mut s, user(), request, false);
        for index in 0..count {
            let id = format!("{request}-{index}");
            task(&mut s, &id, request);
            if count == 3 && index == 0 {
                done(&mut s, &id, None);
            } else {
                ok(&mut s, orchestrator(), Command::CancelTask { task_id: id.into(), reason: None });
            }
        }
        close(&mut s, request, Some(claim), Some("Trabajo terminado"));
        let interaction = the_card(&s, request);
        let outcome = DoneCard::from_body(&interaction.body).unwrap();
        assert!(outcome.tasks.iter().any(|task| task.cancelled));
        assert!(outcome.summary.is_none());
        assert!(s.requests[&request.into()].answer.is_none());
        for lang in [alondra_core::text::Lang::En, alondra_core::text::Lang::Es] {
            let (title, body) = outcome.text(lang);
            assert!(!title.contains(claim));
            assert!(!body.contains(claim));
        }
        let mut legacy = outcome;
        legacy.summary = Some(claim.into());
        assert!(legacy.full_summary().is_none());
        for lang in [alondra_core::text::Lang::En, alondra_core::text::Lang::Es] {
            assert!(!legacy.text(lang).1.contains(claim));
        }
    }
}

fn absorb(source: &str, target: &str) -> Command {
    serde_json::from_value(serde_json::json!({
        "kind": "absorb_task", "task_id": source, "into_task": target
    })).unwrap()
}

#[test]
fn absorbed_requests_follow_the_receiving_task_instead_of_closing_as_done() {
    let ids = [
        "t-card-without-decision", "t-question-card-short-buttons", "t-pr-registered-in-other-repo",
        "t-cards-spanish-i18n-test", "t-done-card-carries-result", "t-question-card-not-review",
    ];
    let mut s = state();
    asked(&mut s, user(), "contracts", false);
    task(&mut s, "t-card-type-contracts", "contracts");
    s.tasks.get_mut(&TaskId::from("t-card-type-contracts")).unwrap().title = "Contratos de tipos de tarjeta".into();
    for id in ids {
        asked(&mut s, user(), id, false);
        task(&mut s, id, id);
        ok(&mut s, orchestrator(), absorb(id, "t-card-type-contracts"));
        assert!(!s.requests[&id.into()].closed);
        assert!(s.tasks[&id.into()].cancelled());
        let card = the_card(&s, id);
        let result = DoneCard::from_body(&card.body).unwrap();
        let (title, why) = result.text(alondra_core::text::Lang::Es);
        assert!(title.contains("continúa"), "{title}");
        assert!(why.contains("Contratos de tipos de tarjeta"), "{why}");
        let rendered = localized_outcome_text(&s, &card.id, alondra_core::text::Lang::Es);
        assert!(rendered.contains("El trabajo continúa en otra tarea"), "{rendered}");
        assert_eq!(result.tasks[0].absorbed_into.as_ref().unwrap().id, "t-card-type-contracts");
        assert!(!rendered.contains("Not done") && !rendered.contains("Still pending"), "{rendered}");
        let before = s.clone();
        let error = exec(&mut s, orchestrator(), Command::CloseRequest { covered_by: vec![], folded_into: None, outcome: Some(CloseOutcome::TasksEnded),
            request_id: id.into(), answer: Some("La tarea ha terminado y el arreglo está hecho.".into()),
            withdrawn: false, title: None, headline: None,
        }).unwrap_err();
        assert_eq!(error.code, "task_not_active");
        assert_eq!(s, before);
    }
    done(&mut s, "t-card-type-contracts", Some(1290));
    for id in ids {
        close(&mut s, id, Some("Invented result"), None);
        assert!(s.requests[&id.into()].closed);
        let latest = cards(&s, id).into_iter().filter(|i| !i.withdrawn).max_by_key(|i| i.order).unwrap();
        let result = DoneCard::from_body(&latest.body).unwrap();
        assert!(!result.summary.as_deref().unwrap_or("").contains("Invented result"));
        let (_, line) = DoneCard::task_line(&result.tasks[0], alondra_core::text::Lang::Es);
        assert!(line.contains("1290"), "{line}");
        assert!(line.contains("Contratos de tipos de tarjeta"), "{line}");
    }
}

fn localized_outcome_text(s: &DomainState, id: &InteractionId, lang: alondra_core::text::Lang) -> String {
    let card = DoneCard::from_body(&s.interactions[id].body).unwrap();
    let (title, body) = card.text(lang);
    let facts: Vec<_> = card.tasks.iter().map(|task| DoneCard::task_line(task, lang)).collect();
    serde_json::to_string(&(title, body, facts)).unwrap()
}

#[test]
fn request_outcomes_name_every_merged_pr_with_its_repository() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    task(&mut s, "t", "r");
    done(&mut s, "t", Some(1290));
    merged(&mut s, "t", 1291);
    s.tasks.get_mut(&TaskId::from("t")).unwrap().later_prs.push("pr-1290".into());
    s.pull_requests.get_mut(&PrId::from("pr-1291")).unwrap().repository = "owner/another-repo".into();
    close(&mut s, "r", Some("Invented result"), None);
    let result = DoneCard::from_body(&the_card(&s, "r").body).unwrap();
    let (_, value) = DoneCard::task_line(&result.tasks[0], alondra_core::text::Lang::Es);
    assert!(value.contains("github.com/owner/repo#1290"), "{value}");
    assert!(value.contains("github.com/owner/another-repo#1291"), "{value}");
    assert!(!result.summary.as_deref().unwrap_or("").contains("Invented result"));
}

#[test]
fn a_request_outcome_cannot_publish_a_title_or_body_inconsistent_with_its_state() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    task(&mut s, "t", "r");
    ok(&mut s, orchestrator(), Command::CancelTask { task_id: "t".into(), reason: None });
    close(&mut s, "r", None, None);
    let original = the_card(&s, "r");
    for change_title in [true, false] {
        let mut card = original.card.clone();
        card.system = Some(SystemCard::RequestDone);
        let mut body = DoneCard::from_body(&original.body).unwrap();
        if change_title {
            card.title = Some("Hecho".into());
        } else {
            body.summary = Some("El arreglo ya está hecho.".into());
        }
        let before = s.clone();
        let error = exec(&mut s, Actor::System, Command::PublishInformation {
            interaction_id: "forged-outcome".into(), scope: original.scope.clone(), recipient: Recipient::User,
            attachments: vec![], body: body.to_body(), card,
        }).unwrap_err();
        assert_eq!(error.code, "request_outcome_mismatch");
        assert_eq!(s, before);
    }
}

#[test]
fn absorptions_reject_missing_targets_self_reference_and_reopening_the_source() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    task(&mut s, "a", "r");
    task(&mut s, "b", "r");
    for command in [absorb("a", "a"), absorb("a", "missing")] {
        let before = s.clone();
        assert!(exec(&mut s, orchestrator(), command).is_err());
        assert_eq!(s, before);
    }
    ok(&mut s, orchestrator(), absorb("a", "b"));
    for command in [absorb("b", "a"), Command::ReopenTask { task_id: "a".into() }] {
        let before = s.clone();
        assert!(exec(&mut s, orchestrator(), command).is_err());
        assert_eq!(s, before);
    }
    let encoded = serde_json::to_value(&s).unwrap();
    let restored: DomainState = serde_json::from_value(encoded.clone()).unwrap();
    assert_eq!(restored.task_absorptions.get(&TaskId::from("a")), Some(&TaskId::from("b")));
    let mut older = encoded;
    older.as_object_mut().unwrap().remove("task_absorptions");
    let restored: DomainState = serde_json::from_value(older).unwrap();
    assert!(restored.task_absorptions.is_empty());
}

#[test]
fn a_cancelled_receiving_task_never_completes_the_absorbed_work() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    task(&mut s, "a", "r");
    asked(&mut s, user(), "receiver", false);
    task(&mut s, "b", "receiver");
    ok(&mut s, orchestrator(), absorb("a", "b"));
    ok(&mut s, orchestrator(), Command::CancelTask { task_id: "b".into(), reason: None });
    close(&mut s, "r", Some("El arreglo está hecho."), None);
    let card = cards(&s, "r").into_iter().filter(|i| !i.withdrawn).max_by_key(|i| i.order).unwrap();
    let body = DoneCard::from_body(&card.body).unwrap();
    assert!(body.tasks[0].cancelled);
    assert!(body.summary.is_none());
    assert_eq!(body.text(alondra_core::text::Lang::Es),
        ("No se hizo: se canceló su tarea".into(), "No se terminó nada de ella.".into()));
}

#[test]
fn mixed_absorbed_and_original_work_never_calls_a_pending_task_done() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    task(&mut s, "a", "r");
    task(&mut s, "b", "r");
    asked(&mut s, user(), "receiver", false);
    task(&mut s, "c", "receiver");
    ok(&mut s, orchestrator(), absorb("a", "c"));
    let result = DoneCard::from_body(&the_card(&s, "r").body).unwrap();
    let sibling = result.tasks.iter().find(|task| task.id == "b").unwrap();
    assert_eq!(DoneCard::task_line(sibling, alondra_core::text::Lang::Es).0, "Pendiente");
    let (title, why) = result.text(alondra_core::text::Lang::Es);
    assert_eq!(title, "El trabajo sigue pendiente");
    assert!(why.contains("Task b") && why.contains("Task c"), "{why}");
    done(&mut s, "c", None);
    let latest = cards(&s, "r").into_iter().filter(|i| !i.withdrawn).max_by_key(|i| i.order).unwrap();
    let result = DoneCard::from_body(&latest.body).unwrap();
    let (_, why) = result.text(alondra_core::text::Lang::Es);
    assert!(why.contains("Task b"), "{why}");
    assert!(!why.contains("en ."), "{why}");
}

#[test]
fn absorbed_work_waits_for_every_continuation_not_just_the_first_one() {
    let mut s = state();
    asked(&mut s, user(), "original", false);
    task(&mut s, "a", "original");
    asked(&mut s, user(), "receiver", false);
    task(&mut s, "b", "receiver");
    ok(&mut s, orchestrator(), absorb("a", "b"));
    for id in ["c", "d"] {
        ok(&mut s, orchestrator(), Command::CreateTask { priority: Default::default(),
            task_id: id.into(), request_id: "receiver".into(), title: id.into(), continues: Some("b".into()),
            plan_items: None, agent_id: None, review_prs: false, dependencies: BTreeSet::new(), stack: None,
            launch: Some(LaunchPlan::new("node", "/tmp/project")),
        });
    }
    ok(&mut s, orchestrator(), Command::CancelTask { task_id: "b".into(), reason: None });
    done(&mut s, "c", None);
    let before = s.clone();
    let error = exec(&mut s, orchestrator(), Command::CloseRequest { covered_by: vec![], folded_into: None, outcome: Some(CloseOutcome::TasksEnded),
        request_id: "original".into(), answer: None, withdrawn: false, title: None, headline: None,
    }).unwrap_err();
    assert_eq!(error.code, "task_not_active");
    assert_eq!(s, before);
    done(&mut s, "d", None);
    close(&mut s, "original", None, None);
    assert!(s.requests[&"original".into()].closed);
}

#[test]
fn reopening_receiving_work_makes_a_closed_absorbed_request_pending_again() {
    let mut s = state();
    asked(&mut s, user(), "original", false);
    task(&mut s, "a", "original");
    asked(&mut s, user(), "receiver", false);
    task(&mut s, "b", "receiver");
    ok(&mut s, orchestrator(), absorb("a", "b"));
    done(&mut s, "b", None);
    close(&mut s, "original", None, None);
    assert!(s.requests[&"original".into()].closed);
    ok(&mut s, user(), Command::ReopenTask { task_id: "b".into() });
    assert!(!s.requests[&"original".into()].closed);
    assert!(s.requests[&"original".into()].answer.is_none());
    let card = cards(&s, "original").into_iter().filter(|i| !i.withdrawn).max_by_key(|i| i.order).unwrap();
    assert!(DoneCard::from_body(&card.body).unwrap().tasks[0].pending);
    let node: AgentId = "second-node".into();
    ok(&mut s, Actor::System, Command::RegisterAgent { agent_id: node.clone(), name: "node".into(), at: 0 });
    ok(&mut s, orchestrator(), Command::AssignTask { task_id: "b".into(), agent_id: node.clone(), model: None });
    ok(&mut s, Actor::Agent { agent_id: node }, Command::PresentResult {
        task_id: "b".into(), interaction_id: "second-result".into(), body: "Updated result".into(),
        targets: text(), is_final: true, nothing_to_review: false, attachments: vec![], checklist: vec![],
        card: CardSpec::delivery("Review the updated result", &text(), true),
    });
    ok(&mut s, user(), Command::AcceptDelivery { presentation_id: "second-result".into(), targets: text() });
    ok(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "b".into(), end: NodeEnd::Closed, agent_id: None });
    close(&mut s, "original", None, None);
    assert!(s.requests[&"original".into()].closed);
}

#[test]
fn an_active_original_task_stays_pending_after_its_continuation_finishes() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    task(&mut s, "a", "r");
    task(&mut s, "b", "r");
    asked(&mut s, user(), "receiver", false);
    task(&mut s, "z", "receiver");
    ok(&mut s, orchestrator(), absorb("a", "z"));
    ok(&mut s, orchestrator(), Command::CreateTask { priority: Default::default(),
        task_id: "c".into(), request_id: "r".into(), title: "Continuation".into(), continues: Some("b".into()),
        plan_items: None, agent_id: None, review_prs: false, dependencies: BTreeSet::new(), stack: None,
        launch: Some(LaunchPlan::new("node", "/tmp/project")),
    });
    done(&mut s, "c", None);
    done(&mut s, "z", None);
    let card = cards(&s, "r").into_iter().filter(|i| !i.withdrawn).max_by_key(|i| i.order).unwrap();
    let result = DoneCard::from_body(&card.body).unwrap();
    assert!(result.tasks.iter().any(|task| task.id == "b" && task.pending));
    assert_eq!(result.text(alondra_core::text::Lang::Es).0, "El trabajo sigue pendiente");
    assert_eq!(result.tasks.iter().filter(|task| task.id == "c").count(), 1);
}

#[test]
fn two_sources_absorbed_into_one_task_keep_both_sources_and_one_delivery_summary() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    for id in ["a", "b"] { task(&mut s, id, "r"); }
    asked(&mut s, user(), "receiver", false);
    task(&mut s, "c", "receiver");
    for id in ["a", "b"] { ok(&mut s, orchestrator(), absorb(id, "c")); }
    done(&mut s, "c", None);
    close(&mut s, "r", None, None);
    let card = cards(&s, "r").into_iter().filter(|i| !i.withdrawn).max_by_key(|i| i.order).unwrap();
    let result = DoneCard::from_body(&card.body).unwrap();
    let sources: BTreeSet<_> = result.tasks.iter().map(|task| task.id.as_str()).collect();
    assert_eq!(sources, BTreeSet::from(["a", "b"]));
    assert_eq!(result.summary.as_deref().unwrap().matches("The design").count(), 1);
}

#[test]
fn withdrawing_a_request_with_cancelled_tasks_cannot_publish_a_fabricated_fix() {
    let mut s = state();
    asked(&mut s, user(), "r", false);
    task(&mut s, "t", "r");
    ok(&mut s, orchestrator(), Command::CancelTask { task_id: "t".into(), reason: None });
    ok(&mut s, orchestrator(), Command::CloseRequest {
        request_id: "r".into(), answer: Some("El arreglo ya está hecho".into()), headline: Some("Hecho".into()),
        withdrawn: true, outcome: Some(CloseOutcome::Withdrawn), title: None, folded_into: None, covered_by: vec![],
    });
    let card = the_card(&s, "r");
    let outcome = DoneCard::from_body(&card.body).unwrap();
    assert!(outcome.withdrawn && outcome.tasks[0].cancelled);
    assert_eq!(outcome.text(alondra_core::text::Lang::Es).0, "Petición retirada");
    assert!(!card.body.contains("El arreglo ya está hecho"));
    assert!(s.requests[&"r".into()].answer.is_none());
}
