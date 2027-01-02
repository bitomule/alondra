// implements: task-screens
use super::{
    Action, BuildError, Input, Item, Link, Presentation, RenderContext, Row, Section, Style,
    VIEWS_PROTOCOL, View,
    action_id::{ActionId, Verb},
    text::t,
};

pub(super) fn view(
    name: &str,
    key: &str,
    title: Option<String>,
    context: &RenderContext<'_>,
    sections: Vec<Section>,
) -> View {
    View {
        protocol: VIEWS_PROTOCOL,
        data_epoch: context.domain.data_epoch.0.clone(),
        view: name.into(),
        key: key.into(),
        client: context.client,
        version: String::new(),
        cursor: context.cursor.into(),
        title,
        status: super::status::build(context),
        sections,
        empty: None,
        notices: vec![],
        service: None,
        account_configuration: None,
        first_cards: vec![],
        tabs: vec![],
        summary: None,
    }
}

pub(super) fn section(id: &str, title: Option<String>, items: Vec<Item>) -> Section {
    Section {
        id: id.into(),
        title,
        count: None,
        collapsed: false,
        items,
        card_ids: vec![],
        card_waits: vec![],
        more: None, style: None, actions: vec![], tab: None, only: None,
    }
}

pub(super) fn row(
    id: &str,
    key: &str,
    icon: super::Icon,
    title: String,
    subtitle: Option<String>,
) -> Row {
    Row {
        account: None, model: None,
        id: id.into(),
        link: Some(Link::View { key: key.into() }),
        icon,
        title,
        subtitle,
        badges: vec![],
        trailing: None,
        depth: 0,
        struck: false,
        kind: None,
        children: vec![],
        folded: false,
        actions: vec![],
        worktrees: vec![],
        listed_in: None,
    }
}

pub(super) fn state_tone(state: &str) -> super::Tone {
    use super::Tone;
    match state {
        "needs_you" => Tone::Warning,
        "your_turn" => Tone::YourTurn,
        "in_review" | "for_your_review" | "awaiting_blocker" | "waiting_merge" | "waiting_machine"
        | "waiting_dependency" | "closing" | "defining" => Tone::Info,
        "running" | "working" | "busy" | "free" | "waiting_answer" | "running_commands" => Tone::Accent,
        "done" | "delivered" => Tone::Success,
        "cancelled" | "not_started" | "connected" | "idle" => Tone::Neutral,
        "offline" => Tone::Critical,
        _ => Tone::Neutral,
    }
}

pub(super) use alondra_view_model::text::effort_label;

/// The place in the gate's queue of a task that waits there, whether it has a node or not.
pub(super) fn gate_queued<'a>(task: &alondra_domain_model::Task, context: &'a RenderContext<'_>) -> Option<&'a super::LiveQueued> {
    context.live.pacing.as_ref()?.queued.iter().find(|queued| queued.task_id == task.id.0)
}

/// What the disk's wait says, when the gate holds the task's start or its node's return for room on
/// a disk: the task then reads `WaitingCapacity(Disk)`, whatever its lifecycle says.
pub(super) fn held_for_disk(task: &alondra_domain_model::Task, context: &RenderContext<'_>) -> Option<String> {
    disk_fact(&gate_queued(task, context)?.hold, context.lang)
}

/// The wait of a hold by a disk: the Mac's own or a volume builds write to.
pub(super) fn disk_fact(hold: &super::LiveHold, lang: super::Lang) -> Option<String> {
    match hold {
        super::LiveHold::Disk { free, needed, holders } => Some(disk_room_fact(*free, *needed, holders, lang)),
        super::LiveHold::BuildDisk { free, needed, name, via } => {
            let (free, needed) = (alondra_core::machine_incident::bytes_text(*free, lang), alondra_core::machine_incident::bytes_text(*needed, lang));
            Some(super::text::tf!(lang, "Disk “{name}” · {free} free of {needed} needed · reached through {via}",
                "Disco «{name}» · {free} libres de {needed} necesarios · se llega por {via}"))
        }
        _ => None,
    }
}

/// «Disk · 3.5 GB free of 13.0 GB needed · reserved by “A” 4.0 GB, “B” 3.0 GB, “C” 2.0 GB and 1
/// more»: the three reservations that hold most, by title.
fn disk_room_fact(free: u64, needed: u64, holders: &[alondra_view_model::LiveDiskHolder], lang: super::Lang) -> String {
    use alondra_core::machine_incident::bytes_text;
    let (free, needed) = (bytes_text(free, lang), bytes_text(needed, lang));
    let room = super::text::tf!(lang, "Disk · {free} free of {needed} needed", "Disco · {free} libres de {needed} necesarios");
    const NAMED: usize = 3;
    let named: Vec<String> = holders.iter().take(NAMED).map(|holder| {
        let bytes = bytes_text(holder.bytes, lang);
        match holder.title.as_deref().or(holder.task_id.as_deref()) {
            Some(title) => super::text::tf!(lang, "“{title}” {bytes}", "«{title}» {bytes}"),
            None => super::text::tf!(lang, "a scheduled run {bytes}", "una ejecución programada {bytes}"),
        }
    }).collect();
    let more = holders.len().saturating_sub(NAMED);
    let by = match (named.split_last(), more) {
        (None, _) => return room,
        (Some((only, [])), 0) => only.clone(),
        (Some((last, rest)), 0) => {
            let rest = rest.join(", ");
            super::text::tf!(lang, "{rest} and {last}", "{rest} y {last}")
        }
        (Some(_), more) => {
            let named = named.join(", ");
            super::text::tf!(lang, "{named} and {more} more", "{named} y {more} más")
        }
    };
    super::text::tf!(lang, "{room} · reserved by {by}", "{room} · reservado por {by}")
}

/// What the task of a node that runs through the Agent SDK does, from its lifecycle; `None` for a
/// node of `claude --bg`, whose phase says it.
pub(super) fn sdk_live<'a>(agent: &alondra_domain_model::AgentId, context: &'a RenderContext<'_>) -> Option<Option<&'a alondra_domain::LiveState>> {
    let node = context.index.node(agent).filter(|node| node.through_sdk)?;
    Some(node.task.as_ref().and_then(|task| context.reading(task)).and_then(|read| read.live.as_ref()))
}

pub(super) fn ordinal(position: usize, lang: super::Lang) -> String {
    match lang {
        super::Lang::Es => format!("{position}.º"),
        super::Lang::En => {
            let suffix = match (position % 10, position % 100) {
                (1, 11) | (2, 12) | (3, 13) => "th",
                (1, _) => "st",
                (2, _) => "nd",
                (3, _) => "rd",
                _ => "th",
            };
            format!("{position}{suffix}")
        }
    }
}

/// The node's turn is running, as its task's lifecycle says.
pub(super) fn working(agent: &str, context: &RenderContext<'_>) -> bool {
    let agent = alondra_domain_model::AgentId(agent.into());
    matches!(sdk_live(&agent, context), Some(Some(alondra_domain::LiveState::Working(alondra_domain::Worker::Turn))))
}

/// The task's pause, if its node is paused.
pub(super) fn paused<'a>(task: &alondra_domain_model::Task, context: &'a RenderContext<'_>) -> Option<&'a super::LivePaused> {
    if task.state.terminal() { return None; }
    let paused = context.live.pacing.as_ref()?.paused.iter().find(|paused| paused.task_id == task.id.0)?;
    let node_paused = || task.agent_id.as_ref().is_some_and(|agent| context.domain.node_pause(agent).is_some());
    (paused.session.is_none() || node_paused()).then_some(paused)
}

/// "Claude API error at 14:05 · retries at 14:07 (attempt 2 of 3)", or the wait for the API to come back.
pub(super) fn api_wait_label(paused: &super::LivePaused, context: &RenderContext<'_>) -> String {
    use super::{LivePauseReason, text::tf};
    let lang = context.lang;
    let since = match paused.reason {
        LivePauseReason::ApiOutage => {
            let since = past_time(&paused.at, context, Past::Since);
            tf!(lang, "Waiting for the Claude service {since}", "Esperando al servicio de Claude {since}")
        }
        _ => {
            let at = past_time(&paused.at, context, Past::At);
            tf!(lang, "Claude API error {at}", "Error de la API de Claude {at}")
        }
    };
    let of = alondra_domain_model::API_RETRIES.len();
    match (&paused.retry, paused.reason) {
        (Some(retry), LivePauseReason::ApiError) => {
            let (when, attempt) = (&retry.at, retry.attempt);
            format!("{since} · {}", tf!(lang, "retries at {when} (attempt {attempt} of {of})", "reintenta a las {when} (intento {attempt} de {of})"))
        }
        (Some(retry), _) => {
            let when = &retry.at;
            format!("{since} · {}", tf!(lang, "tries again at {when}", "vuelve a probar a las {when}"))
        }
        (None, _) => since,
    }
}

/// The error of the scheduled launch that should have started this task and did not.
pub(super) fn failed_launch<'a>(task: &alondra_domain_model::Task, context: &'a RenderContext<'_>) -> Option<&'a str> {
    if task.state != alondra_domain_model::TaskState::NotStarted || task.agent_id.is_some() { return None; }
    context.index.failed_launch(&task.id)
}

/// "Scheduled" on a task a scheduled run created, so it reads apart from the work the user asked for.
pub(super) fn scheduled_mark(task: &alondra_domain_model::Task, context: &RenderContext<'_>) -> Option<super::Label> {
    let lang = context.lang;
    context.index.scheduled(&task.id).then(|| super::Label {
        text: super::text::t!(lang, "Scheduled", "Programada").into(),
        tone: super::Tone::Neutral,
        elapsed: None,
    })
}

/// How long the task has been running since it first started, for the client to count, or how long it took once over.
/// Clients that do not count it read the text: "running since 10:05", "took 1 h 05 min", or "since 10:05", "1 h 05 min"
/// when the row already `named` what it measures.
pub(super) fn elapsed_mark(task: &alondra_domain_model::Task, named: bool, context: &RenderContext<'_>) -> Option<super::Label> {
    use super::text::tf;
    let start = context.live.task_started.get(&task.id.0)?;
    let lang = context.lang;
    let text = match start.ran_secs {
        Some(secs) => {
            let took = super::text::short_duration(secs);
            if named { took } else { tf!(lang, "took {took}", "duró {took}") }
        }
        None => {
            let at = start.since.get(11..16).unwrap_or_default();
            if named { tf!(lang, "since {at}", "desde las {at}") } else { tf!(lang, "running since {at}", "en marcha desde las {at}") }
        }
    };
    Some(super::Label {
        text,
        tone: super::Tone::Neutral,
        elapsed: Some(super::Elapsed { since: start.since.clone(), until: start.until.clone() }),
    })
}

/// A task whose node the user closed and nobody took over yet.
pub(super) fn node_closed(task: &alondra_domain_model::Task, context: &super::RenderContext<'_>) -> bool {
    task.state == alondra_domain_model::TaskState::NotStarted && task.agent_id.is_none() && !task.archived
        && context.live.closed_tasks.contains(&task.id.0)
}

/// The revision of a button that is judged by how things are when it arrives, whatever the person
/// saw: it does not move with what happens elsewhere, so neither does the version of its view.
pub(super) const ANY_MOMENT: u64 = 0;

pub(super) fn action(
    verb: Verb,
    subject: &str,
    revision: u64,
    label: &str,
    style: Style,
) -> Option<Action> {
    let id = match ActionId::new(verb, subject, revision, None) {
        Ok(id) => id.to_string(),
        Err(_) => {
            use std::io::Write as _;
            let _ = writeln!(std::io::stderr(), "Alondra omitted an action with an invalid identifier ({verb:?})");
            return None;
        }
    };
    Some(Action {
        id,
        label: label.into(),
        style,
        role: Some(style.role()),
        option_id: None,
        description: None,
        presentation: Presentation::Button,
        options: vec![],
        input: Input::None,
        attachments: false,
        comments: None,
        confirm: None,
        enabled: true,
        disabled_reason: None,
        stamp: None,
        key: None,
        link: None,
        resolves_card: false,
    })
}

pub(super) fn view_link(key: &str, label: &str) -> Action {
    Action {
        id: String::new(),
        label: label.into(),
        style: Style::Plain,
        role: Some(Style::Plain.role()),
        option_id: None,
        description: None,
        presentation: Presentation::Button,
        options: vec![],
        input: Input::None,
        attachments: false,
        comments: None,
        confirm: None,
        enabled: true,
        disabled_reason: None,
        stamp: None,
        key: None,
        link: Some(Link::View { key: key.into() }),
        resolves_card: false,
    }
}

pub(super) fn id(value: &str) -> Result<&str, BuildError> {
    if super::card::plain_id(value) {
        Ok(value)
    } else {
        Err(BuildError::InvalidKey)
    }
}

pub(super) fn key_param(
    key: &str,
    prefix: &str,
    param: &str,
) -> Result<Option<String>, BuildError> {
    if key == prefix {
        return Ok(None);
    }
    let rest = key
        .strip_prefix(prefix)
        .and_then(|tail| tail.strip_prefix('?'))
        .ok_or(BuildError::InvalidKey)?;
    let value = rest
        .strip_prefix(param)
        .and_then(|tail| tail.strip_prefix('='))
        .ok_or(BuildError::InvalidKey)?;
    if value.len() > 768 || value.bytes().any(|b| b < 0x20 || b == b'&') {
        return Err(BuildError::InvalidKey);
    }
    Ok(Some(decode_component(value)?))
}

pub(super) fn decode_component(value: &str) -> Result<String, BuildError> {
    let mut decoded = Vec::with_capacity(value.len());
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' => {
                let pair = bytes
                    .get(index + 1..index + 3)
                    .ok_or(BuildError::InvalidKey)?;
                let hex = |byte: u8| match byte {
                    b'0'..=b'9' => Some(byte - b'0'),
                    b'a'..=b'f' => Some(byte - b'a' + 10),
                    b'A'..=b'F' => Some(byte - b'A' + 10),
                    _ => None,
                };
                decoded.push(
                    (hex(pair[0]).ok_or(BuildError::InvalidKey)? << 4)
                        | hex(pair[1]).ok_or(BuildError::InvalidKey)?,
                );
                index += 3;
            }
            b'+' => {
                decoded.push(b' ');
                index += 1;
            }
            byte => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    if decoded.len() > 256 || decoded.iter().any(|byte| *byte < 0x20 || *byte == 0x7f) {
        return Err(BuildError::InvalidKey);
    }
    String::from_utf8(decoded).map_err(|_| BuildError::InvalidKey)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Tone;

    #[test]
    fn your_turn_has_its_own_tone() {
        assert_ne!(state_tone("your_turn"), state_tone("idle"));
        assert_eq!(state_tone("your_turn"), Tone::YourTurn);
    }
}

/// The Task a node is on: its open one, else the last it had. A node works on one Task at a time;
/// state saved before that rule may still give it several open ones, and the newest stands for it.
pub(super) fn current_task<'a>(context: &'a RenderContext<'_>, agent_id: &alondra_domain_model::AgentId) -> Option<&'a alondra_domain_model::Task> {
    context.node_task(agent_id)
}

pub(super) fn agent_label(agent_id: &alondra_domain_model::AgentId, context: &RenderContext<'_>) -> String {
    let domain = context.domain;
    let name = domain.agents.get(agent_id).map(|agent| agent.name.as_str());
    if name.is_some_and(|name| !name.starts_with("scheduled/")) {
        return name.unwrap_or_default().into();
    }
    context.index.schedule_title(agent_id, name).map(str::to_owned)
        .or_else(|| current_task(context, agent_id).map(|task| task.title.clone()))
        .unwrap_or_else(|| t!(context.lang, "Node", "Nodo").into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OrchestratorState { Working, Failed, Idle }

pub(super) fn orchestrator_state(context: &RenderContext<'_>) -> OrchestratorState {
    match context.live.orchestrator.as_ref() {
        Some(live) if live.working => OrchestratorState::Working,
        Some(live) if live.summary.is_some() => OrchestratorState::Failed,
        _ => OrchestratorState::Idle,
    }
}


/// How a past time is introduced: «at 09:15» or «since 09:15».
#[derive(Clone, Copy)]
pub(super) enum Past {
    At,
    Since,
}

/// A past moment, given as a local ISO time, by the day the reader knows it by: the hour alone today,
/// then yesterday, the weekday within the last week and the date before that.
pub(super) fn past_time(at: &str, context: &RenderContext<'_>, past: Past) -> String {
    use super::{Lang, text::tf};
    let lang = context.lang;
    let clock = at.get(11..16).unwrap_or(at);
    let today = context.live.observed_at.and_then(|now| {
        day_number(&alondra_foundation::log::local_iso(now.div_euclid(1000) as _, 0))
    });
    let day = day_number(at).zip(today).and_then(|(day, today)| {
        let weekday = (day + 4).rem_euclid(7) as usize;
        let month = at.get(5..7)?.parse::<usize>().ok()?.checked_sub(1)?;
        let number = at.get(8..10)?.parse::<u32>().ok()?;
        let on = |name: String| match past {
            Past::At => format!("on {name}"),
            Past::Since => name,
        };
        match today - day {
            1 => Some(t!(lang, "yesterday", "ayer").to_owned()),
            2..=6 => Some(match lang {
                Lang::Es => format!("el {}", ["domingo", "lunes", "martes", "miércoles", "jueves", "viernes", "sábado"][weekday]),
                Lang::En => on(["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"][weekday].into()),
            }),
            7.. => match lang {
                Lang::Es => ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"]
                    .get(month).map(|month| format!("el {number} {month}")),
                Lang::En => ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
                    .get(month).map(|month| on(format!("{number} {month}"))),
            },
            _ => None,
        }
    });
    match day {
        Some(day) => {
            let moment = tf!(lang, "{day} at {clock}", "{day} a las {clock}");
            match past {
                Past::At => moment,
                Past::Since => tf!(lang, "since {moment}", "desde {moment}"),
            }
        }
        None => match past {
            Past::At => tf!(lang, "at {clock}", "a las {clock}"),
            Past::Since => tf!(lang, "since {clock}", "desde las {clock}"),
        },
    }
}

/// The day of a local ISO time, counted from 1 January 1970.
fn day_number(at: &str) -> Option<i64> {
    let part = |range: std::ops::Range<usize>| at.get(range)?.parse::<i64>().ok();
    let (year, month, day) = (part(0..4)?, part(5..7)?, part(8..10)?);
    let year = if month <= 2 { year - 1 } else { year };
    let (era, of_era) = (year.div_euclid(400), year.rem_euclid(400));
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    Some(era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468)
}
