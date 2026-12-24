//! What a node is told, and the facts of a session that end with it. A message Alondra writes for
//! an Agent reaches it as the text `render` makes; the session's end revokes its bearer; a node
//! whose turn ended without a result or a question is a case for the orchestrator.
use alondra_engine_ports::Runtime;

use crate::domain_store::OutboxMessage;
use crate::gate::GateOf as _;
use crate::live::LiveOf as _;
use alondra_domain_model::{
    AgentId, Author, DomainState, InteractionId, InteractionPayload, Recipient, Scope, SuggestionDecision, Task, TaskId,
    TaskState,
};
use anyhow::Result;

/// The bearer of a session that ended is revoked. Its settings file goes with it unless the Agent
/// still has work: then `claude respawn` finds the file it passes again.
pub fn session_ended(domain: &dyn Runtime, agent: &AgentId) -> Result<()> {
    domain.revoke_agent(&agent.0)?;
    if crate::node_exit::has_open_task(domain, &agent.0) {
        crate::domain_sessions::suspend_for(domain.home(), agent)
    } else {
        crate::domain_sessions::remove_for(domain.home(), agent)
    }
}

/// Turn ends Alondra holds back in a row for one Task before it lets the turn end; the stopped
/// node is then a case for the orchestrator (`start_failures`), never a card for the user.
pub(crate) const STOP_BLOCKS: u32 = 3;

fn driven_by_user(domain: &dyn Runtime, agent_id: &AgentId) -> bool {
    !crate::reports(domain).is_node(domain, &agent_id.0) || domain.live().node(&agent_id.0).is_some_and(|node| node.attached)
}

/// The node machine paused the node (the Mac, its own `wait_for_machine`, Alondra's pacing of
/// usage, the user, an API error's retry): the one stop that is not Alondra's to undo, and it ends
/// with the resume whoever writes to the node then. What the node says of itself, such as a
/// budget it thinks is spent, is no pause.
fn paused(state: &DomainState, agent_id: &AgentId) -> bool {
    state.node_pause(agent_id).is_some()
}

/// The node of an open Task ended its turn with nothing running that will wake it, neither a
/// result nor a question: whether Alondra still sends it back (`Some(true)`) or its cap was
/// reached (`Some(false)`). A node the user drives, one the node machine
/// paused, one waiting on a card, one whose session stopped mid-turn (restarted by
/// `node_revival`) and one that is not connected are not stopped this way. One Claude Code shows
/// blocked waits on the user in a terminal nobody reads, whatever turn its mod last reported: it
/// is sent back too, so it asks through a card.
/// `stop_blocks` reads the count kept for a Task, so a caller holding the store can answer.
pub(crate) fn stopped_without_delivering(domain: &dyn Runtime, state: &DomainState, agent_id: &AgentId,
    stop_blocks: impl Fn(&TaskId) -> Option<(u32, i64)>) -> Option<bool> {
    let session = agent_id.0.as_str();
    let idle = crate::reports(domain).session(domain, session).is_some_and(|reported| reported.connection.is_some()
        && reported.tool.is_none() && (reported.background.is_empty() || reported.work_gone())
        && (reported.job.as_ref().is_some_and(|job| job.phase == crate::job_state::Phase::Blocked)
            || reported.working_since.is_none() && reported.halt().is_none()));
    if !idle || driven_by_user(domain, agent_id) || paused(state, agent_id)
        || domain.live().is_closed(session) || domain.gate().paused(session).is_some()
        || crate::domain_holds::waits_on_user(state, session)
    {
        return None;
    }
    let (task, marker) = undelivered_task(state, agent_id)?;
    Some(!stop_blocks(&task.id).is_some_and(|(blocks, previous)| previous == marker && blocks >= STOP_BLOCKS))
}

/// The agent's open Task that has neither a result for the user nor an open question from it,
/// with the order of its latest card, which starts the count of held-back turn ends again.
fn undelivered_task<'a>(state: &'a DomainState, agent_id: &AgentId) -> Option<(&'a Task, i64)> {
    let task = state.tasks.values().find(|task| task.agent_id.as_ref() == Some(agent_id)
        && matches!(task.state, TaskState::NotStarted | TaskState::Running)
        && (task.final_presentation.is_none() || state.task_handed_back(&task.id).is_some() || state.undelivered_pr(task).is_some()))?;
    let scope = Scope::Task { task_id: task.id.clone() };
    let author = Author::Agent { agent_id: agent_id.clone() };
    let mine = || state.interactions.values().filter(|card| card.scope == scope && card.author == author);
    if mine().any(|card| !card.withdrawn && matches!(card.payload,
        InteractionPayload::Question { answer: None, .. } | InteractionPayload::ActionRequest { answer: None, .. }))
    {
        return None;
    }
    let marker = mine().filter(|card| !matches!(card.payload, InteractionPayload::Information { .. }))
        .map(|card| card.order as i64).max().unwrap_or(0);
    Some((task, marker))
}

/// The user's answer to a card reaches the session as the user's own words, which Claude Code
/// shows as they are: anything else it wraps in a plugin notice of about 40 tokens.
pub fn from_user(state: &DomainState, message: &OutboxMessage) -> bool {
    let Some(state) = with_card_of(state, message) else { return false };
    message.interaction_id.as_ref()
        .and_then(|id| state.interactions.get(&InteractionId(id.clone())))
        .is_some_and(|interaction| matches!(interaction.recipient, Recipient::User) && matches!(&interaction.payload,
            InteractionPayload::Question { answer: Some(_), .. } | InteractionPayload::ActionRequest { answer: Some(_), .. }))
}

/// `state` with the card `message` is about in memory, read back from disk when its ended task
/// let go of it; none when the store cannot read it.
fn with_card_of<'a>(state: &'a DomainState, message: &OutboxMessage) -> Option<std::borrow::Cow<'a, DomainState>> {
    match message.interaction_id.as_ref() {
        Some(id) => state.with_card(&InteractionId(id.clone())).ok(),
        None => Some(std::borrow::Cow::Borrowed(state)),
    }
}

const QUESTION_LABEL_LIMIT: usize = 80;

/// The asker already holds the whole question; its first words are enough to tell it apart.
fn question_label(question: &str) -> String {
    let line = question.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    match line.char_indices().nth(QUESTION_LABEL_LIMIT) {
        Some((end, _)) => format!("{}…", line[..end].trim_end()),
        None if line.len() < question.trim().len() => format!("{line}…"),
        None => line.to_owned(),
    }
}

/// What was answered to each of the cards asked together, in the order asked: the node is given
/// them all at once, when the last is in, each naming its card.
fn grouped_answers(home: &std::path::Path, state: &DomainState, interaction: &alondra_domain_model::Interaction) -> String {
    let lines: Vec<String> = state.group_members(interaction).into_iter().enumerate().map(|(index, member)| {
        let said = alondra_domain_model::answer_said_at(member, Some(home)).unwrap_or_default();
        format!("{}. {} (card {}) → {said}", index + 1, member.card.effective_title(), member.id)
    }).collect();
    format!("{} answered your {} cards:\n{}{}", answerer(interaction), lines.len(), lines.join("\n"), attribution(interaction))
}

/// Only a card's recipient can answer it, so the recipient says who did.
fn answerer(interaction: &alondra_domain_model::Interaction) -> &'static str {
    match interaction.recipient {
        Recipient::User => "The user",
        Recipient::Orchestrator => "The orchestrator",
        Recipient::Agent { .. } => "Another node",
    }
}

/// An orchestrator's answer may repeat what it believes the user decided; the node must not pass
/// that on as a decision of the user.
fn attribution(interaction: &alondra_domain_model::Interaction) -> &'static str {
    match interaction.recipient {
        Recipient::Orchestrator => "\nThis is the orchestrator's answer, not a decision of the user: never present it as theirs.",
        Recipient::User | Recipient::Agent { .. } => "",
    }
}

/// What the node that suggested something reads of the orchestrator's decision.
fn settled_text(decision: &SuggestionDecision) -> String {
    let note = |note: Option<&str>| note.map(|note| format!(" {}", note.trim())).unwrap_or_default();
    match decision {
        SuggestionDecision::NewTask { task_id, title, note: n, .. } =>
            format!("The orchestrator settled your suggestion: it is a new task, «{title}» ({task_id}), already created.{}", note(n.as_deref())),
        SuggestionDecision::CurrentTask { note: n } =>
            format!("The orchestrator settled your suggestion: it is part of your plan, do it in this task.{}", note(Some(n))),
        SuggestionDecision::Discard { reason } =>
            format!("The orchestrator settled your suggestion: discarded.{}", note(Some(reason))),
    }
}

/// Producer-facing delivery contains only the message written for the Agent.
/// Delivery identity, interaction data and authorization remain in Alondra.
pub fn render(home: &std::path::Path, state: &DomainState, message: &OutboxMessage) -> String {
    let Some(whole) = with_card_of(state, message) else { return message.message.clone() };
    let state: &DomainState = &whole;
    let interaction = message.interaction_id.as_ref()
        .and_then(|id| state.interactions.get(&InteractionId(id.clone())));
    let Some(interaction) = interaction else { return message.message.clone() };
    let (options, answer) = match &interaction.payload {
        InteractionPayload::Question { options, answer } | InteractionPayload::ActionRequest { options, answer } => (options, answer),
        InteractionPayload::Delivery { .. } => return message.message.clone(),
        InteractionPayload::Information { .. } if matches!(interaction.recipient, Recipient::Orchestrator) => return interaction.body.clone(),
        InteractionPayload::Information { .. } => return message.message.clone(),
    };
    let Some(answer) = answer else {
        let mut text = interaction.body.clone();
        let labels: Vec<String> = options.iter().map(|option| format!("{} ({})", option.label, option.id)).collect();
        if !labels.is_empty() {
            text.push_str(&format!("\nOptions: {}.", labels.join(", ")));
        }
        if interaction.card.kind == alondra_domain_model::CardKind::Propose {
            text.push_str(&format!("\nSettle it with settle_suggestion(\"{}\", decision: new_task, current_task or discard).", interaction.id));
        } else if matches!(interaction.recipient, Recipient::Agent { .. } | Recipient::Orchestrator) && !alondra_domain_model::is_stall_case(interaction) {
            text.push_str(&format!("\nAnswer with answer_question(\"{}\", option: \"<option_id>\").", interaction.id));
        }
        return text;
    };
    if let Some(decision) = &answer.decision {
        return settled_text(decision);
    }
    if interaction.card.group.is_some() {
        return grouped_answers(home, state, interaction);
    }
    let said = alondra_domain_model::answer_said_at(interaction, Some(home)).unwrap_or_default();
    match &interaction.author {
        Author::Orchestrator { .. } => {
            let question = question_label(&interaction.body);
            let request_title = match &interaction.scope {
                Scope::Orchestrator { request_id: Some(request_id) } => state.requests.get(request_id)
                    .map(|request| request.title.as_deref().unwrap_or(&request.body)),
                Scope::Task { task_id } => state.tasks.get(task_id)
                    .and_then(|task| state.requests.get(&task.request_id))
                    .map(|request| request.title.as_deref().unwrap_or(&request.body)),
                _ => None,
            };
            match request_title {
                Some(title) => format!("About \"{question}\" (card {}, request \"{}\"): {said}", interaction.id.0, title.trim()),
                None => format!("About \"{question}\" (card {}): {said}", interaction.id.0),
            }
        }
        Author::Agent { .. } if matches!(interaction.recipient, Recipient::Orchestrator) =>
            format!("{} answered your card {} ({}): {said}{}", answerer(interaction), interaction.id, interaction.card.effective_title(), attribution(interaction)),
        Author::Agent { .. } => {
            let judged = state.judgment_told(interaction).map(|told| format!("\n{told}")).unwrap_or_default();
            format!("Answer to your card {} ({}): {said}{judged}", interaction.id, interaction.card.effective_title())
        }
        _ => said,
    }
}

#[cfg(test)]
#[path = "domain_transport/fixtures.rs"]
pub mod fixtures;

#[cfg(test)]
mod tests {
    use alondra_engine_live::node_reports::ReportsOf as _;
    use super::*;
    use alondra_domain_model::*;
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Arc;
    use super::fixtures::*;

    /// An Agent with a Task, a question and the User's answer queued for it.
    fn answered_question(domain: &Arc<dyn Runtime>, agent: &str) {
        answered_question_with(domain, agent, vec![]);
    }

    fn answered_question_with(domain: &Arc<dyn Runtime>, agent: &str, attachments: Vec<alondra_domain_model::AttachmentRef>) {
        domain.reports().loaded_in(agent);
        command(domain, Actor::System, &format!("register-{agent}"), Command::RegisterAgent {
            agent_id: agent.into(), name: agent.into(), at: 0
        });
        command(domain, Actor::User { user_id: "u".into() }, &format!("request-{agent}"),
            Command::CreateRequest { request_id: format!("request-{agent}").into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false });
        command(domain, Actor::Orchestrator { generation: 0 }, &format!("task-{agent}"), Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: format!("task-{agent}").into(), request_id: format!("request-{agent}").into(),
            title: "Task".into(), agent_id: Some(agent.into()), review_prs: false,
            dependencies: BTreeSet::new(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
        });
        command(domain, Actor::Agent { agent_id: agent.into() }, &format!("question-{agent}"), Command::AskQuestion {
            attachments: vec![], interaction_id: format!("question-{agent}").into(),
            scope: Scope::Task { task_id: format!("task-{agent}").into() }, recipient: Recipient::User,
            body: "Choose".into(), blocking: true,
            options: vec![QuestionOption { id: "yes".into(), label: "Yes".into(), description: None }], card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Provide, "Answer the question"),
        });
        command(domain, Actor::User { user_id: "u".into() }, &format!("answer-{agent}"), Command::AnswerQuestion {
            attachments, interaction_id: format!("question-{agent}").into(),
            option_id: "yes".into(), inputs: Default::default(),
        });
    }

    fn agent_outbox(domain: &Arc<dyn Runtime>, agent: &str) -> Vec<(i64, String)> {
        domain.store().lock().unwrap().pending_messages().unwrap().into_iter()
            .filter(|m| m.agent_id.as_deref() == Some(agent))
            .map(|m| (m.id, m.state)).collect()
    }

    #[test]
    fn answered_question_delivery_contains_only_the_users_answer() {
        let fixture = Fixture::new();
        let domain = fixture.open();
        answered_question(&domain, "agent-a");
        let state = domain.state();
        let message = domain.store().lock().unwrap().pending_messages().unwrap().into_iter()
            .find(|message| message.interaction_id.as_deref() == Some("question-agent-a"))
            .unwrap();
        let rendered = render(domain.home(), &state, &message);
        assert_eq!(rendered, "Answer to your card question-agent-a (Answer the question): Yes.");
        assert!(!rendered.contains("data_epoch"));
        assert!(!rendered.contains("protocol"));
    }

    #[test]
    fn an_orchestrator_can_answer_a_node_question_from_the_delivered_text() {
        let fixture = Fixture::new();
        let domain = fixture.open();
        command(&domain, Actor::System, "register", Command::RegisterAgent {
            agent_id: "agent-a".into(), name: "Agent A".into(), at: 0
        });
        command(&domain, Actor::User { user_id: "u".into() }, "request", Command::CreateRequest {
            request_id: "request".into(), body: "Build a widget".into(), auto_merge: false, maintenance: false, message: false,
        });
        command(&domain, Actor::Orchestrator { generation: 0 }, "task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "task".into(), request_id: "request".into(), title: "Widget".into(),
            agent_id: Some("agent-a".into()), review_prs: false, dependencies: BTreeSet::new(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
        });
        command(&domain, Actor::Agent { agent_id: "agent-a".into() }, "question", Command::AskQuestion {
            attachments: vec![], interaction_id: "question-1".into(), scope: Scope::Task { task_id: "task".into() },
            recipient: Recipient::Orchestrator, body: "Which API should I use?".into(), blocking: true,
            options: vec![QuestionOption { id: "new_api".into(), label: "New API".into(), description: None }], card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Provide, "Answer the question"),
        });
        let state = domain.state();
        let message = domain.store().lock().unwrap().pending_messages().unwrap().into_iter()
            .find(|message| message.interaction_id.as_deref() == Some("question-1")).unwrap();
        let delivered = render(domain.home(), &state, &message);
        assert!(delivered.contains("Which API should I use?"), "{delivered}");
        assert!(delivered.contains("New API (new_api)"), "{delivered}");
        let parse_answer = |text: &str| {
            let id = text.split_once("Answer with answer_question(\"")?.1.split_once('"')?.0;
            let option = text.split_once("New API (")?.1.split_once(')')?.0;
            Some((id.to_owned(), option.to_owned()))
        };
        assert!(parse_answer(&delivered.replace("Answer with answer_question", "Omitted")).is_none(),
            "without the invocation line the recipient cannot recover the interaction ID");
        let (interaction_id, option_id) = parse_answer(&delivered).unwrap();
        command(&domain, Actor::Orchestrator { generation: 0 }, "answer", Command::AnswerQuestion {
            attachments: vec![], interaction_id: interaction_id.into(), option_id, inputs: Default::default(),
        });
        assert!(matches!(&domain.state().interactions[&"question-1".into()].payload,
            InteractionPayload::Question { answer: Some(_), .. }));
    }

    #[test]
    fn answers_always_name_their_card_and_the_orchestrators_request() {
        let fixture = Fixture::new();
        let domain = fixture.open();
        answered_question(&domain, "agent-a");
        command(&domain, Actor::Agent { agent_id: "agent-a".into() }, "another-question", Command::AskQuestion {
            attachments: vec![], interaction_id: "another-question".into(),
            scope: Scope::Task { task_id: "task-agent-a".into() }, recipient: Recipient::User,
            body: "Second choice?".into(), blocking: true,
            options: vec![QuestionOption { id: "yes".into(), label: "Yes".into(), description: None }], card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Provide, "Answer the question"),
        });
        let state = domain.state();
        let message = domain.store().lock().unwrap().pending_messages().unwrap().into_iter()
            .find(|message| message.interaction_id.as_deref() == Some("question-agent-a")).unwrap();
        assert_eq!(render(domain.home(), &state, &message), "Answer to your card question-agent-a (Answer the question): Yes.");

        command(&domain, Actor::Orchestrator { generation: 0 }, "orchestrator-question", Command::AskQuestion {
            attachments: vec![], interaction_id: "orchestrator-question".into(),
            scope: Scope::Orchestrator { request_id: Some("request-agent-a".into()) },
            recipient: Recipient::User, body: "Ship this?".into(), blocking: true,
            options: vec![QuestionOption { id: "yes".into(), label: "Yes".into(), description: None }], card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Provide, "Answer the question"),
        });
        command(&domain, Actor::User { user_id: "u".into() }, "orchestrator-answer", Command::AnswerQuestion {
            attachments: vec![], interaction_id: "orchestrator-question".into(),
            option_id: "yes".into(), inputs: Default::default(),
        });
        let state = domain.state();
        let message = domain.store().lock().unwrap().pending_messages().unwrap().into_iter()
            .find(|message| message.interaction_id.as_deref() == Some("orchestrator-question")
                && message.recipient_kind == "orchestrator").unwrap();
        assert_eq!(render(domain.home(), &state, &message), "About \"Ship this?\" (card orchestrator-question, request \"Work\"): Yes.");
    }

    /// The user answers a node's card with a screenshot: the node works in its own folder, so it is
    /// told the path the file opens at, not one relative to Alondra's folder.
    #[test]
    fn a_card_answers_attached_file_reaches_the_node_by_a_path_it_can_open() {
        let fixture = Fixture::new();
        let domain = fixture.open();
        answered_question_with(&domain, "agent-a", vec![alondra_domain_model::AttachmentRef {
            id: "att-1".into(), name: "shot.png".into(), content_digest: "d".repeat(64),
            content_reference: "files/uploads/att-1/shot.png".into(), bytes: 3 }]);
        let message = outbox_message(&domain, "question-agent-a", "agent");
        let told = render(domain.home(), &domain.state(), &message);
        let path = domain.home().join("files/uploads/att-1/shot.png");
        assert!(told.contains(&format!("“shot.png” at {}", path.display())), "{told}");
    }

    #[test]
    fn a_users_option_and_text_reach_the_node_as_plain_language() {
        let fixture = Fixture::new();
        let domain = fixture.open();
        command(&domain, Actor::System, "register", Command::RegisterAgent {
            agent_id: "agent-a".into(), name: "Agent A".into(), at: 0
        });
        command(&domain, Actor::User { user_id: "u".into() }, "request", Command::CreateRequest {
            request_id: "request".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false,
        });
        command(&domain, Actor::Orchestrator { generation: 0 }, "task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "task".into(), request_id: "request".into(), title: "Task".into(),
            agent_id: Some("agent-a".into()), review_prs: false, dependencies: BTreeSet::new(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
        });
        command(&domain, Actor::Agent { agent_id: "agent-a".into() }, "question", Command::AskQuestion {
            attachments: vec![], interaction_id: "question".into(), scope: Scope::Task { task_id: "task".into() },
            recipient: Recipient::User, body: "Which approach?".into(), blocking: true,
            options: vec![QuestionOption { id: "new".into(), label: "New API".into(), description: None }], card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Provide, "Answer the question"),
        });
        command(&domain, Actor::User { user_id: "u".into() }, "answer", Command::AnswerQuestion {
            attachments: vec![], interaction_id: "question".into(), option_id: "new".into(),
            inputs: BTreeMap::from([("text".into(), InputValue::Text("Keep the old response format".into()))]),
        });
        let state = domain.state();
        let message = domain.store().lock().unwrap().pending_messages().unwrap().into_iter()
            .find(|message| message.interaction_id.as_deref() == Some("question")
                && message.recipient_kind == "agent").unwrap();
        assert_eq!(render(domain.home(), &state, &message), "Answer to your card question (Answer the question): New API. Keep the old response format");
    }

    /// Request 9a5996ed (5 Oct): every answer reached the node inside Claude Code's plugin notice,
    /// about 180 characters around a «Hecho.».
    #[test]
    fn the_users_answer_goes_as_the_users_words_and_the_orchestrators_does_not() {
        let fixture = Fixture::new();
        let domain = fixture.open();
        node_with_task(&domain);
        free_text_question(&domain, "q", agent_actor(), task_scope(), Recipient::User, "Which name?");
        free_text_answer(&domain, user_actor(), "q", "Call it Atlas");
        free_text_question(&domain, "o", agent_actor(), task_scope(), Recipient::Orchestrator, "Which repo?");
        free_text_answer(&domain, Actor::Orchestrator { generation: 0 }, "o", "alondra");
        let state = domain.state();
        assert!(from_user(&state, &outbox_message(&domain, "q", "agent")));
        assert!(!from_user(&state, &outbox_message(&domain, "o", "agent")));
    }

    /// The «About …» echo of a 600-character question cost 150 tokens on a 15-token answer.
    #[test]
    fn an_answer_names_its_question_by_its_first_words_not_the_whole_text() {
        let fixture = Fixture::new();
        let domain = fixture.open();
        node_with_task(&domain);
        let question = format!("Tu mensaje sobre el nodo de Parcel llegó cortado. ¿Qué te muestra la app para la tarea?\n\n{}",
            "Lo que ya sé: la ejecución programada falló antes de lanzar Claude. ".repeat(8));
        free_text_question(&domain, "q", Actor::Orchestrator { generation: 0 },
            Scope::Orchestrator { request_id: Some("request".into()) }, Recipient::User, &question);
        free_text_answer(&domain, user_actor(), "q", "Sí, la veo pendiente");
        let rendered = rendered_for(&domain, "q", "orchestrator");
        assert_eq!(rendered,
            "About \"Tu mensaje sobre el nodo de Parcel llegó cortado. ¿Qué te muestra la app para la…\" (card q, request \"Work\"): Sí, la veo pendiente");
        assert!(rendered.len() < question.len() / 4, "{} of {}", rendered.len(), question.len());
    }

    #[test]
    fn a_short_question_is_named_whole_and_a_multiline_one_by_its_first_line() {
        assert_eq!(question_label("  Ship this?  "), "Ship this?");
        assert_eq!(question_label("Ship this?\n\nIt has two commits."), "Ship this?…");
        assert_eq!(question_label(&"á".repeat(81)), format!("{}…", "á".repeat(80)));
    }

    fn rendered_for(domain: &Arc<dyn Runtime>, id: &str, recipient_kind: &str) -> String {
        let state = domain.state();
        render(domain.home(), &state, &outbox_message(domain, id, recipient_kind))
    }

    #[test]
    fn a_free_text_answer_reaches_the_node_as_the_text_and_its_card() {
        let fixture = Fixture::new();
        let domain = fixture.open();
        node_with_task(&domain);
        free_text_question(&domain, "q", agent_actor(), task_scope(), Recipient::User, "Which name?");
        free_text_answer(&domain, user_actor(), "q", "Call it Atlas");
        assert_eq!(rendered_for(&domain, "q", "agent"), "Answer to your card q (Answer the question): Call it Atlas");
    }

    #[test]
    fn a_free_text_answer_names_its_card_whether_or_not_another_is_open() {
        let fixture = Fixture::new();
        let domain = fixture.open();
        node_with_task(&domain);
        free_text_question(&domain, "q", agent_actor(), task_scope(), Recipient::User, "Which name?");
        free_text_question(&domain, "other", agent_actor(), task_scope(), Recipient::User, "Which color?");
        free_text_answer(&domain, user_actor(), "q", "Call it Atlas");
        assert_eq!(rendered_for(&domain, "q", "agent"), "Answer to your card q (Answer the question): Call it Atlas");
    }

    /// 3 November: a node asked its card after presenting its result; the user answered in words
    /// only, and the node read the bare text with nothing saying it answered its card.
    #[test]
    fn a_text_answer_names_the_card_it_answers_like_an_option() {
        let fixture = Fixture::new();
        let domain = fixture.open();
        node_with_task(&domain);
        command(&domain, agent_actor(), "ask-options", Command::AskQuestion {
            attachments: vec![], interaction_id: "options".into(), scope: task_scope(), recipient: Recipient::User,
            body: "Which name?".into(), blocking: false,
            options: vec![QuestionOption { id: "atlas".into(), label: "Atlas".into(), description: None }],
            card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Provide, "Pick a name"),
        });
        command(&domain, user_actor(), "answer-options", Command::AnswerQuestion {
            attachments: vec![], interaction_id: "options".into(), option_id: "atlas".into(), inputs: Default::default(),
        });
        free_text_question(&domain, "text", agent_actor(), task_scope(), Recipient::User, "Which color?");
        free_text_answer(&domain, user_actor(), "text", "Blue");
        assert_eq!(rendered_for(&domain, "options", "agent"), "Answer to your card options (Pick a name): Atlas.");
        assert_eq!(rendered_for(&domain, "text", "agent"), "Answer to your card text (Answer the question): Blue");
    }


    #[test]
    fn the_answer_to_a_judgment_says_what_it_recorded_and_how_to_write_it_to_the_ledger() {
        use alondra_domain_model::person_judgment::{AskedJudgment, JudgedRule, JudgmentAnswer};
        let fixture = Fixture::new();
        let domain = fixture.open();
        node_with_task(&domain);
        command(&domain, agent_actor(), "ask-judgment", Command::AskQuestion {
            attachments: vec![], interaction_id: "judge".into(), scope: task_scope(), recipient: Recipient::User,
            body: "Does it hold?".into(), blocking: false, options: JudgedRule::options(alondra_core::text::Lang::En),
            card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Decide, "The total is whole"),
        });
        command(&domain, user_actor(), "answer-judgment", Command::AnswerQuestion {
            attachments: vec![], interaction_id: "judge".into(), option_id: "holds".into(), inputs: Default::default(),
        });
        let Scope::Task { task_id } = task_scope() else { unreachable!() };
        let mut state = (*domain.state()).clone();
        state.tasks.get_mut(&task_id).unwrap().validation.push_judgment_card(AskedJudgment { card: "judge".into(), subject: "billing/refund-screen [look]".into(), inputs: "sha256:look".into(), answered: Some(JudgmentAnswer::Met) });

        let told = render(domain.home(), &state, &outbox_message(&domain, "judge", "agent"));

        assert!(told.starts_with("Answer to your card judge (The total is whole): It holds"), "{told}");
        assert!(told.contains("alondra spec record billing/refund-screen --kind judged --method look --verdict met --by person"), "{told}");
    }

    #[test]
    fn a_free_text_answer_to_the_orchestrator_names_the_question_its_card_and_request() {
        let fixture = Fixture::new();
        let domain = fixture.open();
        node_with_task(&domain);
        free_text_question(&domain, "q", Actor::Orchestrator { generation: 0 },
            Scope::Orchestrator { request_id: Some("request".into()) }, Recipient::User, "Which name?");
        free_text_answer(&domain, user_actor(), "q", "Call it Atlas");
        assert_eq!(rendered_for(&domain, "q", "orchestrator"),
            "About \"Which name?\" (card q, request \"Work\"): Call it Atlas");
    }

    #[test]
    fn an_orchestrators_free_text_answer_to_a_node_says_who_answered_and_never_the_user() {
        let fixture = Fixture::new();
        let domain = fixture.open();
        node_with_task(&domain);
        free_text_question(&domain, "q", agent_actor(), task_scope(), Recipient::Orchestrator, "Which name?");
        free_text_answer(&domain, Actor::Orchestrator { generation: 0 }, "q", "Call it Atlas");
        assert_eq!(rendered_for(&domain, "q", "agent"), format!("The orchestrator answered your card q (Answer the question): Call it Atlas{NOT_THE_USERS}"));
    }

    const NOT_THE_USERS: &str = "\nThis is the orchestrator's answer, not a decision of the user: never present it as theirs.";

    fn pick(domain: &Arc<dyn Runtime>, actor: Actor, id: &str, option: &str) {
        command(domain, actor, &format!("answer-{id}"), Command::AnswerQuestion {
            attachments: vec![], interaction_id: id.into(), option_id: option.into(), inputs: BTreeMap::new(),
        });
    }

    fn asked_together(domain: &Arc<dyn Runtime>, recipient: &Recipient) {
        for index in 1..=2u8 {
            let mut card = CardSpec::derived(CardKind::Decide, "Pick one");
            card.group = Some(QuestionGroup { id: "together".into(), index, total: 2 });
            command(domain, agent_actor(), &format!("ask-together-{index}"), Command::AskQuestion {
                attachments: vec![], interaction_id: format!("together-{index}").into(), scope: task_scope(), recipient: recipient.clone(),
                body: "Which one?".into(), blocking: false, options: vec![option("atlas"), option("borealis")], card,
            });
        }
    }

    /// Task t-web-single-source-plan: the orchestrator's answer repeated «conforme a la decisión
    /// de David» and the node's plan copied it as David's own.
    #[test]
    fn an_orchestrators_option_answer_is_never_presented_as_the_users() {
        let fixture = Fixture::new();
        let domain = fixture.open();
        node_with_task(&domain);
        command(&domain, agent_actor(), "ask-q", Command::AskQuestion {
            attachments: vec![], interaction_id: "q".into(), scope: task_scope(), recipient: Recipient::Orchestrator,
            body: "Which name?".into(), blocking: false, options: vec![option("atlas"), option("borealis")], card: CardSpec::derived(CardKind::Decide, "Pick one"),
        });
        pick(&domain, Actor::Orchestrator { generation: 0 }, "q", "atlas");
        assert_eq!(rendered_for(&domain, "q", "agent"), format!("The orchestrator answered your card q (Pick one): atlas.{NOT_THE_USERS}"));
    }

    #[test]
    fn answers_asked_together_name_the_one_who_answered_them() {
        let cases: [(Recipient, Actor, &str, &str); 3] = [
            (Recipient::User, user_actor(), "The user answered", ""),
            (Recipient::Orchestrator, Actor::Orchestrator { generation: 0 }, "The orchestrator answered", NOT_THE_USERS),
            (Recipient::Agent { agent_id: "agent-b".into() }, Actor::Agent { agent_id: "agent-b".into() }, "Another node answered", ""),
        ];
        for (recipient, actor, opening, note) in cases {
            let fixture = Fixture::new();
            let domain = fixture.open();
            node_with_task(&domain);
            command(&domain, Actor::System, "register-b", Command::RegisterAgent { agent_id: "agent-b".into(), name: "Agent B".into(), at: 0 });
            asked_together(&domain, &recipient);
            pick(&domain, actor.clone(), "together-1", "atlas");
            pick(&domain, actor, "together-2", "atlas");
            let rendered = rendered_for(&domain, "together-2", "agent");
            assert!(rendered.starts_with(opening) && rendered.ends_with(&format!("→ atlas.{note}")), "{rendered}");
        }
    }

    fn suggestion(domain: &Arc<dyn Runtime>, id: &str) {
        command(domain, agent_actor(), &format!("suggest-{id}"), Command::AskQuestion {
            attachments: vec![], interaction_id: id.into(), scope: task_scope(), recipient: Recipient::Orchestrator,
            body: "README.md:12".into(), blocking: false, options: alondra_domain_model::suggestion_options(),
            card: alondra_domain_model::CardSpec::new(alondra_domain_model::CardKind::Propose, "The README names the old flag")
                .why("This task only touches the CLI"),
        });
    }

    #[test]
    fn the_orchestrator_is_told_to_settle_a_suggestion_and_the_node_reads_the_decision() {
        let fixture = Fixture::new();
        let domain = fixture.open();
        node_with_task(&domain);
        suggestion(&domain, "p");
        assert!(rendered_for(&domain, "p", "orchestrator").contains("Settle it with settle_suggestion(\"p\""));
        command(&domain, Actor::Orchestrator { generation: 0 }, "settle-p", Command::SettleSuggestion {
            interaction_id: "p".into(),
            decision: SuggestionDecision::NewTask {
                task_id: "t-readme".into(), request_id: "r-readme".into(), title: "Update the README flag".into(),
                launch: alondra_domain_model::LaunchPlan::new("readme", "/tmp"), dependencies: Default::default(), note: None,
            },
        });
        assert_eq!(rendered_for(&domain, "p", "agent"),
            "The orchestrator settled your suggestion: it is a new task, «Update the README flag» (t-readme), already created.");
        drop(domain);
        let reopened = fixture.open();
        let state = reopened.state();
        let InteractionPayload::Question { answer: Some(answer), .. } = &state.interactions[&"p".into()].payload else { panic!("unanswered") };
        assert!(matches!(&answer.decision, Some(SuggestionDecision::NewTask { task_id, .. }) if task_id.0 == "t-readme"),
            "the decision survives the store: {answer:?}");
        assert!(state.tasks.contains_key(&"t-readme".into()));
    }

    #[test]
    fn a_discarded_suggestion_reaches_the_node_with_its_reason() {
        let fixture = Fixture::new();
        let domain = fixture.open();
        node_with_task(&domain);
        suggestion(&domain, "p");
        command(&domain, Actor::Orchestrator { generation: 0 }, "settle-p", Command::SettleSuggestion {
            interaction_id: "p".into(), decision: SuggestionDecision::Discard { reason: "Task 12 already covers it".into() },
        });
        assert_eq!(rendered_for(&domain, "p", "agent"), "The orchestrator settled your suggestion: discarded. Task 12 already covers it");
    }
}
