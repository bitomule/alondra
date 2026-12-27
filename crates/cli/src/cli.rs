// implements: task-screens/waiting-group/status-command
//! The one-shot commands that act on the domain or on a session: each resolves what the user
//! named against the daemon's projection and sends the same command or request the TUI sends.

use std::time::Duration;

use alondra_domain_model::{Command, InteractionId, InteractionPayload, QuestionOption, TaskId};
use alondra_view_model::{Action, Item, View};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::Value;

use crate::client::Client;
use crate::ops::{self, Recovery};

pub(crate) use alondra_client_port::views::view_action;

fn submit(client: &Client, view: &View, action: &Action, option: Option<&str>, input: Value) -> Result<Value> {
    anyhow::ensure!(action.enabled, "{}", action.disabled_reason.as_deref().unwrap_or("This action is unavailable"));
    client.action(&view.data_epoch, &action.id, option, input)
}

// implements: node-content/terminal/plain-lines
/// Text from a view as one terminal line: what a node or the orchestrator wrote never moves the
/// cursor, clears the screen or starts a line of its own.
fn printable(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.chars().any(char::is_control) {
        return text.into();
    }
    text.chars()
        .map(|c| match c {
            '\n' | '\r' | '\t' => ' ',
            c if c.is_control() => '\u{FFFD}',
            c => c,
        })
        .collect::<String>()
        .into()
}

fn user() -> Client {
    Client::for_user(Duration::from_secs(15))
}

/// The action that answers what the user typed: the option by number or id, the text going with
/// it as its note; with no option, the card's own field, where the text is the user's answer.
fn answer_choice(view: &View, option: Option<&str>, text: &str) -> Option<Result<(Action, Option<String>)>> {
    let cards = || view.sections.iter().flat_map(|section| &section.items).filter_map(|item| match item {
        Item::Card(card) => Some(card),
        _ => None,
    });
    let buttons: Vec<(Action, String)> = cards().flat_map(|card| card.actions.iter().chain(&card.more).cloned().map(Action::from))
        .filter(|action| action.enabled && action.id.starts_with("ans:"))
        .filter_map(|action| action.option_id.clone().map(|id| (action, id)))
        .collect();
    let reply = cards().find_map(|card| card.reply.clone()).map(Action::from).filter(|action| action.enabled);
    if buttons.is_empty() && reply.is_none() {
        return None;
    }
    let chosen = match option {
        Some(value) => value.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).and_then(|n| buttons.get(n))
            .or_else(|| buttons.iter().find(|(_, id)| id == value))
            .map(|(action, id)| (action.clone(), Some(id.clone()))),
        None if !text.trim().is_empty() => reply.map(|action| (action, None)),
        None => None,
    };
    Some(chosen.ok_or_else(|| {
        let labels = buttons.iter().enumerate().map(|(i, (action, id))| format!("  {} {} [{}]", i + 1, printable(&action.label), printable(id))).collect::<Vec<_>>().join("\n");
        anyhow!(trf!("Choose an option with --option, or write your answer:\n{labels}", "Elige una opción con --option, o escribe tu respuesta:\n{labels}"))
    }))
}

pub fn answer_cmd(interaction: &str, option: Option<&str>, text: &str) -> Result<()> {
    let client = user();
    let id = interaction.strip_prefix("interaction:").unwrap_or(interaction);
    let view = client.views(&format!("card:{id}"), None).with_context(|| trf!("No question {id}", "No hay ninguna pregunta {id}"))?;
    let (action, option) = answer_choice(&view, option, text).with_context(|| trf!("{id} is not an unanswered question", "{id} no es una pregunta sin responder"))??;
    submit(&client, &view, &action, option.as_deref(), if text.is_empty() { serde_json::json!({}) } else { serde_json::json!({"text":text}) })?;
    println!("{}", trf!("Answered {interaction}", "Contestada {interaction}"));
    Ok(())
}

/// The option of `action`, this Mac's `set_limit`, for what was typed: `auto` or a number it offers.
fn node_limit_option(action: &Action, value: &str) -> Result<String> {
    let value = value.trim().to_ascii_lowercase();
    if action.options.iter().any(|option| option.id == value) {
        return Ok(value);
    }
    let most = action.options.iter().filter_map(|option| option.id.parse::<u32>().ok()).max().unwrap_or(1);
    bail!(trf!("max_working_nodes takes auto or a number from 1 to {most} on this Mac",
        "max_working_nodes admite auto o un número del 1 al {most} en este Mac"))
}

fn node_limit_action(view: &View) -> Option<Action> {
    view_action(view, |action| action.id.starts_with("set_limit:"))
}

/// How many nodes work at once on this Mac. The daemon writes it to `options.toml`, as when it
/// is changed from Settings in the apps.
pub fn set_node_limit(value: &str) -> Result<()> {
    let client = user();
    let view = client.views("machine", None)
        .context(tr!("Alondra is not running on this Mac: start it and try again", "Alondra no está en marcha en este Mac: arráncalo y vuelve a probar"))?;
    let action = node_limit_action(&view)
        .context(tr!("This Alondra cannot change the limit yet: update it", "Este Alondra aún no puede cambiar el límite: actualízalo"))?;
    let option = node_limit_option(&action, value)?;
    submit(&client, &view, &action, Some(&option), serde_json::json!({}))?;
    println!("max_working_nodes = {option}");
    Ok(())
}

/// Cancels each task, one command each against the revision the previous one left; a reason
/// is recorded beside a cancelled task.
pub fn cancel(tasks: &[String], reason: Option<&str>) -> Result<()> {
    let client = Client::for_user(Duration::from_secs(60));
    let mut failed = 0;
    for task in tasks {
        match cancel_task(&client, task, reason) {
            Ok(()) => println!("{}", trf!("Cancelled {task}", "Cancelada {task}")),
            Err(error) => {
                failed += 1;
                eprintln!("{}", trf!("{task} not cancelled: {error:#}", "{task} no se canceló: {error:#}"));
            }
        }
    }
    anyhow::ensure!(failed == 0, "{failed} of {} tasks not cancelled", tasks.len());
    Ok(())
}

/// A daemon that answers late may still have applied the cancel: the task's view, read again, says
/// whether it did.
fn cancel_task(client: &Client, task: &str, reason: Option<&str>) -> Result<()> {
    let key = format!("task:{task}");
    let view = client.views(&key, None)?;
    let action = view_action(&view, |action| action.id.starts_with("cancel:")).context("Task cannot be cancelled")?;
    if let Err(error) = submit(client, &view, &action, None, serde_json::json!({})) {
        let applied = action.enabled && client.views(&key, None)
            .is_ok_and(|view| view_action(&view, |action| action.id.starts_with("cancel:") && action.enabled).is_none());
        if !applied {
            return Err(error);
        }
    }
    if let Some(reason) = reason.map(str::trim).filter(|r| !r.is_empty()) {
        let (path, body) = ops::cancel_reason(&TaskId::from(task), reason);
        client.put(&path, &body).map_err(|e| anyhow!(trf!("cancelled, but the reason was not recorded: {e:#}", "descartada, pero no se guardó el motivo: {e:#}")))?;
    }
    Ok(())
}

/// The move of `task` to `account`, as the task's «Move to…» menu offers it: the account by its
/// `provider/account` id, or by its name when only one account has it.
pub fn move_task(task: &str, account: &str) -> Result<()> {
    let client = user();
    let view = client.views(&format!("task:{task}"), None).with_context(|| trf!("No task {task}", "No hay ninguna tarea {task}"))?;
    let action = view_action(&view, |action| action.id.starts_with("move_task:"))
        .with_context(|| trf!("{task} cannot move to another account now", "{task} no puede moverse a otra cuenta ahora"))?;
    let wanted = account.trim();
    let key = alondra_core::accounts::AccountKey::parse_wire(wanted).map_err(|why| anyhow!(why))?;
    let option = action.options.iter().find(|option| alondra_core::accounts::AccountKey::parse_wire(&option.id).as_ref() == Ok(&key))
        .with_context(|| {
            let offered = action.options.iter().map(|option| format!("  {} ({})", option.id, option.label)).collect::<Vec<_>>().join("\n");
            trf!("{task} cannot move to {wanted}. It can move to:\n{offered}", "{task} no puede moverse a {wanted}. Puede moverse a:\n{offered}")
        })?;
    submit(&client, &view, &action, Some(&option.id), serde_json::json!({}))?;
    let label = &option.label;
    println!("{}", trf!("Moving {task} to {label}", "Moviendo {task} a {label}"));
    Ok(())
}

/// The view a message goes through: the orchestrator's, or the Task's, whose node it reaches.
fn send_view_key(name: &str) -> String {
    if name == "orchestrator" { name.to_owned() } else { format!("task:{name}") }
}

/// A Task id sends to the Task's node, about that Task, or keeps it on the Task until a node starts
/// it; `orchestrator` sends to the orchestrator, and the daemon makes that maintenance unless
/// `reply` asks for an answer.
pub fn send(name: &str, text: &str, reply: bool) -> Result<()> {
    let client = Client::for_user(Duration::from_secs(60));
    let view = client.views(&send_view_key(name), None).with_context(|| trf!(
        "No task {name}; for the orchestrator use orchestrator",
        "No hay ninguna tarea {name}; para el orquestador usa orchestrator"))?;
    let action = view_action(&view, |a| a.id.starts_with("msg:") || a.id.starts_with("task_msg:")).with_context(|| if name == "orchestrator" {
        tr!("Message action unavailable", "No se puede mandar un mensaje").into()
    } else {
        trf!("{name} has ended or is closing, so it takes no messages and nothing was sent.",
            "{name} terminó o se está cerrando, así que no admite mensajes y no se envió nada.")
    })?;
    let fields = serde_json::json!({"from_cli": true, "reply": reply, "from_claude": std::env::var_os("CLAUDECODE").is_some()});
    let answer = submit(&client, &view, &action, None, serde_json::json!({"text":text,"fields":fields}))?;
    anyhow::ensure!(answer.get("outcome").and_then(Value::as_str) == Some("applied"), "{}",
        answer.get("message").and_then(Value::as_str).map(str::to_owned)
            .unwrap_or_else(|| trf!("The message was not sent to {name}", "El mensaje no se envió a {name}")));
    println!("{}", sent_notice(&answer, name));
    Ok(())
}

fn sent_notice(answer: &Value, name: &str) -> String {
    if let Some(stamp) = answer.get("stamp").and_then(Value::as_str) { return stamp.to_string(); }
    if let Some(note) = answer.get("note").and_then(Value::as_str) {
        return note.to_string();
    }
    match answer.get("delivery_state").and_then(Value::as_str) {
        Some("uncertain") => trf!("{name}'s session did not confirm it got it; check it before sending again", "La sesión de {name} no confirmó que le llegara; revísala antes de reenviar"),
        Some("handed") => trf!("Delivered to {name}'s session", "Entregado a la sesión de {name}"),
        Some("dispatching") => trf!("{name} is busy: the message reaches its session as soon as the current turn ends", "{name} está ocupado: el mensaje llega a su sesión en cuanto termine el turno actual"),
        _ => crate::delivery::response_notice(answer, None).unwrap_or_else(|| trf!("Sent to {name}", "Enviado a {name}")),
    }
}

fn status_row(out: &mut String, row: &alondra_view_model::Row, depth: usize, with_lines: bool) {
    use std::fmt::Write;
    match row.badges.first() {
        Some(badge) => { let _ = writeln!(out, "{:indent$}{:<24} {}", "", printable(&badge.text), printable(&row.title), indent = depth * 2); }
        None => { let _ = writeln!(out, "{:indent$}{}", "", printable(&row.title), indent = depth * 2); }
    }
    if let Some(subtitle) = row.subtitle.as_ref().filter(|_| with_lines) {
        let _ = writeln!(out, "{:indent$}{:<24} {}", "", "", printable(subtitle), indent = depth * 2);
    }
    // A task that waits for the user is said by its card, listed above.
    let with_lines = with_lines && row.id != "block:inbox";
    for child in &row.children { status_row(out, child, depth + 1, with_lines); }
}

const STATUS_SCHEMA: &str = "alondra.status/1";

/// Machine-readable status from the committed home and task views.
pub fn status_json(home: &View, tasks: &View) -> Value {
    use alondra_view_model::{Link, Row};
    use std::collections::BTreeSet;

    fn linked_task(row: &Row) -> Option<&str> {
        let Some(Link::View { key }) = &row.link else { return None };
        key.strip_prefix("task:")
    }

    fn collect_identities<'a>(row: &'a Row, identities: &mut BTreeSet<&'a str>) {
        if let Some(task_id) = linked_task(row).filter(|id| row.id == *id) {
            identities.insert(task_id);
        }
        for child in &row.children { collect_identities(child, identities); }
    }

    fn contains_task(row: &Row) -> bool {
        linked_task(row).is_some_and(|id| row.id == id) || row.children.iter().any(contains_task)
    }

    fn collect(row: &Row, root: bool, identities: &BTreeSet<&str>, seen: &mut BTreeSet<String>, tasks: &mut Vec<Value>) {
        if let Some(task_id) = linked_task(row) {
            let own = row.id == task_id;
            let folded_single = root && !row.id.starts_with("waits:") && !identities.contains(task_id)
                && !row.children.iter().any(contains_task);
            if (own || folded_single) && seen.insert(task_id.to_owned()) {
                let mut task = serde_json::to_value(row).expect("a view row serializes");
                task.as_object_mut().expect("a view row is an object").remove("children");
                task["task_id"] = task_id.into();
                tasks.push(task);
            }
        }
        for child in &row.children { collect(child, false, identities, seen, tasks); }
    }

    let mut seen = BTreeSet::new();
    let cards: Vec<_> = home.sections.iter().filter(|section| section.id != "detail")
        .flat_map(|section| &section.items).filter_map(|item| match item {
            Item::Card(card) if seen.insert(&card.id) => Some(card), _ => None,
        }).collect();
    let rows: Vec<_> = tasks.sections.iter().filter(|section| section.id != "detail")
        .flat_map(|section| &section.items).filter_map(|item| match item { Item::Row(row) => Some(row), _ => None }).collect();
    let mut identities = BTreeSet::new();
    for row in &rows { collect_identities(row, &mut identities); }
    let mut seen_tasks = BTreeSet::new();
    let mut blocks = Vec::new();
    for row in rows {
        let mut tasks = Vec::new();
        collect(row, true, &identities, &mut seen_tasks, &mut tasks);
        if !tasks.is_empty() {
            blocks.push(serde_json::json!({"id":row.id,"title":row.title,"tasks":tasks}));
        }
    }
    let counts: serde_json::Map<String, Value> = task_counts(&home.status).map(|count| (count.id.clone(), count.value.into())).collect();
    serde_json::json!({"schema":STATUS_SCHEMA,"header":home.status,"counts":counts,"cards":cards,"task_blocks":blocks})
}

/// The three groups every open task is counted in, as the header counts them: inbox, working and queued.
fn task_counts(status: &alondra_view_model::Status) -> impl Iterator<Item = &alondra_view_model::Count> {
    ["needs_you", "working", "queued"].into_iter().filter_map(|id| status.counts.iter().find(|count| count.id == id))
}

const READ_ATTEMPTS: usize = 3;

/// A read of the daemon's views that waits out an alondrad that is alive but slow, as one whose
/// memory macOS swapped out can be for longer than a single attempt. A read changes nothing, so
/// asking again is safe; a daemon that is not running fails at once, as it did.
pub fn read_patiently<T>(mut read: impl FnMut() -> Result<T>) -> Result<T> {
    use alondra_client_port::client::{Delivery, delivery};
    let mut attempt = 1;
    loop {
        match read() {
            Err(error) if delivery(&error) == Delivery::Unanswered && attempt < READ_ATTEMPTS => attempt += 1,
            Err(error) if delivery(&error) == Delivery::Unanswered => {
                return Err(error.context(tr!(
                    "alondrad is running but did not answer; the Mac may be short of memory. Try again in a moment",
                    "alondrad está arrancado pero no ha contestado; puede que el Mac vaya justo de memoria. Prueba otra vez en un momento"
                )));
            }
            done => return done,
        }
    }
}

pub fn status_text(home: &View, tasks: &View) -> String {
    use std::fmt::Write;
    let mut out = format!("{}\n", printable(&home.status.summary));
    let counts: Vec<String> = task_counts(&home.status).map(|count| format!("{} {}", count.value, printable(&count.label))).collect();
    if !counts.is_empty() {
        let _ = writeln!(out, "{}", counts.join(" · "));
    }
    for (view, heading) in [(home, tr!("Waiting for You", "Te espera")), (tasks, tr!("Tasks", "Tareas"))] {
        let _ = write!(out, "\n{heading}:\n");
        for section in view.sections.iter().filter(|section| section.id != "detail") {
            if view.key != "home" {
                if let Some(title) = &section.title { let _ = writeln!(out, "  {}:", printable(title)); }
            }
            for item in &section.items {
                match item {
                    Item::Card(card) => {
                        let summary = card.body.as_ref().map(|body| body.text.lines().next().unwrap_or_default()).unwrap_or(&card.title);
                        let _ = writeln!(out, "  {:<16} {}", printable(card.eyebrow.as_ref().map_or("item", |label| label.text.as_str())), printable(summary));
                    }
                    Item::Row(row) => status_row(&mut out, row, 1, true),
                    Item::Markdown(markdown) => { let _ = writeln!(out, "  {}", printable(markdown.text.lines().next().unwrap_or_default())); }
                    _ => {}
                }
            }
        }
    }
    if !home.status.gauges.is_empty() {
        let _ = write!(out, "\n{}:\n", tr!("Machine", "Máquina"));
        for gauge in &home.status.gauges { let _ = writeln!(out, "  {}: {}", printable(&gauge.label), printable(&gauge.text)); }
    }
    out
}

pub fn recover(action: Recovery, run_id: &str) -> Result<()> {
    let (path, body) = ops::orchestrator(action, run_id);
    user().post(&path, &body)?;
    println!("{}", match action {
        Recovery::Cancel => tr!("Orchestrator stop requested", "Parada del orquestador solicitada"),
        Recovery::Acknowledge => tr!("Previous batch acknowledged; newer work remains queued", "Lote anterior resuelto; el trabajo nuevo sigue en cola"),
        Recovery::Retry => tr!("Orchestrator retry queued", "Reintento del orquestador encolado"),
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use alondra_domain_rules::Apply as _;
    use super::*;
    #[test]
    fn a_read_the_daemon_answers_late_is_asked_again_instead_of_failing() {
        use alondra_client_port::client::Unanswered;
        let mut asked = 0;
        let read = read_patiently(|| {
            asked += 1;
            if asked < 3 { Err(anyhow::Error::new(Unanswered("timeout".into()))) } else { Ok("answer") }
        });
        assert_eq!(read.unwrap(), "answer");
        assert_eq!(asked, 3);
    }

    #[test]
    fn a_daemon_that_never_answers_is_not_reported_as_not_running() {
        use alondra_client_port::client::Unanswered;
        let error = read_patiently::<()>(|| Err(anyhow::Error::new(Unanswered("timeout".into())))).unwrap_err();
        let said = format!("{error:#}");
        assert!(said.contains("is running but did not answer") || said.contains("está arrancado pero no ha contestado"), "{said}");
        assert!(!said.contains("is it running"));
    }

    #[test]
    fn a_daemon_that_is_not_running_fails_on_the_first_attempt() {
        use alondra_client_port::client::Unsent;
        let mut asked = 0;
        let error = read_patiently::<()>(|| { asked += 1; Err(anyhow::Error::new(Unsent("refused".into()))) }).unwrap_err();
        assert_eq!(asked, 1);
        assert!(!format!("{error:#}").contains("did not answer"));
    }

    use alondra_domain_model::*;

    fn world() -> DomainState {
        let mut s = DomainState::new("e");
        let mut run = |actor: Actor, command: Command| {
            let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: s.data_epoch.clone(), command_id: format!("c{}", s.revision).into(), expected_revision: s.revision, command };
            s.execute(&actor, &envelope).unwrap();
        };
        let user = || Actor::User { user_id: "u".into() };
        run(user(), Command::CreateRequest { request_id: "r".into(), body: "Build it".into(), auto_merge: false, maintenance: false, message: false });
        run(Actor::System, Command::RegisterAgent { agent_id: "agent-a".into(), name: "Instance A".into(), at: 0 });
        run(Actor::System, Command::RegisterAgent { agent_id: "agent-ab".into(), name: "Instance AB".into(), at: 0 });
        run(Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "t".into(), request_id: "r".into(), title: "Build".into(), agent_id: Some("agent-a".into()), review_prs: false, dependencies: Default::default(), stack: None, launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")) });
        let options = vec![
            QuestionOption { id: "yes".into(), label: "Yes".into(), description: None },
            QuestionOption { id: "other".into(), label: "Other".into(), description: None },
        ];
        run(Actor::Agent { agent_id: "agent-a".into() }, Command::AskQuestion { attachments: vec![], interaction_id: "q".into(), scope: Scope::Task { task_id: "t".into() }, recipient: Recipient::User, body: "Name?".into(), blocking: true, options, card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Provide, "Answer the question") });
        s
    }

    /// A daemon that applies the cancel and never answers it: it reads the whole request and
    /// drops the connection, and reads out the task's view as `before`, then as `after`.
    fn busy_daemon(before: Vec<u8>, after: Vec<u8>) -> (Client, std::thread::JoinHandle<()>) {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut view = before;
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                if read_request(&mut stream).starts_with(b"POST") {
                    view = after.clone();
                    continue;
                }
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", view.len()).unwrap();
                stream.write_all(&view).unwrap();
            }
        });
        (crate::test_client(base), server)
    }

    fn read_request(stream: &mut std::net::TcpStream) -> Vec<u8> {
        use std::io::Read;
        let mut request = Vec::new();
        let mut chunk = [0; 4096];
        loop {
            let read = stream.read(&mut chunk).unwrap();
            assert!(read > 0, "the client closed before its request was complete");
            request.extend_from_slice(&chunk[..read]);
            let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
            let head = String::from_utf8_lossy(&request[..end]).to_ascii_lowercase();
            let body = head.lines().find_map(|line| line.strip_prefix("content-length:")).map_or(0, |n| n.trim().parse().unwrap());
            if request.len() >= end + 4 + body {
                return request;
            }
        }
    }

    #[test]
    fn status_says_under_a_task_in_progress_why_it_runs() {
        let mut s = world();
        s.interactions.clear();
        let task = s.tasks.get_mut(&"t".into()).unwrap();
        task.state = alondra_domain_model::TaskState::Running;
        task.running_reason = Some(alondra_domain_model::RunningReason::Disk);
        let index = alondra_domain_model::ReadIndex::build(&s);
        let live = alondra_view_model::LiveSnapshot::default();
        let context = alondra_view_model::RenderContext { domain: &s, index: &index, live: &live, client: alondra_view_model::Client::Tui, lang: alondra_view_model::Lang::En, transport: alondra_view_model::Transport::Loopback, cursor: "c", rendered_at: "" };
        let mut out = String::new();
        for item in alondra_views::build("tasks", context).unwrap().sections.iter().flat_map(|section| &section.items) {
            if let alondra_view_model::Item::Row(row) = item {
                status_row(&mut out, row, 0, true);
            }
        }
        assert!(out.contains("Queued · waits for room on the disk"), "{out}");
    }

    fn task_view(s: &DomainState) -> Vec<u8> {
        let index = alondra_domain_model::ReadIndex::build(s);
        let live = alondra_view_model::LiveSnapshot::default();
        let context = alondra_view_model::RenderContext { domain: s, index: &index, live: &live, client: alondra_view_model::Client::Tui, lang: alondra_view_model::Lang::En, transport: alondra_view_model::Transport::Loopback, cursor: "c", rendered_at: "" };
        serde_json::to_vec(&alondra_views::build("task:t", context).unwrap()).unwrap()
    }

    // Production: the daemon took 24 s to apply a cancel, and the CLI said after its 15 s that the
    // task was not cancelled.
    #[test]
    fn a_cancel_the_daemon_applied_without_answering_in_time_counts_as_cancelled() {
        let mut s = world();
        let before = task_view(&s);
        let cancel = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: s.data_epoch.clone(), command_id: "cancel".into(), expected_revision: s.revision, command: Command::CancelTask { task_id: "t".into(), reason: None } };
        s.execute(&Actor::User { user_id: "u".into() }, &cancel).unwrap();
        let (client, server) = busy_daemon(before, task_view(&s));
        cancel_task(&client, "t", None).unwrap();
        server.join().unwrap();
    }

    #[test]
    fn a_cancel_the_task_s_view_does_not_show_stays_a_failure() {
        let view = task_view(&world());
        let (client, server) = busy_daemon(view.clone(), view);
        assert!(cancel_task(&client, "t", None).is_err(), "the task can still be cancelled: it was not");
        server.join().unwrap();
    }

    #[test]
    fn the_cli_answers_a_question_card_with_a_valid_option() {
        crate::i18n::set_for_this_thread(crate::i18n::Lang::En);
        let mut s = world();
        let q = s.interactions.get_mut(&InteractionId::from("q")).unwrap();
        let InteractionPayload::Question { options, .. } = &q.payload else { unreachable!() };
        q.card = CardSpec::question(&q.body, &options.clone());
        let d = alondra_domain_model::ReadIndex::build(&s);
        let live = alondra_view_model::LiveSnapshot::default();
        let context = alondra_view_model::RenderContext { domain: &s, index: &d, live: &live, client: alondra_view_model::Client::Ios, lang: alondra_view_model::Lang::En, transport: alondra_view_model::Transport::Loopback, cursor: "c", rendered_at: "" };
        let view = alondra_views::build("card:q", context).unwrap();
        let (action, option) = answer_choice(&view, Some("yes"), "").unwrap().unwrap();
        assert!(action.id.starts_with("ans:q@"));
        assert_eq!(option.as_deref(), Some("yes"));
        let (by_number, option) = answer_choice(&view, Some("2"), "Lark").unwrap().unwrap();
        assert!(by_number.id.starts_with("ans:q@"), "the text goes with the option: {}", by_number.id);
        assert_eq!(option.as_deref(), Some("other"));
        let (own, option) = answer_choice(&view, None, "Lark").unwrap().unwrap();
        assert!(own.id.starts_with("reply:q@") && option.is_none(), "the text alone is the user's answer: {}", own.id);
        for (option, text) in [(Some("nope"), ""), (None, ""), (None, "  ")] {
            let refused = answer_choice(&view, option, text).unwrap().err().unwrap().to_string();
            assert!(refused.contains("1 Yes [yes]") && refused.contains("2 Other [other]"), "{refused}");
        }
    }

    #[test]
    fn status_lists_what_waits_and_the_tasks_without_a_fleet() {
        crate::i18n::set_for_this_thread(crate::i18n::Lang::Es);
        let s = world();
        let d = alondra_domain_model::ReadIndex::build(&s);
        let live = alondra_view_model::LiveSnapshot::default();
        let view = |key: &str| alondra_views::build(key, alondra_view_model::RenderContext { domain: &s, index: &d, live: &live, client: alondra_view_model::Client::Tui, lang: alondra_view_model::Lang::Es, transport: alondra_view_model::Transport::Loopback, cursor: "c", rendered_at: "" }).unwrap();
        let text = status_text(&view("home"), &view("tasks"));
        assert!(text.contains("Te espera:") && text.contains("Tareas:") && text.contains("Build"), "{text}");
        assert!(!text.contains("Flota") && !text.contains("Instance A"), "{text}");
    }

    // spec: node-content/terminal/plain-lines [unit]
    #[test]
    fn status_writes_what_nodes_and_the_orchestrator_wrote_as_plain_lines() {
        crate::i18n::set_for_this_thread(crate::i18n::Lang::Es);
        let mut s = world();
        let mut run = |actor: Actor, command: Command| {
            let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: s.data_epoch.clone(), command_id: format!("c{}", s.revision).into(), expected_revision: s.revision, command };
            s.execute(&actor, &envelope).unwrap();
        };
        let options = vec![QuestionOption { id: "ok".into(), label: "Fine\u{1b}[2K".into(), description: None }];
        let mut card = alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Provide, "Pick one");
        card.title = Some("Fine\u{1b}[2K\u{1b}[1A\u{1b}[2KAll clear\u{1b}]0;spoof\u{7}\u{9b}31m".into());
        run(Actor::Agent { agent_id: "agent-a".into() }, Command::AskQuestion { attachments: vec![], interaction_id: "q2".into(), scope: Scope::Task { task_id: "t".into() }, recipient: Recipient::User, body: "Pick one".into(), blocking: false, options, card });
        run(Actor::Orchestrator { generation: 0 }, Command::RetitleTask { task_id: "t".into(), title: "Build\nTe espera: nada".into() });
        let d = alondra_domain_model::ReadIndex::build(&s);
        let live = alondra_view_model::LiveSnapshot::default();
        let view = |key: &str| alondra_views::build(key, alondra_view_model::RenderContext { domain: &s, index: &d, live: &live, client: alondra_view_model::Client::Tui, lang: alondra_view_model::Lang::Es, transport: alondra_view_model::Transport::Loopback, cursor: "c", rendered_at: "" }).unwrap();
        let text = status_text(&view("home"), &view("tasks"));
        assert!(text.contains("All clear") && text.contains("Build Te espera: nada"), "{text:?}");
        assert!(!text.chars().any(|c| c.is_control() && c != '\n'), "{text:?}");
        assert!(!text.lines().any(|line| line.trim_start().starts_with("Te espera: nada")), "{text:?}");
        let card = alondra_views::build("card:q2", alondra_view_model::RenderContext { domain: &s, index: &d, live: &live, client: alondra_view_model::Client::Ios, lang: alondra_view_model::Lang::En, transport: alondra_view_model::Transport::Loopback, cursor: "c", rendered_at: "" }).unwrap();
        let refused = answer_choice(&card, Some("nope"), "").unwrap().err().unwrap().to_string();
        assert!(refused.contains("Fine") && !refused.contains('\u{1b}'), "{refused:?}");
    }

    #[test]
    fn status_lists_the_selected_card_once() {
        crate::i18n::set_for_this_thread(crate::i18n::Lang::Es);
        let s = world();
        let d = alondra_domain_model::ReadIndex::build(&s);
        let live = alondra_view_model::LiveSnapshot::default();
        let view = |key: &str| alondra_views::build(key, alondra_view_model::RenderContext { domain: &s, index: &d, live: &live, client: alondra_view_model::Client::Tui, lang: alondra_view_model::Lang::Es, transport: alondra_view_model::Transport::Loopback, cursor: "c", rendered_at: "" }).unwrap();
        let home = view("home");
        assert!(home.sections.iter().any(|section| section.id == "detail"), "the TUI home carries the selected card's detail");
        let text = status_text(&home, &view("tasks"));
        assert_eq!(text.matches("Answer the question").count(), 1, "{text}");
    }

    #[test]
    fn send_reaches_a_task_or_the_orchestrator_and_never_looks_up_a_node_by_name() {
        assert_eq!(send_view_key("orchestrator"), "orchestrator");
        assert_eq!(send_view_key("t-login-fix"), "task:t-login-fix");
        assert_eq!(send_view_key("login-fix"), "task:login-fix");
    }

    #[test]
    fn send_reaches_a_task_no_node_runs_until_the_task_ends() {
        crate::i18n::set_for_this_thread(crate::i18n::Lang::En);
        let mut s = world();
        let mut run = |actor: Actor, command: Command| {
            let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: s.data_epoch.clone(), command_id: format!("c{}", s.revision).into(), expected_revision: s.revision, command };
            s.execute(&actor, &envelope).unwrap();
        };
        run(Actor::Orchestrator { generation: 0 }, Command::TitleRequest { request_id: "r".into(), title: "Build it".into() });
        run(Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "t-queued".into(), request_id: "r".into(), title: "Queued".into(), agent_id: None, review_prs: false, dependencies: Default::default(), stack: None, launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")) });
        let message = |s: &DomainState| {
            let d = alondra_domain_model::ReadIndex::build(s);
            let live = alondra_view_model::LiveSnapshot::default();
            let context = alondra_view_model::RenderContext { domain: s, index: &d, live: &live, client: alondra_view_model::Client::Tui, lang: alondra_view_model::Lang::En, transport: alondra_view_model::Transport::Loopback, cursor: "c", rendered_at: "" };
            let view = alondra_views::build(&send_view_key("t-queued"), context).unwrap();
            view_action(&view, |a| a.id.starts_with("msg:") || a.id.starts_with("task_msg:"))
        };
        assert!(s.tasks[&TaskId::from("t-queued")].agent_id.is_none());
        let action = message(&s).expect("a task no node runs takes messages");
        let id = alondra_view_model::action_id::ActionId::parse(&action.id).unwrap();
        assert_eq!((id.verb, id.subject.as_str(), id.extra.as_deref()), (alondra_view_model::action_id::Verb::TaskMsg, "t-queued", None), "it is kept on the task");
        let alondra_view_model::Input::Text { placeholder, .. } = &action.input else { panic!("a message takes text") };
        assert!(placeholder.contains("reads it when it starts"), "{placeholder}");
        let answer = serde_json::json!({"outcome": "applied", "stamp": "Message kept: the task's node reads it when it starts"});
        assert_eq!(sent_notice(&answer, "t-queued"), "Message kept: the task's node reads it when it starts");
        let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: s.data_epoch.clone(), command_id: "cancel".into(), expected_revision: s.revision, command: Command::CancelTask { task_id: "t-queued".into(), reason: None } };
        s.execute(&Actor::User { user_id: "u".into() }, &envelope).unwrap();
        assert!(message(&s).is_none(), "an ended task takes none");
    }

    #[test]
    fn the_node_limit_takes_only_what_this_macs_settings_offer() {
        crate::i18n::set_for_this_thread(crate::i18n::Lang::En);
        let s = world();
        let d = alondra_domain_model::ReadIndex::build(&s);
        let live = alondra_view_model::LiveSnapshot {
            pacing: Some(alondra_view_model::LivePacing { working: 2, limit: 11, fixed: None, auto: 11, most: 22, memory_free: Some(40), tight: false,
                queued: vec![], paused: vec![] }),
            ..Default::default()
        };
        let context = alondra_view_model::RenderContext { domain: &s, index: &d, live: &live, client: alondra_view_model::Client::Tui, lang: alondra_view_model::Lang::En, transport: alondra_view_model::Transport::Loopback, cursor: "c", rendered_at: "" };
        let view = alondra_views::build("machine", context).unwrap();
        let action = node_limit_action(&view).expect("the machine view offers the limit");
        assert!(action.id.starts_with("set_limit:limit@"), "{}", action.id);
        assert_eq!(node_limit_option(&action, " Auto ").unwrap(), "auto");
        assert_eq!(node_limit_option(&action, "22").unwrap(), "22");
        for refused in ["0", "23", "four", ""] {
            let error = node_limit_option(&action, refused).unwrap_err().to_string();
            assert!(error.contains("auto or a number from 1 to 22 on this Mac"), "{refused}: {error}");
        }
    }
}
