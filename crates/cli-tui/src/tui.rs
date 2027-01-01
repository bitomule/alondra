// implements: tui-task-lists
mod agents;
mod bindings;
mod commands;
mod clipboard;
mod crash_report;
mod draw;
mod dropped;
mod elicitation_form;
mod files;
mod help_gauges;
mod identity;
mod inbox;
mod input;
mod keys;
mod leave;
mod mcp_sign_in;
pub(crate) mod md;
mod pictures;
mod optimistic;
mod palette;
mod restore;
mod rules;
mod failed_views;
mod search;
mod section_pages;
mod sheet;
mod selection;
mod spec_check;
mod spec_colors;
mod spec_draw;
mod spec_editor;
mod spec_map;
mod mcp_servers;
mod metrics;
mod tasks;
mod terminal_query;
mod title;
mod updated;
mod usage_banner;
mod usage_sheet;
mod outbox;
mod unsent;
mod version_watch;
mod view_feed;
pub mod connection;
mod view_render;
mod work;

#[cfg(test)]
#[path = "tui/tests/help_gauges.rs"]
mod help_gauges_tests;
#[cfg(test)]
#[path = "tui/tests/copy.rs"]
mod copy_tests;
#[cfg(test)]
#[path = "tui/tests/keyhints.rs"]
mod keyhints;
#[cfg(test)]
#[path = "tui/tests/metrics.rs"]
mod metrics_tests;
#[cfg(test)]
#[path = "tui/tests/parity.rs"]
mod parity;
#[cfg(test)]
#[path = "tui/tests/quit.rs"]
mod quit_tests;
#[cfg(test)]
#[path = "tui/tests/screens.rs"]
mod screens;
#[cfg(test)]
#[path = "tui/tests/settings_screen.rs"]
mod settings_screen_tests;
#[cfg(test)]
#[path = "tui/tests/sheets.rs"]
mod sheet_tests;
#[cfg(test)]
#[path = "tui/tests/shots.rs"]
mod shots;
#[cfg(test)]
#[path = "tui/tests/task_screens.rs"]
mod task_screens_tests;
#[cfg(test)]
#[path = "tui/tests/new_request_composer.rs"]
mod new_request_composer_tests;
#[cfg(test)]
#[path = "tui/tests/images.rs"]
mod images_tests;
#[cfg(test)]
#[path = "tui/tests/commands.rs"]
mod commands_tests;

#[cfg(test)]
#[path = "tui/tests/spec_map.rs"]
mod spec_map_tests;
#[cfg(test)]
#[path = "tui/tests/spec_editor.rs"]
mod spec_editor_tests;

#[cfg(test)]
#[path = "tui/tests/shell.rs"]
mod shell_tests;
#[cfg(test)]
#[path = "tui/tests/unsent.rs"]
mod unsent_tests;
#[cfg(test)]
#[path = "tui/tests/card_audit.rs"]
mod card_audit;
#[cfg(test)]
#[path = "tui/tests/task_lists.rs"]
mod task_lists_tests;
#[cfg(test)]
#[path = "tui/tests/card_gallery.rs"]
mod card_gallery;
#[cfg(test)]
mod views_tests;

/// The card an action came from and what it says while it runs.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Acting {
    pub origin: Key,
    pub stamp: Option<String>,
    /// The server's `resolves_card`: the card leaves the list the moment the action is sent.
    pub hides: bool,
    /// The action's label, which the notice names when the answer does not arrive.
    #[serde(default)]
    pub label: String,
}

#[derive(Debug)]
enum ViewActionReply {
    Outcome(Outcome),
    /// A command of the map that also says what to open.
    Opening(Outcome, SpecOpen),
}

fn view_action_result(value: serde_json::Value) -> std::result::Result<ViewActionReply, Delivery> {
    let open = value.get("open").and_then(|open| serde_json::from_value::<SpecOpen>(open.clone()).ok());
    let ViewActionReply::Outcome(outcome) = view_outcome(value)? else { return Err(Delivery::Answered(None)) };
    Ok(match open {
        Some(open) => ViewActionReply::Opening(outcome, open),
        None => ViewActionReply::Outcome(outcome),
    })
}

fn view_outcome(value: serde_json::Value) -> std::result::Result<ViewActionReply, Delivery> {
    if let Some(outcome) = value
        .get("result")
        .and_then(|result| serde_json::from_value::<Outcome>(result.clone()).ok())
    {
        return Ok(ViewActionReply::Outcome(outcome));
    }
    let message = |fallback: &str| value["message"].as_str().unwrap_or(fallback).to_owned();
    let outcome = match value["outcome"].as_str() {
        Some("applied") => Outcome {
            kind: OutcomeKind::Done,
            title: value["stamp"]
                .as_str()
                .unwrap_or(tr!("Done", "Hecho"))
                .to_owned(),
            body: None,
            next: None,
        },
        Some("rejected" | "no_longer_available") => Outcome {
            kind: OutcomeKind::Refused,
            title: message(tr!(
                "Action could not be completed",
                "No se pudo completar la acción"
            )),
            body: None,
            next: None,
        },
        _ => {
            return Err(Delivery::Answered(None));
        }
    };
    Ok(ViewActionReply::Outcome(outcome))
}

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::stdout;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::{Duration, Instant};

use alondra_domain_model::{
    AgentId, AttachmentRef, AvailableAction, Command, DeliveryTarget, Interaction, InteractionId,
    Revision, TaskId,
};
use alondra_core::now_millis;
use crate::client::Delivery;
use alondra_view_model::spec_editor::{SpecFilesPart, SpecOpen};
use alondra_view_model::{AttachmentKind, Outcome, OutcomeKind, Status as ViewStatus, View as ViewDocument};
use anyhow::Result;
use crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers,
};
use crossterm::execute;
use crossterm::terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate};
use ratatui::DefaultTerminal;
use serde_json::{Value, json};

use crate::client::{Client, Target as MacTarget};
use crate::i18n;
use crate::routes::urlencode;
use crate::ops;
use crate::runtime::{Activity, Runtime, TaskHistory};
use dropped::{Chip, Upload};
use input::TextInput;
use failed_views::FailedViews;
use section_pages::Loaded;
pub use search::Search;
use keys::{Cmd, Keymap};
use md::Block;

const SETTLE_MS: i64 = 700;
const FLASH_MS: i64 = 4500;
const ENDED_GROUPS: [&str; 2] = ["finished", "cancelled"];
/// How long a notice that an answer did not arrive stays on screen.
const NOTICE_MS: i64 = 12_000;
const CLOCK_MS: i64 = 20_000;
const IDLE_POLL: Duration = Duration::from_millis(250);
const ACTIVITY_EVERY: Duration = Duration::from_secs(30);
/// Threads move with every tool call, which does not move the domain: the open agent asks again this often.
const THREADS_EVERY_MS: i64 = 10_000;
const PREVIEW_PIXELS: u32 = 480;
const PAIRING_POLL: Duration = Duration::from_secs(2);
const PAIRING_ARMING: Duration = Duration::from_millis(1500);

/// An inbox item by the id the daemon gave it.
#[derive(Clone, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize)]
pub struct Key(pub String);

#[derive(Clone, Copy, PartialEq)]
pub enum Screen {
    Inbox,
    Tasks,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pane {
    List,
    Detail,
}

/// What the last frame drew for a scrollable pane: rows visible, rows of content, and whether it was on screen.
#[derive(Clone, Copy, Default)]
pub struct View {
    pub h: usize,
    pub total: usize,
    pub shown: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlashKind {
    Success,
    Pending,
    Error,
}

pub struct Flash {
    pub text: String,
    pub kind: FlashKind,
    pub at: i64,
    pub ttl: i64,
}

/// A question the user answers with ⏎ or Esc before an action runs.
#[derive(Clone, Debug)]
pub struct Modal {
    pub title: String,
    pub body: String,
    pub button: String,
    /// What Esc does in words, when the view names it.
    pub cancel: Option<String>,
    pub destructive: bool,
    then: ModalThen,
}

#[derive(Clone, Debug)]
enum ModalThen {
    Action {
        action: Box<alondra_view_model::Action>,
        option_id: Option<String>,
        selected: Key,
        epoch: String,
    },
    Changed {
        request: Value,
        action_id: String,
        hides: bool,
        origin: Option<Key>,
        review: Option<Key>,
        label: String,
    },
    Quit,
    /// Opens the message that was not sent in the composer, as the user wrote it.
    EditDraft(u64),
}

/// A device asking to use Alondra on this Mac, as `/devices/pending` lists it.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct PendingDevice {
    pub id: String,
    pub name: String,
    pub code: String,
    pub expires_at_ms: i64,
}

#[derive(serde::Deserialize)]
struct PendingDevices {
    pending: Vec<PendingDevice>,
}

/// One Mac this terminal is connected to, as its tab in the header shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct MacTab {
    pub name: String,
    pub status: MacStatus,
    pub attention: usize,
    pub active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MacStatus {
    Here,
    Lan,
    Tailscale,
    Direct,
    Relay,
    Connecting,
    Offline,
}

impl MacStatus {
    pub fn label(self) -> Option<&'static str> {
        match self {
            MacStatus::Here => None,
            MacStatus::Lan => Some(tr!("On the local network", "En la red local")),
            MacStatus::Tailscale => Some(tr!("Through Tailscale", "Por Tailscale")),
            MacStatus::Direct => Some(tr!("Direct connection", "Conexión directa")),
            MacStatus::Relay => Some(tr!("Through the relay", "Por el relay")),
            MacStatus::Connecting => Some(tr!("Connecting…", "Conectando…")),
            MacStatus::Offline => Some(tr!("Offline", "Sin conexión")),
        }
    }

    fn direct(connection: connection::Connection, now: i64, route: Option<alondra_client_port::transport::RouteKind>) -> Self {
        use alondra_client_port::transport::RouteKind;
        if connection.notice_due(now) {
            return MacStatus::Offline;
        }
        match (connection.is_online(), route) {
            (true, Some(RouteKind::Lan)) => MacStatus::Lan,
            (true, Some(RouteKind::Tailscale)) => MacStatus::Tailscale,
            (true, Some(RouteKind::Direct)) => MacStatus::Direct,
            (true, Some(RouteKind::Relay)) => MacStatus::Relay,
            _ => MacStatus::Connecting,
        }
    }
}

pub struct Comment {
    pub block: usize,
    pub quote: String,
    pub text: String,
}

#[derive(Default)]
pub struct Review {
    pub comments: Vec<Comment>,
    pub general: String,
    pub chips: Vec<Chip>,
}

impl Review {
    pub fn is_empty(&self) -> bool {
        self.comments.is_empty() && self.general.trim().is_empty() && self.chips.is_empty()
    }

    pub fn count(&self) -> usize {
        self.comments.len() + usize::from(!self.general.trim().is_empty()) + self.chips.len()
    }

    fn feedback(&self) -> String {
        let pairs: Vec<(String, String)> = self
            .comments
            .iter()
            .map(|c| (c.quote.clone(), c.text.clone()))
            .collect();
        md::feedback(&pairs, &self.general, &crate::client::config().name)
    }
}

pub struct Find {
    pub input: TextInput,
    pub editing: bool,
}

impl Find {
    pub fn query(&self) -> String {
        self.input.text().trim().to_lowercase()
    }
}

/// A piece of what the reader shows: Markdown, or a stored file loaded by its content route.
pub enum Part {
    Text(String),
    /// `kind` and `size` come with a card's attachment; a document's own content has neither.
    File { name: String, route: String, kind: Option<AttachmentKind>, size: Option<u64> },
    /// A spec's or a decision's sheet, drawn again as the reader folds and unfolds it.
    Sheet(Box<alondra_view_model::Item>),
    /// The parts of a card drawn as they are: its subject, its options, a heading.
    Blocks(Vec<md::Block>),
    /// A folded part of a card, opened and closed from its heading.
    Folded { key: String, title: String, body: String },
}

impl Part {
    fn attachment(attachment: &alondra_view_model::Attachment) -> Self {
        Part::File {
            name: attachment.name.clone(),
            route: attachment.fetch.clone(),
            kind: Some(attachment.kind),
            size: Some(attachment.size),
        }
    }

    /// What the part reads from `App::files`.
    fn key(&self) -> Option<String> {
        match self {
            Part::Text(_) | Part::Sheet(_) | Part::Blocks(_) | Part::Folded { .. } => None,
            Part::File { route, .. } => Some(route.clone()),
        }
    }
}

pub struct Reader {
    pub key: Key,
    pub agent: String,
    /// The task the card came from, so comments still reach its node if the card goes away.
    task_id: Option<alondra_domain_model::TaskId>,
    pub title: String,
    pub kind: String,
    pub glyph: &'static str,
    pub color: ratatui::style::Color,
    /// A card's first line, drawn on the reader's top edge; empty for a document.
    header: Vec<ratatui::text::Span<'static>>,
    parts: Vec<Part>,
    pub blocks: Vec<Block>,
    pub cursor: usize,
    pub scroll: usize,
    pub ranges: Vec<(usize, usize)>,
    pub view_h: usize,
    pub total: usize,
    pub find: Option<Find>,
    /// The numbered list of what the selected block opens, when it opens more than one thing.
    pub picking: bool,
    /// What the numbered list is for: copying the target instead of opening it.
    pub copying: bool,
    /// The block the next frame scrolls to the top.
    pub show_from: Option<usize>,
    /// What the reader folded or unfolded in the sheets, from how the daemon sent them.
    folds: BTreeSet<String>,
}

impl Reader {
    fn step(&mut self, d: isize) {
        let mut i = self.cursor as isize;
        loop {
            i += d;
            if i < 0 || i >= self.blocks.len() as isize {
                return;
            }
            if self.blocks[i as usize].selectable() {
                self.cursor = i as usize;
                return;
            }
        }
    }

    fn down(&mut self) {
        match self.ranges.get(self.cursor) {
            Some(&(_, e)) if e > self.scroll + self.view_h => self.scroll += 1,
            _ => self.step(1),
        }
    }

    fn up(&mut self) {
        match self.ranges.get(self.cursor) {
            Some(&(s, _)) if s < self.scroll => self.scroll -= 1,
            _ => self.step(-1),
        }
    }

    fn top(&mut self) {
        self.cursor = 0;
        self.scroll = 0;
        self.settle_cursor();
    }

    fn bottom(&mut self) {
        self.cursor = self.blocks.len().saturating_sub(1);
        if !self.blocks.get(self.cursor).is_some_and(Block::selectable) {
            self.step(-1);
        }
        self.scroll = self.total.saturating_sub(self.view_h);
    }

    /// Scrolls by lines, and moves the block cursor only when its block leaves the screen.
    fn scroll_by(&mut self, d: isize) {
        if self.ranges.is_empty() {
            return self.step(d.signum());
        }
        let (h, max) = (self.view_h.max(1), self.total.saturating_sub(self.view_h));
        self.scroll = (self.scroll as isize + d).clamp(0, max as isize) as usize;
        let (top, bottom) = (self.scroll, self.scroll + h);
        let fits = |&(s, e): &(usize, usize)| s >= top && e <= bottom;
        let covers = |&(s, e): &(usize, usize)| s <= top && e >= bottom;
        if self
            .ranges
            .get(self.cursor)
            .is_some_and(|r| fits(r) || covers(r))
        {
            return;
        }
        let ok = |i: &usize| {
            self.blocks.get(*i).is_some_and(Block::selectable)
                && self.ranges.get(*i).is_some_and(|r| fits(r) || covers(r))
        };
        let n = self.ranges.len();
        let found = if d > 0 {
            (0..n).find(ok)
        } else {
            (0..n).rev().find(ok)
        };
        if let Some(i) = found {
            self.cursor = i;
        } else if let Some(i) = (0..n).find(|&i| {
            self.blocks.get(i).is_some_and(Block::selectable) && self.ranges[i].0 >= top
        }) {
            self.cursor = i;
        }
    }

    fn matches(&self) -> Vec<usize> {
        let Some(q) = self
            .find
            .as_ref()
            .map(Find::query)
            .filter(|q| !q.is_empty())
        else {
            return vec![];
        };
        (0..self.blocks.len())
            .filter(|&i| {
                self.blocks[i].selectable() && self.blocks[i].plain().to_lowercase().contains(&q)
            })
            .collect()
    }

    fn jump(&mut self, forward: bool, include_current: bool) -> bool {
        let hits = self.matches();
        let c = self.cursor;
        let next = if forward {
            hits.iter()
                .find(|&&i| i > c || (include_current && i == c))
                .or(hits.first())
        } else {
            hits.iter().rev().find(|&&i| i < c).or(hits.last())
        };
        match next {
            Some(&i) => {
                self.cursor = i;
                if let Some(&(s, _)) = self.ranges.get(i) {
                    self.scroll = s.saturating_sub(1);
                }
                true
            }
            None => false,
        }
    }

    fn settle_cursor(&mut self) {
        self.cursor = self.cursor.min(self.blocks.len().saturating_sub(1));
        if !self.blocks.get(self.cursor).is_some_and(Block::selectable) {
            self.step(1);
        }
    }
}

/// What the composer's text becomes. Each carries the subject and revision it was opened on, so a
/// change elsewhere never sends the text to something else.
#[derive(serde::Serialize, serde::Deserialize)]
pub enum Target {
    ViewAction {
        action_id: String,
        label: String,
        data_epoch: String,
        option_id: Option<String>,
        required: bool,
        allow_attachments: bool,
        acting: Option<Acting>,
        /// The reader whose comments this sends.
        #[serde(default)]
        review: Option<Key>,
        /// A secret: drawn hidden, and never kept for the next process.
        #[serde(default)]
        secret: bool,
        /// What the action is about besides the words, sent with them as its fields.
        #[serde(default)]
        fields: std::collections::BTreeMap<String, String>,
    },
    /// A message to an agent or the orchestrator; the text is filled in when it is sent.
    Message {
        key: Option<Key>,
        message: ops::Message,
        name: String,
        title: String,
    },
    /// A server form: new work, a schedule. `view` is the view its fields come from.
    Form {
        view: String,
    },
    Comment {
        block: usize,
        quote: String,
    },
    General {
        send: bool,
    },
    /// Where the browser came back to after signing in to an MCP server away from the daemon's
    /// Mac: it carries a one-time code, so it never travels to a restarted process.
    McpReturn {
        card: String,
        server: String,
        url: String,
    },
    AccountPosition,
    /// «What happened?» for a crash report whose issue goes as `failure`; the report is built once
    /// it is sent, empty or not.
    ReportDescription {
        failure: String,
    },
}

pub struct Composer {
    pub target: Target,
    pub input: TextInput,
    pub chips: Vec<Chip>,
    pub form: Option<work::OptionsForm>,
}

impl Target {
    /// A crash report carries only what Alondra collects, so a file dropped on it is pasted as text.
    pub fn takes_files(&self) -> bool {
        !matches!(self, Target::ReportDescription { .. })
    }
}

#[cfg(test)]
impl Msg {
    /// The screen's view as the answer to the newest request.
    fn home(result: Result<ViewDocument, crate::client::availability::ViewFailure>) -> Msg {
        Msg::ViewHome(u64::MAX, result)
    }
}

enum Msg {
    /// The screen's view, or why it could not be read; the ticket orders its request among the
    /// others this instance sent.
    ViewHome(u64, Result<ViewDocument, crate::client::availability::ViewFailure>),
    /// The rows of a folded section, asked for when the user opened it.
    ViewSection {
        section: String,
        key: String,
        result: Result<ViewDocument, String>,
    },
    ViewCard {
        key: String,
        result: Result<ViewDocument, String>,
    },
    ViewFeed(Result<crate::client::ViewsFeed, crate::client::availability::ViewFailure>),
    /// The daemon said which version it is and which views protocols it serves.
    Service(alondra_view_model::Service),
    /// What the binary a restart would run says it is, for that daemon version.
    DiskVersion {
        version: String,
        disk: version_watch::Disk,
    },
    ViewAction {
        request: Value,
        result: Result<ViewActionReply, Delivery>,
    },
    Offline,
    SyncError(String),
    Opened(String),
    TaskActions {
        task: TaskId,
        revision: Revision,
        result: Result<Vec<AvailableAction>, String>,
    },
    /// The daemon's runtime readings; `None` from one that does not serve them.
    Runtime(Option<Box<Runtime>>),
    /// The local daemon's own readings: machine, usage and update state.
    Daemon(Option<Box<Runtime>>),
    /// What the daemon answered to Connect on the card of the tasks waiting for `server`.
    McpOpened {
        card: String,
        server: String,
        result: Result<Value, String>,
    },
    /// A request that is not a domain command: what to flash, or why it failed.
    Posted {
        key: Option<Key>,
        result: Result<String, String>,
    },
    /// The answer to a message kept in `unsent` until its Mac confirms it.
    MessageSent {
        id: u64,
        result: Result<String, (Delivery, String)>,
    },
    File {
        route: String,
        result: Result<files::FileBody, String>,
    },
    Uploaded {
        seq: u64,
        result: Result<AttachmentRef, String>,
    },
    Preview {
        seq: u64,
        image: image::DynamicImage,
    },
    FormView {
        view: String,
        project: Option<String>,
        result: Result<ViewDocument, String>,
    },
    Issues(Result<(Vec<alondra_core::issues::Issue>, Option<String>), String>),
    Threads {
        agent: AgentId,
        threads: Option<Vec<Activity>>,
    },
    History {
        task: TaskId,
        result: Result<TaskHistory, String>,
    },
    PendingDevices(Vec<PendingDevice>),
    DaemonIdentity(identity::Answer),
    PairingAnswered {
        device: PendingDevice,
        allow: bool,
        result: Result<(), String>,
    },
    Report(crash_report::Answer),
    /// One part of the spec files of the editor opened as `open`.
    SpecPart {
        open: u64,
        result: Result<Box<SpecFilesPart>, String>,
    },
    SpecChecked(Box<spec_check::Checked>),
    SpecSaved {
        id: u64,
        result: Result<Value, Delivery>,
    },
    /// What Alondra holds of a file another terminal saved.
    SpecCurrent {
        id: u64,
        result: Result<Box<SpecFilesPart>, String>,
    },
}

pub enum Flow {
    Go,
    Quit,
    /// Quit confirmed over answers still on their way.
    QuitNow,
    NextMac,
}

pub struct App {
    pub home_view: Option<ViewDocument>,
    pub card_view: Option<ViewDocument>,
    /// The numbered list a card's `m` or a menu button opened over its buttons.
    pub card_menu: Option<view_render::Menu>,
    /// The form of the card being accepted, drawn over its buttons.
    pub elicitation: Option<elicitation_form::ElicitationForm>,
    pub view_status: Option<ViewStatus>,
    pub view_data_epoch: Option<String>,
    pub connection: connection::Connection,
    offline_drawn: bool,
    pub loaded: bool,
    pub screen: Screen,
    pub schedules_open: bool,
    /// This Mac's permissions allowed always, open over the Tasks.
    pub rules: Option<rules::Rules>,
    /// The MCP servers of the nodes and projects, open over the list screens.
    pub mcp_servers: Option<mcp_servers::McpServers>,
    /// Keeps Settings' selected row while a server-owned form uses the normal view navigator.
    pub settings_after_view: Option<(mcp_servers::McpServers, usize)>,
    pub crash_report: Option<crash_report::CrashReport>,
    /// What ended tasks cost and how they went, open over the list screens and Settings.
    pub metrics: Option<metrics::Metrics>,
    /// What a key's work leaves the screen to do once it returns, such as an account's sign-in.
    pub pending_flow: Option<Flow>,
    pub sel: Option<Key>,
    sel_idx: usize,
    pub list_scroll: usize,
    list_was_empty: Option<bool>,
    list_emptiness_changed: bool,
    pub detail_scroll: usize,
    settle_until: i64,
    /// What the user did that no view shows yet: one rule for every action this terminal sends.
    optimistic: optimistic::Optimistic,
    /// The detail each answered card had when it left, so it comes back whole if the answer does not arrive.
    left_views: HashMap<Key, ViewDocument>,
    /// Reader comments on their way, by command: they stay until the Mac confirms them.
    review_sends: HashMap<String, Key>,
    /// The card whose comments were just sent, so its closing does not hide that they went.
    review_sent: Option<Key>,
    /// Who the comments of a reader closed on sending go to, for the word that they arrived.
    review_agents: HashMap<Key, String>,
    pub agent_sel: Option<AgentId>,
    agent_idx: usize,
    pub agent_scroll: usize,
    pub agent_detail_scroll: usize,
    pub agent_view: View,
    pub agent_zoom: bool,
    /// A step that takes a second press within a few seconds, until when, and the key that
    /// answers it; Esc or any other key cancels.
    modal: Option<Modal>,
    /// Where the selection landed when each card left: if it is still there when the card comes
    /// back, the user has not moved and the card is selected again.
    left_on: HashMap<Key, Option<Key>>,
    /// A question that arrived while the user was typing or answering another; it opens when
    /// they are done.
    deferred_modal: Option<Modal>,
    pressed: KeyCode,
    /// Every request that is not a domain command, as the tests read what it would have sent.
    #[cfg(test)]
    posted: std::cell::RefCell<Vec<(String, Value)>>,
    #[cfg(test)]
    presence_posted: std::cell::RefCell<Vec<(String, Value)>>,
    /// The direct Mac each background request would have gone to; `None` is this Mac.
    #[cfg(test)]
    spawned: std::cell::RefCell<Vec<Option<String>>>,
    target: MacTarget,
    unsent: unsent::Unsent,
    /// The clock difference with the direct Mac the user was last told about.
    skew_told: Option<i64>,
    /// Every Mac this terminal is connected to, when there is more than one.
    pub macs: Vec<MacTab>,
    /// Devices waiting for this Mac to let them in; only the instance for this Mac asks.
    pub pairing: Vec<PendingDevice>,
    pairing_answered: HashSet<String>,
    pairing_shown: Option<(String, Instant)>,
    pairing_drawn_armed: bool,
    pub search: Option<Search>,
    pub composer: Option<Composer>,
    pub reader: Option<Reader>,
    /// A card with tabs open: its tabs, and the map of its specs when the tab on screen holds it.
    pub shell: Option<spec_map::Shell>,
    pub reviews: HashMap<Key, Review>,
    chip_seq: u64,
    /// What alondrad knows about the Mac and its sessions beyond the domain.
    pub runtime: Option<Runtime>,
    /// The local daemon's machine, usage and update readings from `/daemon`.
    pub daemon: Option<Runtime>,
    /// Where this Mac's instance looks for its daemon; `None` draws no mark.
    pub here: Option<identity::Here>,
    /// Which daemon answered there, by its own word.
    pub daemon_identity: Option<identity::Answer>,
    /// Stored files by content route: text to read, an image to draw, or bytes to leave to the Mac.
    pub files: HashMap<String, Result<files::FileBody, String>>,
    loading: HashSet<String>,
    /// The images of the cards on screen and the composer's previews.
    pub pictures: pictures::Pictures,
    /// Whether the reader writes its links as terminal hyperlinks.
    pub hyperlinks: bool,
    /// What each thread of the selected agent does, as its own route last said.
    pub threads: Option<(AgentId, Vec<Activity>)>,
    threads_asked: Option<(AgentId, Revision, i64)>,
    pub histories: HashMap<TaskId, TaskHistory>,
    history_asked: HashSet<(TaskId, Revision)>,
    activity_told: Option<Instant>,
    pub flash: Option<Flash>,
    /// The text the mouse selects, in the panels the last frame drew.
    pub mouse: selection::Mouse,
    pub help: bool,
    pub help_scroll: usize,
    pub help_view: View,
    pub usage_sheet: bool,
    pub usage_scroll: usize,
    pub usage_view: View,
    pub focus: Pane,
    pub detail_view: View,
    pub task_sel: Option<tasks::TaskKey>,
    task_idx: usize,
    pub task_scroll: usize,
    pub task_detail_scroll: usize,
    pub task_view: View,
    pub task_zoom: bool,
    /// Sections the daemon sends folded that the user opened.
    pub open_sections: BTreeSet<String>,
    /// Rows the daemon sends folded, such as a chain of waiting tasks, that the user opened.
    pub open_rows: BTreeSet<String>,
    /// Views whose checks the user opened under their summary.
    pub open_checks: BTreeSet<String>,
    /// Views whose folded sections the user opened.
    pub open_folds: BTreeSet<String>,
    /// The rows of each opened section, fetched apart: the list view only says how many there are.
    pub(crate) section_pages: BTreeMap<String, Loaded>,
    loading_pages: BTreeMap<String, section_pages::Load>,
    refused: FailedViews,
    /// The detail a search left on screen for a task the list does not show, until the cursor moves.
    kept_detail: Option<String>,
    #[cfg(test)]
    asked_views: std::cell::RefCell<Vec<String>>,
    /// The selected task's controls as the daemon computed them, by the revision they were read at.
    pub task_actions: HashMap<TaskId, (Revision, Vec<AvailableAction>)>,
    task_actions_asked: HashSet<(TaskId, Revision)>,
    /// Interactions read one by one as the user opens them; the projection no longer carries them.
    pub interactions: HashMap<InteractionId, Interaction>,
    pub cmdline: Option<TextInput>,
    keymap: Keymap,
    last_clock: i64,
    tx: SyncSender<Msg>,
    open_views: std::sync::Arc<std::sync::Mutex<HashMap<String, String>>>,
    /// The next ticket a request for the screen's view takes, here or in the views feed.
    view_tickets: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// The ticket of the newest screen view request answered: an older answer arrives too late.
    home_ticket: u64,
    availability_probe: crate::client::availability::AvailabilityProbe,
    card_view_asked: Option<String>,
    screen_view_asked: Option<String>,
    view_navigation: Vec<String>,
    /// Whether this terminal is behind its daemon, and what to do about it.
    pub updated: updated::Watch,
    /// The editor of spec files and what it has not saved yet.
    spec: spec_editor::Specs,
}

pub fn run() -> Result<()> {
    let restored = restore::take();
    crate::pty::reset_terminal_modes();
    let mut terminal = ratatui::init();
    let _ = execute!(stdout(), EnableBracketedPaste);
    selection::capture(true);
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        selection::capture(false);
        previous_hook(info);
    }));
    let picker = terminal_query::picker();
    let (direct, unreadable) = match alondra_client_port::transport::transport().direct_macs() {
        Ok(macs) => (macs, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    let targets = std::iter::once(MacTarget::Local).chain(direct.into_iter().map(MacTarget::Direct));
    let mut macs: Vec<(App, Receiver<Msg>)> = targets
        .map(|target| {
            let (tx, rx) = mpsc::sync_channel::<Msg>(64);
            let mut app = App::with_target(tx, target);
            app.pictures = pictures::Pictures::new(Some(picker.clone()));
            app.hyperlinks = std::env::var("TERM").map_or(true, |term| term != "dumb");
            app.open_outbox(&crate::client::config().home);
            app.start_view_feed();
            (app, rx)
        })
        .collect();
    if let Some(state) = restored {
        take_over(&mut macs, state, now_millis());
    }
    let local = &mut macs[0].0;
    local.start_pairing_feed();
    local.here = Some(identity::Here::of_this_process());
    local.start_identity_feed();
    if let Some(e) = unreadable {
        local.fail(trf!(
            "Could not read the Macs this terminal paired with: {e}",
            "No pude leer los Macs emparejados con este terminal: {e}"
        ));
    }
    let res = main_loop(&mut terminal, macs);
    title::clear(&mut stdout());
    selection::capture(false);
    let _ = execute!(stdout(), DisableBracketedPaste);
    ratatui::restore();
    crate::pty::reset_terminal_modes();
    res
}

fn background_sync_error(error: &anyhow::Error, prefix: &str) -> Msg {
    if error.is::<alondra_client_port::account::AccountBusy>() {
        Msg::Offline
    } else {
        Msg::SyncError(format!("{prefix}{error}"))
    }
}

fn draw(terminal: &mut DefaultTerminal, app: &mut App) -> Result<()> {
    execute!(stdout(), BeginSynchronizedUpdate)?;
    let res = paint(terminal, app);
    execute!(stdout(), EndSynchronizedUpdate)?;
    res
}

/// Ratatui only writes the cells that differ from its last frame, so a cell the terminal changed
/// behind its back stays wrong while nothing redraws it, and an empty list redraws almost nothing.
/// Whenever the list turns into its empty state or back, the screen is cleared and drawn whole.
fn paint<B: ratatui::backend::Backend>(terminal: &mut ratatui::Terminal<B>, app: &mut App) -> Result<()>
where
    B::Error: Send + Sync + 'static,
{
    terminal.draw(|f| draw::draw(f, app))?;
    if std::mem::take(&mut app.list_emptiness_changed) {
        terminal.clear()?;
        terminal.draw(|f| draw::draw(f, app))?;
    }
    Ok(())
}

impl App {
    pub(super) fn note_list_empty(&mut self, empty: bool) {
        self.list_emptiness_changed |= self.list_was_empty.is_some_and(|was| was != empty);
        self.list_was_empty = Some(empty);
    }
}

/// Back from an agent's session: its last frame is still on screen and ratatui does not know,
/// so the whole TUI is drawn over it in one synchronized update, with no blank frame between.
fn repaint(terminal: &mut DefaultTerminal, app: &mut App) -> Result<()> {
    execute!(stdout(), BeginSynchronizedUpdate)?;
    let res = terminal.clear().and_then(|_| {
        app.reconcile();
        terminal.draw(|f| draw::draw(f, app)).map(|_| ())
    });
    execute!(stdout(), EndSynchronizedUpdate)?;
    res?;
    Ok(())
}

fn mac_tabs(macs: &[(App, Receiver<Msg>)], active: usize) -> Vec<MacTab> {
    if macs.len() < 2 {
        return Vec::new();
    }
    macs.iter()
        .enumerate()
        .map(|(i, (app, _))| app.mac_tab(i == active))
        .collect()
}

/// Every Mac's instance stays alive and takes its own messages; only the active one is drawn
/// and gets the keys. Without an answer from this Mac's daemon, the first direct Mac opens.
fn main_loop(terminal: &mut DefaultTerminal, mut macs: Vec<(App, Receiver<Msg>)>) -> Result<()> {
    let mut active = 0;
    let mut chosen = false;
    let mut dirty = true;
    let mut tab_title = title::TerminalTitle::default();
    loop {
        let mut quit = false;
        if dirty {
            let tabs = mac_tabs(&macs, active);
            let app = &mut macs[active].0;
            app.macs = tabs;
            app.reconcile();
            draw(terminal, app)?;
            let attention: Vec<Option<usize>> =
                macs.iter().map(|(app, _)| (!app.offline_shown()).then(|| app.attention())).collect();
            tab_title.show(&mut stdout(), title::text(&attention))?;
            dirty = false;
        }
        if event::poll(IDLE_POLL)? {
            let app = &mut macs[active].0;
            loop {
                match event::read()? {
                    Event::Key(k) if k.kind != KeyEventKind::Release => match app.on_key(k) {
                        Flow::Quit => {
                            quit = true;
                            dirty = true;
                            break;
                        }
                        Flow::QuitNow => return Ok(()),
                        Flow::NextMac => {
                            active = (active + 1) % macs.len();
                            chosen = true;
                            dirty = true;
                            break;
                        }
                        Flow::Go => {}
                    },
                    Event::Paste(s) => app.on_paste(&s),
                    Event::Mouse(mouse) => app.on_mouse(mouse),
                    Event::Resize(..) => app.mouse.clear(),
                    _ => {}
                }
                dirty = true;
                if !event::poll(Duration::ZERO)? {
                    break;
                }
            }
        }
        if quit && quits(&mut macs, active) {
            return Ok(());
        }
        for (app, rx) in &mut macs {
            while let Ok(m) = rx.try_recv() {
                app.on_msg(m);
                dirty = true;
            }
            dirty |= app.on_timers();
        }
        if macs.iter().any(|(app, _)| app.spec.quit_after_saving) && finishes_quit(&mut macs, active) {
            return Ok(());
        }
        if macs[0].0.updated.restart && !macs.iter().any(|(app, _)| app.holds_restart()) {
            restart(terminal, &mut macs)?;
            tab_title.forget();
            dirty = true;
        }
        let local = &macs[0].0;
        if !chosen && macs.len() > 1 && local.connection.is_unreachable() && !local.loaded {
            active = 1;
            chosen = true;
            dirty = true;
        }
    }
}

/// Quitting with answers no Mac has confirmed asks first, since nothing would send them; asked
/// already, quitting again quits.
fn quits(macs: &mut [(App, Receiver<Msg>)], active: usize) -> bool {
    if macs.iter().any(|(app, _)| !app.spec.saves.is_empty()) {
        return quits_with_unsaved_specs(macs, active);
    }
    let unconfirmed: usize = macs.iter().map(|(app, _)| app.optimistic.unconfirmed_count()).sum();
    let app = &mut macs[active].0;
    if unconfirmed == 0 || app.modal.as_ref().is_some_and(|modal| matches!(modal.then, ModalThen::Quit)) {
        return true;
    }
    let body = if unconfirmed == 1 {
        tr!(
            "Your Mac has not confirmed one of your answers yet. If you quit now, Alondra stops sending it.",
            "Tu Mac aún no ha confirmado una de tus respuestas. Si sales ahora, Alondra deja de enviarla."
        )
        .to_owned()
    } else {
        trf!(
            "Your Mac has not confirmed {unconfirmed} of your answers yet. If you quit now, Alondra stops sending them.",
            "Tu Mac aún no ha confirmado {unconfirmed} de tus respuestas. Si sales ahora, Alondra deja de enviarlas."
        )
    };
    app.ask(Modal {
        title: tr!("Answers still on their way", "Respuestas aún en camino").to_owned(),
        body,
        button: tr!("quit anyway", "salir igualmente").to_owned(),
        cancel: Some(tr!("keep sending", "seguir enviando").to_owned()),
        destructive: true,
        then: ModalThen::Quit,
    });
    false
}

/// A save on its way is waited for; one that did not arrive asks before it is lost, and quitting
/// again while waiting asks too.
fn quits_with_unsaved_specs(macs: &mut [(App, Receiver<Msg>)], active: usize) -> bool {
    let stuck = macs.iter().any(|(app, _)| app.spec.conflict.is_some() || app.spec.saves.iter().any(|save| save.failed_once));
    let app = &mut macs[active].0;
    if app.modal.as_ref().is_some_and(|modal| matches!(modal.then, ModalThen::Quit)) {
        return true;
    }
    if !stuck && !app.spec.quit_after_saving {
        app.spec.quit_after_saving = true;
        app.pending(tr!("Saving your edit of the specs…", "Guardando tu edición de las specs…"));
        return false;
    }
    app.spec.quit_after_saving = false;
    app.ask(Modal {
        title: tr!("Unsaved edit", "Edición sin guardar").to_owned(),
        body: tr!("Your edit has not been saved. Quit and lose it?", "Tu edición no se ha guardado. ¿Salir y perderla?").to_owned(),
        button: tr!("quit and lose it", "salir y perderla").to_owned(),
        cancel: Some(tr!("keep it", "conservarla").to_owned()),
        destructive: true,
        then: ModalThen::Quit,
    });
    false
}

/// Whether a quit that waited for the saves can happen now.
fn finishes_quit(macs: &mut [(App, Receiver<Msg>)], active: usize) -> bool {
    let waiting = macs.iter().any(|(app, _)| !app.spec.saves.is_empty());
    let stuck = macs.iter().any(|(app, _)| app.spec.conflict.is_some() || app.spec.saves.iter().any(|save| save.failed_once));
    if waiting && !stuck {
        return false;
    }
    macs.iter_mut().for_each(|(app, _)| app.spec.quit_after_saving = waiting && app.spec.quit_after_saving);
    let quit = quits(macs, active);
    if !quit {
        macs.iter_mut().for_each(|(app, _)| app.spec.quit_after_saving = false);
    }
    quit
}

/// What the new process takes over: this Mac's screen and composer, and every Mac's answers
/// still on their way.
fn handover(macs: &mut [(App, Receiver<Msg>)]) -> restore::Restore {
    let mut state = macs[0].0.to_restore();
    state.unconfirmed = macs
        .iter()
        .map(|(app, _)| restore::MacAnswers { mac: app.mac_id(), answers: app.optimistic.unconfirmed() })
        .filter(|mac| !mac.answers.is_empty())
        .collect();
    state
}

/// Opens where the previous process was and goes on sending, to each Mac, the answers it left
/// on their way.
fn take_over(macs: &mut [(App, Receiver<Msg>)], mut state: restore::Restore, now: i64) {
    let mut carried = std::mem::take(&mut state.unconfirmed);
    for (app, _) in macs.iter_mut() {
        let mac = app.mac_id();
        if let Some(at) = carried.iter().position(|answers| answers.mac == mac) {
            app.optimistic.resume(carried.swap_remove(at).answers, now);
        }
    }
    macs[0].0.restore(state);
}

/// Hands the screen, the open composer and the answers on their way to the new binary and becomes
/// it. Only comes back when `exec` failed, with the terminal and the composer where they were.
fn restart(terminal: &mut DefaultTerminal, macs: &mut [(App, Receiver<Msg>)]) -> Result<()> {
    let state = handover(macs);
    let app = &mut macs[0].0;
    let file = match restore::save(&state) {
        Ok(file) => file,
        Err(error) => {
            app.exec_failed(state, &error);
            return Ok(());
        }
    };
    title::clear(&mut stdout());
    let _ = execute!(stdout(), DisableBracketedPaste);
    ratatui::restore();
    crate::pty::reset_terminal_modes();
    let error = updated::exec(&updated::stable_path(), &file);
    let _ = std::fs::remove_file(&file);
    *terminal = ratatui::init();
    let _ = execute!(stdout(), EnableBracketedPaste);
    selection::capture(true);
    app.exec_failed(state, &error);
    repaint(terminal, app)
}

fn validate_view_fields(fields: &[alondra_view_model::Field], values: &Value) -> Result<()> {
    use alondra_view_model::FieldKind;
    for field in fields {
        let label = &field.label;
        if field
            .visible_when
            .as_ref()
            .is_some_and(|condition| {
                let actual = values.get(&condition.field);
                !condition.equals.as_ref().is_some_and(|expected| actual == Some(expected))
                    && !actual.is_some_and(|value| condition.any_of.contains(value))
            })
        {
            continue;
        }
        let value = values.get(&field.id);
        let missing = value.is_none_or(|value| match value {
            Value::Null => true,
            Value::String(text) => text.trim().is_empty(),
            Value::Array(items) => items.is_empty(),
            _ => false,
        });
        if field.required && missing {
            anyhow::bail!(trf!("{label} is required", "{label} es obligatorio"));
        }
        if missing {
            continue;
        }
        let value = value.expect("nonmissing value");
        match &field.kind {
            FieldKind::Choice { items }
                if !items.iter().any(|item| {
                    work::chooses(value, &item.id) && item.disabled_reason.is_none() && item.available_when.as_ref().is_none_or(|condition| {
                        let actual = values.get(&condition.field);
                        condition.equals.as_ref().is_some_and(|expected| actual == Some(expected)) || actual.is_some_and(|actual| condition.any_of.contains(actual))
                    })
                }) =>
            {
                anyhow::bail!(trf!(
                    "{label}: choose one of the listed values",
                    "{label}: elige uno de los valores de la lista"
                ))
            }
            FieldKind::Stepper { min, max }
                if !value
                    .as_i64()
                    .is_some_and(|number| (*min..=*max).contains(&number)) =>
            {
                anyhow::bail!(trf!(
                    "{label}: expected a number from {min} to {max}",
                    "{label}: se espera un número entre {min} y {max}"
                ))
            }
            FieldKind::Toggle if !value.is_boolean() => anyhow::bail!(trf!(
                "{label}: expected true or false",
                "{label}: se espera true o false"
            )),
            FieldKind::Time
                if !value.as_str().is_some_and(|time| {
                    time.split_once(':').is_some_and(|(hour, minute)| {
                        hour.parse::<u8>().is_ok_and(|hour| hour <= 23)
                            && minute.parse::<u8>().is_ok_and(|minute| minute <= 59)
                    })
                }) =>
            {
                anyhow::bail!(trf!("{label}: expected HH:MM", "{label}: se espera HH:MM"))
            }
            FieldKind::Picker { source }
                if source == "issue_picker"
                    && !value
                        .as_str()
                        .is_some_and(|issue| alondra_core::issues::parse_ref(issue).is_some()) =>
            {
                anyhow::bail!(trf!(
                    "{label}: paste an issue link or owner/repo#number",
                    "{label}: pega un enlace de incidencia o owner/repo#número"
                ))
            }
            _ => {}
        }
    }
    Ok(())
}

/// The Mac's default app for a URL or file, through `open`. Tests never open one, and a sandbox
/// TUI given `ALONDRA_SANDBOX_OPENED` writes it there instead, for a journey to follow.
#[cfg(test)]
thread_local! {
    static OPENED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn open_with_mac(target: &str) {
    run_open(&[target]);
}

/// Selects the file in the Finder without opening it.
fn reveal_in_finder(path: &str) {
    run_open(&["-R", path]);
}

fn run_open(args: &[&str]) {
    let target = args.join(" ");
    #[cfg(test)]
    OPENED.with(|opened| opened.borrow_mut().push(target.clone()));
    if cfg!(test) {
        return;
    }
    if let Some(opened) = std::env::var_os("ALONDRA_SANDBOX_OPENED").filter(|_| std::env::var("ALONDRA_SANDBOX").as_deref() == Ok("1")) {
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(opened) {
            let _ = writeln!(file, "{target}");
        }
        return;
    }
    let _ = std::process::Command::new("/usr/bin/open")
        .args(args)
        .spawn();
}

// implements: tui-copy/reader/o-opens-a-path
/// Where a path written in a document really leads, `None` when nothing is there. A link is
/// followed first, so its own name never decides how what it points to opens.
fn local_path(path: &str) -> Option<std::path::PathBuf> {
    match path.strip_prefix("~/") {
        Some(rest) => std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(rest),
        None => std::path::PathBuf::from(path),
    }
    .canonicalize()
    .ok()
}

// implements: tui-copy/reader/a-program-is-never-opened
/// A folder, an app or a file that can run is never only viewed, whatever its name says.
fn runs_or_holds_files(path: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).map_or(true, |meta| !meta.is_file() || meta.permissions().mode() & 0o111 != 0)
}

/// A stored file handed to the Mac: always a private local copy, never a path of the daemon's,
/// so a remote destination and the local Mac read the same bytes. `true` when it opened.
#[expect(clippy::disallowed_methods, reason = "User-opened attachments must outlive the CLI process.")]
fn open_stored(target: &MacTarget, name: &str, route: &str, how: Opening) -> Result<bool> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let bytes = Client::for_target(target, Duration::from_secs(120)).content(route)?;
    let suffix: String = crate::client::random::<16>()?
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let dir = std::env::temp_dir().join(format!("alondra-attachment-{suffix}"));
    std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let name = std::path::Path::new(name)
        .file_name()
        .filter(|n| !n.is_empty())
        .unwrap_or(std::ffi::OsStr::new("attachment"));
    let local = dir.join(name);
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&local)?;
    std::io::Write::write_all(&mut file, &bytes)?;
    Ok(hand_to_mac(&local.to_string_lossy(), how))
}

// implements: node-content/terminal/attachment-opens-or-shows
/// Opens a local file, or shows it in the Finder when its type is not only viewed: the agent that
/// named it could pick any app. `true` when it opened.
fn hand_to_mac(path: &str, how: Opening) -> bool {
    match how {
        Opening::QuickLook => quick_look(path),
        Opening::App if files::opens_in_its_app(path) => open_with_mac(path),
        Opening::App => {
            reveal_in_finder(path);
            return false;
        }
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opening {
    App,
    QuickLook,
}

/// Shows a file in Quick Look until the user closes it. Tests and the sandbox record it like `open`.
fn quick_look(path: &str) {
    #[cfg(test)]
    OPENED.with(|opened| opened.borrow_mut().push(format!("quicklook:{path}")));
    if cfg!(test) {
        return;
    }
    if std::env::var("ALONDRA_SANDBOX").as_deref() == Ok("1") {
        return open_with_mac(&format!("quicklook:{path}"));
    }
    let _ = std::process::Command::new("/usr/bin/qlmanage")
        .args(["-p", path])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

impl App {
    fn new(tx: SyncSender<Msg>) -> Self {
        Self::with_target(tx, MacTarget::Local)
    }

    fn with_target(tx: SyncSender<Msg>, target: MacTarget) -> Self {
        App {
            home_view: None,
            card_view: None,
            card_menu: None,
            elicitation: None,
            view_status: None,
            view_data_epoch: None,
            connection: connection::Connection::default(),
            offline_drawn: false,
            loaded: false,
            screen: Screen::Inbox,
            schedules_open: false,
            rules: None,
            mcp_servers: None,
            settings_after_view: None,
            crash_report: None,
            metrics: None,
            pending_flow: None,
            sel: None,
            sel_idx: 0,
            list_scroll: 0,
            list_was_empty: None,
            list_emptiness_changed: false,
            detail_scroll: 0,
            settle_until: 0,
            optimistic: Default::default(),
            left_views: HashMap::new(),
            review_sends: HashMap::new(),
            review_sent: None,
            review_agents: HashMap::new(),
            agent_sel: None,
            agent_idx: 0,
            agent_scroll: 0,
            agent_detail_scroll: 0,
            agent_view: View::default(),
            agent_zoom: false,
            modal: None,
            left_on: HashMap::new(),
            deferred_modal: None,
            pressed: KeyCode::Null,
            #[cfg(test)]
            posted: Default::default(),
            #[cfg(test)]
            presence_posted: Default::default(),
            #[cfg(test)]
            spawned: Default::default(),
            target,
            unsent: Default::default(),
            skew_told: None,
            macs: Vec::new(),
            pairing: Vec::new(),
            pairing_answered: HashSet::new(),
            pairing_shown: None,
            pairing_drawn_armed: false,
            search: None,
            composer: None,
            reader: None,
            shell: None,
            reviews: HashMap::new(),
            chip_seq: 0,
            runtime: None,
            daemon: None,
            here: None,
            daemon_identity: None,
            files: HashMap::new(),
            loading: HashSet::new(),
            pictures: pictures::Pictures::new(cfg!(test).then(ratatui_image::picker::Picker::halfblocks)),
            hyperlinks: false,
            threads: None,
            threads_asked: None,
            histories: HashMap::new(),
            history_asked: HashSet::new(),
            activity_told: None,
            flash: None,
            mouse: selection::Mouse::default(),
            help: false,
            help_scroll: 0,
            help_view: View::default(),
            usage_sheet: false,
            usage_scroll: 0,
            usage_view: View::default(),
            focus: Pane::List,
            detail_view: View::default(),
            task_sel: None,
            task_idx: 0,
            task_scroll: 0,
            task_detail_scroll: 0,
            task_view: View::default(),
            task_zoom: false,
            open_sections: BTreeSet::new(),
            open_rows: BTreeSet::new(),
            open_checks: BTreeSet::new(),
            open_folds: BTreeSet::new(),
            section_pages: BTreeMap::new(),
            loading_pages: BTreeMap::new(),
            refused: FailedViews::default(),
            kept_detail: None,
            #[cfg(test)]
            asked_views: Default::default(),
            task_actions: HashMap::new(),
            task_actions_asked: HashSet::new(),
            interactions: HashMap::new(),
            cmdline: None,
            keymap: Keymap::default(),
            last_clock: now_millis(),
            tx,
            open_views: std::sync::Arc::new(std::sync::Mutex::new(HashMap::new())),
            view_tickets: Default::default(),
            home_ticket: 0,
            availability_probe: Default::default(),
            card_view_asked: None,
            screen_view_asked: None,
            view_navigation: vec![],
            updated: updated::Watch::default(),
            spec: Default::default(),
        }
    }

    fn start_view_feed(&self) {
        let tx = self.tx.clone();
        let open_views = self.open_views.clone();
        view_feed::start(tx, open_views, self.view_tickets.clone(), self.target.clone(), self.availability_probe.clone());
    }

    /// Asks this Mac's daemon every few seconds which daemon it is, since another can take its port.
    fn start_identity_feed(&self) {
        let tx = self.tx.clone();
        let _ = std::thread::Builder::new()
            .name("alondra-daemon-identity".into())
            .spawn(move || {
                let client = Client::new(Duration::from_secs(5));
                let mut last = None;
                loop {
                    let answer = client.get::<Value>("/daemon").ok().and_then(|body| identity::Answer::from_daemon(&body));
                    if let Some(answer) = answer.filter(|answer| last.as_ref() != Some(answer)) {
                        if tx.send(Msg::DaemonIdentity(answer.clone())).is_err() {
                            return;
                        }
                        last = Some(answer);
                    }
                    std::thread::sleep(PAIRING_POLL);
                }
            });
    }

    /// Asks this Mac's daemon every few seconds which devices wait to be let in.
    fn start_pairing_feed(&self) {
        let tx = self.tx.clone();
        let _ = std::thread::Builder::new()
            .name("alondra-pairing-feed".into())
            .spawn(move || {
                let client = Client::for_user(Duration::from_secs(5));
                let mut last = None;
                loop {
                    let pending = client
                        .get::<PendingDevices>("/devices/pending")
                        .map(|p| p.pending)
                        .unwrap_or_default();
                    if last.as_ref() != Some(&pending) {
                        if tx.send(Msg::PendingDevices(pending.clone())).is_err() {
                            return;
                        }
                        last = Some(pending);
                    }
                    std::thread::sleep(PAIRING_POLL);
                }
            });
    }

    /// The paired Mac this instance talks to, by id; `None` for this Mac.
    fn mac_id(&self) -> Option<String> {
        match &self.target {
            MacTarget::Local => None,
            MacTarget::Direct(connection) => Some(connection.mac_id().to_owned()),
        }
    }

    /// The Mac this instance reaches from afar, by id; `None` for this Mac over loopback.
    fn remote_mac(&self) -> Option<String> {
        match &self.target {
            MacTarget::Local => alondra_client_port::transport::transport().relay_target().map(str::to_owned),
            MacTarget::Direct(connection) => Some(connection.mac_id().to_owned()),
        }
    }

    fn mac_tab(&self, active: bool) -> MacTab {
        let (name, status) = match &self.target {
            MacTarget::Local => (
                alondra_client_port::transport::transport().relay_target()
                    .map_or_else(|| tr!("This Mac", "Este Mac").to_owned(), str::to_owned),
                if self.offline_shown() {
                    MacStatus::Offline
                } else {
                    MacStatus::Here
                },
            ),
            MacTarget::Direct(connection) => (
                connection.name().to_owned(),
                MacStatus::direct(
                    self.connection,
                    now_millis(),
                    connection.route_kind(),
                ),
            ),
        };
        MacTab {
            name,
            status,
            attention: self.attention() + self.pairing.len(),
            active,
        }
    }

    pub fn pairing_prompt(&self) -> Option<&PendingDevice> {
        self.pairing.first()
    }

    fn answer_pairing(&mut self, device: PendingDevice, allow: bool) {
        let verb = if allow { "approve" } else { "deny" };
        let path = format!("/devices/pending/{}/{verb}", urlencode(&device.id));
        #[cfg(test)]
        self.posted.borrow_mut().push((path.clone(), json!({})));
        self.pairing_answered.insert(device.id.clone());
        self.pairing.retain(|d| d.id != device.id);
        self.spawn(move |tx, _| {
            let result = Client::for_user(Duration::from_secs(10))
                .post(&path, &json!({}))
                .map(|_| ())
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::PairingAnswered {
                device,
                allow,
                result,
            });
        });
    }

    /// The pairing prompt shows only when its keys reach it: never over an open question or text
    /// being typed, which keep the keyboard.
    pub fn pairing_answers_keys(&self) -> bool {
        self.modal.is_none() && !self.typing()
    }

    /// Allow counts from the moment the prompt is on screen: one that is hidden, or a new device
    /// that takes its place, starts the wait again.
    pub fn note_pairing_shown(&mut self, now: Instant) {
        let shown = self.pairing_prompt().filter(|_| self.pairing_answers_keys()).map(|d| d.id.clone());
        match shown {
            Some(id) if self.pairing_shown.as_ref().is_some_and(|(seen, _)| *seen == id) => {}
            Some(id) => self.pairing_shown = Some((id, now)),
            None => self.pairing_shown = None,
        }
    }

    /// Whether the prompt is drawn as armed; the timers redraw it once it turns so.
    pub fn pairing_drawn_armed(&mut self, now: Instant) -> bool {
        self.pairing_drawn_armed = self.pairing_armed_at(now);
        self.pairing_drawn_armed
    }

    pub fn pairing_armed_at(&self, now: Instant) -> bool {
        let Some((id, since)) = &self.pairing_shown else { return false };
        self.pairing_prompt().is_some_and(|d| d.id == *id) && now.saturating_duration_since(*since) >= PAIRING_ARMING
    }


    fn typing(&self) -> bool {
        self.composer.is_some()
            || self.spec.editor.is_some()
            || self.cmdline.is_some()
            || self
                .reader
                .as_ref()
                .is_some_and(|r| r.find.as_ref().is_some_and(|f| f.editing))
            || (self.screen == Screen::Tasks
                && self.reader.is_none()
                && self.search.is_some())
    }

    fn load_selected_view(&mut self) {
        let Some(key) = self.selected_view_key() else {
            return;
        };
        if self.home_view.as_ref().is_some_and(|view| view.key == key)
            || self.card_view.as_ref().is_some_and(|view| view.key == key)
            || self.card_view_asked.as_deref() == Some(&key)
            || self.refused.refused(&key)
        {
            return;
        }
        self.request_view(key);
    }

    /// The card the detail shows, when it is the selected one.
    fn typed_card_id(&self) -> Option<String> {
        let selected = self.selected_view_key()?;
        let view = self.card_view.as_ref().filter(|view| view.key == selected)?;
        view_render::typed_card(view).map(|card| card.id.clone())
    }

    fn selected_view_key(&self) -> Option<String> {
        if let Some(key) = self.view_navigation.last().or(self.kept_detail.as_ref().filter(|_| self.screen == Screen::Tasks)) {
            return Some(key.clone());
        }
        if let (Some(selected), Some(view)) = (self.sel.as_ref(), self.shown_home()) {
            let entry = view_render::entries(&view, &self.open_sections, &self.open_rows)
                .into_iter()
                .find(|(id, _, _)| *id == selected.0);
            if let Some((_, _, link)) = entry {
                return match link {
                    Some(alondra_view_model::Link::View { key }) => Some(key),
                    _ => None,
                };
            }
        }
        if self.screen == Screen::Tasks {
            return match self.task_sel.as_ref()? {
                tasks::TaskKey::Task(id) => Some(format!("task:{}", id.0)),
                tasks::TaskKey::Request(id) => Some(format!("request:{}", id.0)),
            };
        }
        let selected = self.sel.as_ref()?;
        (self.screen == Screen::Inbox).then(|| format!("card:{}", selected.0))
    }

    fn screen_view_key(&self) -> &str {
        match self.screen {
            Screen::Inbox => "home",
            Screen::Tasks if self.schedules_open => "schedules",
            Screen::Tasks => "tasks",
        }
    }

    fn load_screen_view(&mut self) {
        let key = self.screen_view_key().to_owned();
        if self.home_view.as_ref().is_some_and(|view| view.key == key)
            || self.screen_view_asked.as_deref() == Some(&key)
        {
            return;
        }
        self.screen_view_asked = Some(key.clone());
        self.home_view = None;
        let probe = self.availability_probe.clone();
        let ticket = view_feed::ticket(&self.view_tickets);
        self.spawn(move |tx, target| {
            let client = Client::for_target(target, Duration::from_secs(25));
            let result = client.checked(&probe, |client| client.views(&key, None));
            let _ = tx.send(Msg::ViewHome(ticket, result));
        });
    }

    /// Notes a view this terminal asks the daemon for.
    fn asked(&self, _key: &str) {
        #[cfg(test)]
        self.asked_views.borrow_mut().push(_key.to_owned());
    }

    fn request_view(&mut self, key: String) {
        self.card_view_asked = Some(key.clone());
        self.asked(&key);
        self.spawn(move |tx, target| {
            let result = Client::for_target(target, Duration::from_secs(25))
                .views(&key, None)
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::ViewCard { key, result });
        });
    }

    fn sync_open_views(&self) {
        let mut open = self
            .open_views
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        open.clear();
        if let Some(home) = &self.home_view {
            open.insert(home.key.clone(), home.version.clone());
        }
        if let Some(card) = self.card_view.as_ref() {
            open.insert(card.key.clone(), card.version.clone());
        }
        if let Some(view) = self.rules.as_ref().and_then(|rules| rules.view.as_ref()) {
            open.insert(view.key.clone(), view.version.clone());
        }
        for view in self.mcp_servers.iter().flat_map(|screen| [&screen.view, &screen.general, &screen.accounts, &screen.models, &screen.programs]).flatten() {
            open.insert(view.key.clone(), view.version.clone());
        }
        if let Some(view) = self.metrics.as_ref().and_then(metrics::Metrics::view) {
            open.insert(view.key.clone(), view.version.clone());
        }
    }

    pub(super) fn navigate_view(&mut self, key: &str) {
        if let Some(settings) = self.mcp_servers.take() {
            self.settings_after_view = Some((settings, self.view_navigation.len()));
            self.focus = Pane::Detail;
        }
        self.close_reading();
        self.view_navigation.push(key.to_owned());
        self.card_view = None;
        self.card_view_asked = None;
        self.detail_scroll = 0;
        self.load_selected_view();
        self.sync_open_views();
    }

    /// Every action this terminal sends goes out here. Its card leaves at once when the daemon says
    /// the action takes it away, from the list and from the detail, and nothing says it is on its
    /// way: the answer is tried again in silence until the daemon confirms it (`optimistic`).
    fn submit_view_request(&mut self, request: Value, acting: Option<Acting>) {
        let target = acting.as_ref().filter(|acting| acting.hides).map(|acting| acting.origin.clone());
        let now = now_millis();
        let request = match self.optimistic.same_action(&request) {
            Some(earlier) => {
                if let (Some(review), Some(command)) = (request["command_id"].as_str().and_then(|command| self.review_sends.remove(command)), Some(earlier.clone())) {
                    self.review_sends.insert(command, review);
                }
                self.optimistic.again(&earlier, now);
                self.optimistic.request(&earlier).cloned().unwrap_or(request)
            }
            None => {
                let answer = optimistic::Answer {
                    card: acting.as_ref().map(|acting| self.card_title(&acting.origin)).unwrap_or_default(),
                    label: acting.as_ref().map(|acting| acting.label.clone()).unwrap_or_default(),
                };
                self.optimistic.begin(request.clone(), target.clone(), answer, now);
                request
            }
        };
        if let Some(stamp) = acting.and_then(|acting| acting.stamp) {
            self.flash(stamp);
        }
        if let Some(key) = target {
            if let Some(view) = self.card_view.clone().filter(|view| view.key == format!("card:{}", key.0)) {
                self.left_views.insert(key.clone(), view);
            }
            self.leave_detail_of(&key);
            self.reconcile();
            self.left_on.insert(key, self.sel.clone());
        }
        self.post_action(request);
    }

    fn post_action(&mut self, request: Value) {
        #[cfg(test)]
        self.posted
            .borrow_mut()
            .push(("/actions".into(), request.clone()));
        self.action_sent();
        self.spawn(move |tx, target| {
            let result = Client::for_target(target, optimistic::ATTEMPT_TIMEOUT)
                .post("/actions", &request)
                .map_err(|error| crate::client::delivery(&error))
                .and_then(view_action_result);
            let _ = tx.send(Msg::ViewAction { request, result });
        });
    }

    /// The card just answered leaves the detail too: a view opened over the list for it closes, and
    /// so does the reader, whose comments stay until the daemon confirms they arrived.
    fn leave_detail_of(&mut self, key: &Key) {
        let card_key = format!("card:{}", key.0);
        let acted_on = |view: &String| *view == card_key || self.card_view.as_ref().is_some_and(|open| open.key == *view);
        if let Some(reader) = self.reader.take_if(|reader| acted_on(&reader.key.0)) {
            self.review_agents.insert(reader.key, reader.agent);
        }
        if self.view_navigation.last().is_some_and(acted_on) {
            self.view_navigation.pop();
            self.card_view = None;
            self.card_view_asked = None;
            self.detail_scroll = 0;
            self.load_selected_view();
            self.sync_open_views();
        }
    }

    /// What the user reads the card as: its title in the queue, else the open view's.
    fn card_title(&self, key: &Key) -> String {
        let from_home = self.home_view.as_ref().and_then(|home| {
            home.sections.iter().flat_map(|section| &section.items).find_map(|item| match item {
                alondra_view_model::Item::Card(card) if card.id == key.0 => Some(card.title.clone()),
                _ => None,
            })
        });
        from_home
            .or_else(|| self.card_view.as_ref().and_then(|view| view.title.clone()))
            .map(|title| md::one_line(&title))
            .unwrap_or_default()
    }

    fn run_modal(&mut self) {
        let Some(modal) = self.modal.take() else {
            return;
        };
        match modal.then {
            ModalThen::Action {
                action,
                option_id,
                selected,
                epoch,
            } => {
                let option = option_id
                    .as_deref()
                    .and_then(|id| action.options.iter().find(|option| option.id == id));
                self.run_view_action_confirmed(&action, option, &selected, epoch);
            }
            ModalThen::Quit => self.pending_flow = Some(Flow::QuitNow),
            ModalThen::EditDraft(id) => self.edit_draft(id),
            ModalThen::Changed {
                request,
                action_id,
                hides,
                origin,
                review,
                label,
            } => {
                let data_epoch = request["data_epoch"].as_str().unwrap_or_default();
                let option_id = request["option_id"].as_str();
                let input = request["input"].clone();
                let fresh = Client::action_body(data_epoch, &action_id, option_id, input);
                if let (Some(key), Some(command)) = (review, fresh["command_id"].as_str()) {
                    self.review_sends.insert(command.to_owned(), key);
                }
                let acting = origin.map(|origin| Acting {
                    origin,
                    stamp: None,
                    hides,
                    label,
                });
                self.submit_view_request(fresh, acting);
            }
        }
    }

    pub(super) fn ask(&mut self, modal: Modal) {
        self.modal = Some(modal);
    }


    pub fn flash(&mut self, text: impl Into<String>) {
        self.flash = Some(Flash {
            text: text.into(),
            kind: FlashKind::Success,
            at: now_millis(),
            ttl: FLASH_MS,
        });
    }

    pub fn pending(&mut self, text: impl Into<String>) {
        self.flash = Some(Flash {
            text: text.into(),
            kind: FlashKind::Pending,
            at: now_millis(),
            ttl: FLASH_MS,
        });
    }

    pub fn fail(&mut self, text: impl Into<String>) {
        self.flash = Some(Flash {
            text: text.into(),
            kind: FlashKind::Error,
            at: now_millis(),
            ttl: FLASH_MS,
        });
    }

    /// A card that no longer waits for the user is never drawn: its pane closes and the flash
    /// says why it went.
    fn close_settled_card(&mut self, key: &str, view: ViewDocument) {
        self.card_view = None;
        self.card_view_asked = None;
        if self.view_navigation.last().map(String::as_str) == Some(key) {
            self.view_navigation.pop();
            self.load_selected_view();
        } else if let Some(id) = key.strip_prefix("card:") {
            self.hide(Key(id.to_owned()));
        }
        self.sync_open_views();
        if self.review_sent.as_ref().is_some_and(|sent| sent.0 == key) {
            return;
        }
        self.flash(view.empty.map(|notice| notice.text).unwrap_or_default());
    }

    /// A notice the user must not miss: it stays longer than a flash.
    pub fn notice(&mut self, text: impl Into<String>) {
        self.flash = Some(Flash {
            text: text.into(),
            kind: FlashKind::Error,
            at: now_millis(),
            ttl: NOTICE_MS,
        });
    }

    /// The daemon already settled the card while the queue still lists it: it stays out until a
    /// newer view says where it is.
    fn hide(&mut self, key: Key) {
        let (version, epoch) = self.home_view.as_ref()
            .map(|home| (Some(home.version.clone()), home.data_epoch.clone()))
            .unwrap_or_default();
        self.optimistic.hold(key, version, epoch, self.view_tickets.load(std::sync::atomic::Ordering::SeqCst));
        self.reconcile();
    }

    /// Every call to alondrad runs here. Tests never reach the user's live alondrad.
    fn spawn(&self, job: impl FnOnce(&SyncSender<Msg>, &MacTarget) + Send + 'static) {
        #[cfg(test)]
        self.spawned.borrow_mut().push(self.mac_id());
        if cfg!(test) {
            return;
        }
        let tx = self.tx.clone();
        let target = self.target.clone();
        std::thread::spawn(move || job(&tx, &target));
    }

    fn note_activity(&mut self) {
        self.note_activity_at(Instant::now());
    }

    fn note_activity_at(&mut self, now: Instant) {
        if self.activity_told.is_some_and(|last| now.duration_since(last) < ACTIVITY_EVERY) {
            return;
        }
        self.activity_told = Some(now);
        #[cfg(test)]
        self.presence_posted
            .borrow_mut()
            .push((ops::PRESENCE.into(), json!({"client": "tui"})));
        #[cfg(not(test))]
        self.spawn(|_, target| {
            let _ = Client::for_target(target, Duration::from_secs(5))
                .post(ops::PRESENCE, &json!({"client": "tui"}));
        });
    }

    /// A request that is not a domain command. It answers as its own message; a route the
    /// daemon does not serve yet says so instead of failing silently.
    fn op(&mut self, key: Option<Key>, path: String, body: Value, ok: String) {
        #[cfg(test)]
        self.posted.borrow_mut().push((path.clone(), body.clone()));
        let mac = self.remote_mac();
        self.action_sent();
        self.spawn(move |tx, target| {
            let result = Client::for_target(target, Duration::from_secs(15))
                .post(&path, &body)
                .map(|v| crate::delivery::response_notice(&v, mac.as_deref()).unwrap_or(ok))
                .map_err(|e| {
                    if crate::client::missing(&e) {
                        trf!("{e} ({path})", "{e} ({path})")
                    } else {
                        format!("{e:#}")
                    }
                });
            let _ = tx.send(Msg::Posted { key, result });
        });
    }

    /// Sends a message to an agent or the orchestrator. Only a reply that reads the item takes it
    /// out of the inbox; anything else it is about stays until its agent acts.
    /// The message is kept until its Mac confirms it, so a failure never loses what was written.
    fn message(&mut self, draft: unsent::Draft) {
        if let Some(k) = draft.key.clone().filter(|_| draft.message.mark_read) {
            self.hide(k);
        }
        let id = self.unsent.keep(draft);
        self.action_sent();
        self.send_draft(id);
    }

    fn send_draft(&mut self, id: u64) {
        let Some(draft) = self.unsent.get(id) else { return };
        let (path, body, ok) = (draft.message.path(), draft.message.body(), draft.ok.clone());
        #[cfg(test)]
        self.posted.borrow_mut().push((path.clone(), body.clone()));
        let mac = self.remote_mac();
        self.spawn(move |tx, target| {
            let result = Client::for_target(target, Duration::from_secs(15))
                .post(&path, &body)
                .map(|v| crate::delivery::response_notice(&v, mac.as_deref()).unwrap_or(ok))
                .map_err(|e| (crate::client::delivery(&e), format!("{e:#}")));
            let _ = tx.send(Msg::MessageSent { id, result });
        });
    }

    fn message_sent(&mut self, id: u64, result: Result<String, (Delivery, String)>) {
        match result {
            Ok(text) => {
                let key = self.unsent.take(id).and_then(|draft| draft.key);
                self.posted_ok(key, text);
            }
            Err((Delivery::Unsent, _)) if self.unsent.not_sent(id, now_millis()) => {}
            Err((delivery, error)) => self.not_sent(id, delivery, error),
        }
    }

    /// The message comes back as a draft, with the whole error, before anything else the user
    /// is shown.
    fn not_sent(&mut self, id: u64, delivery: Delivery, error: String) {
        self.unsent.fail(id, unsent::Failure { unanswered: delivery == Delivery::Unanswered, error: error.clone() });
        let Some(draft) = self.unsent.get(id) else { return };
        let name = draft.name.clone();
        if draft.message.mark_read {
            self.show_again(draft.key.clone());
        }
        let title = if delivery == Delivery::Unanswered {
            trf!("Your message to {name} may not have arrived", "Puede que tu mensaje a {name} no haya llegado")
        } else {
            trf!("Your message to {name} was not sent", "Tu mensaje a {name} no se ha enviado")
        };
        let kept = if delivery == Delivery::Unanswered {
            tr!(
                "Your text is kept. Check whether it arrived before sending it again.",
                "Tu texto se ha guardado. Comprueba si llegó antes de enviarlo de nuevo."
            )
        } else {
            tr!("Your text is kept: open it to send it again.", "Tu texto se ha guardado: ábrelo para enviarlo de nuevo.")
        };
        let modal = Modal {
            title,
            body: format!("{error}\n\n{kept}"),
            button: tr!("Edit and send again", "Editar y reenviar").to_owned(),
            cancel: Some(tr!("discard the message", "descartar el mensaje").to_owned()),
            destructive: false,
            then: ModalThen::EditDraft(id),
        };
        self.flash = None;
        if self.typing() || self.modal.is_some() {
            self.deferred_modal = Some(modal);
        } else {
            self.ask(modal);
        }
    }

    /// Takes up what an earlier run left for this Mac: what never left goes out again on the next
    /// tick, and a message that came back as a draft is shown again.
    fn open_outbox(&mut self, home: &Path) {
        self.unsent.open(home, self.mac_id(), now_millis());
        self.show_unseen_draft();
    }

    fn show_unseen_draft(&mut self) {
        let Some(id) = self.unsent.unseen() else { return };
        let Some(failure) = self.unsent.get(id).and_then(|draft| draft.failed.clone()) else { return };
        let delivery = if failure.unanswered { Delivery::Unanswered } else { Delivery::Answered(None) };
        self.not_sent(id, delivery, failure.error);
    }

    fn edit_draft(&mut self, id: u64) {
        let Some(draft) = self.unsent.take(id) else { return };
        let mut message = draft.message;
        let text = std::mem::take(&mut message.text);
        message.attachments.clear();
        self.composer = Some(Composer {
            target: Target::Message { key: draft.key, message, name: draft.name, title: draft.title },
            input: TextInput::with(&text),
            chips: draft.chips,
            form: None,
        });
        self.show_unseen_draft();
    }

    /// Esc on a modal: a message brought back as a draft is discarded with it.
    pub(super) fn cancel_modal(&mut self) {
        if let Some(Modal { then: ModalThen::EditDraft(id), .. }) = self.modal.take() {
            self.unsent.take(id);
            self.show_unseen_draft();
        }
    }

    /// Loads a stored file once, by its content route.
    fn fetch(&mut self, route: &str) {
        if self.files.contains_key(route) || self.pictures.has(route) || !self.loading.insert(route.to_string()) {
            return;
        }
        let route = route.to_string();
        let load = self.pictures.loader();
        self.spawn(move |tx, target| {
            let result = Client::for_target(target, Duration::from_secs(30))
                .content(&route)
                .map(load)
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::File { route, result });
        });
    }

    /// Copies a dropped file into Alondra's storage while the user keeps writing.
    fn attach(&mut self, path: std::path::PathBuf) {
        if self.composer.as_ref().and_then(|composer| composer.form.as_ref()).is_some_and(|form| form.loaded && !form.submit.as_ref().is_some_and(|submit| submit.attachments)) {
            self.fail(tr!("This form does not take attachments", "Este formulario no admite adjuntos"));
            return;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if bytes > crate::client::MAX_ATTACHMENT_BYTES {
            let size = files::size(bytes as usize);
            self.fail(trf!(
                "{name} is {size}: attachments go up to 20 MB",
                "{name} ocupa {size}: los adjuntos llegan hasta 20 MB"
            ));
            return;
        }
        self.chip_seq += 1;
        let seq = self.chip_seq;
        let Some(c) = self.composer.as_mut() else {
            return;
        };
        let chip = Chip {
            seq,
            name: name.clone(),
            bytes,
            upload: Upload::Sending,
        };
        let preview = self.pictures.graphics() && chip.image();
        c.chips.push(chip);
        self.spawn(move |tx, target| {
            if preview && let Ok(image) = image::open(&path) {
                let _ = tx.send(Msg::Preview {
                    seq,
                    image: image.thumbnail(PREVIEW_PIXELS, PREVIEW_PIXELS),
                });
            }
            let result = std::fs::read(&path)
                .map_err(|e| e.to_string())
                .and_then(|bytes| {
                    Client::for_target(target, Duration::from_secs(120))
                        .upload(&name, &bytes)
                        .map_err(|e| {
                            let route = crate::client::UPLOADS;
                            if crate::client::missing(&e) {
                                trf!("{e} ({route})", "{e} ({route})")
                            } else {
                                format!("{e:#}")
                            }
                        })
                });
            let _ = tx.send(Msg::Uploaded { seq, result });
        });
    }

    fn uploaded(&mut self, seq: u64, result: Result<AttachmentRef, String>) {
        let chips = self
            .composer
            .iter_mut()
            .flat_map(|c| c.chips.iter_mut())
            .chain(self.reviews.values_mut().flat_map(|r| r.chips.iter_mut()));
        let mut failed = None;
        for chip in chips.filter(|c| c.seq == seq) {
            match &result {
                Ok(a) => chip.upload = Upload::Stored(a.clone()),
                Err(e) => failed = Some((chip.name.clone(), e.clone())),
            }
        }
        if let Some((name, e)) = failed {
            if let Some(c) = self.composer.as_mut() {
                c.chips.retain(|c| c.seq != seq);
            }
            for r in self.reviews.values_mut() {
                r.chips.retain(|c| c.seq != seq);
            }
            self.pictures.forget_preview(seq);
            self.fail(trf!(
                "Could not attach {name}: {e}",
                "No se pudo adjuntar {name}: {e}"
            ));
        }
    }

    fn reconcile(&mut self) {
        if self.home_view.is_none() {
            self.load_screen_view();
            return;
        }
        let keys = self.inbox_keys();
        let previous = self.sel.clone();
        match self
            .sel
            .as_ref()
            .and_then(|selected| keys.iter().position(|key| key == selected))
        {
            Some(index) => self.sel_idx = index,
            None => {
                self.sel_idx = self.sel_idx.min(keys.len().saturating_sub(1));
                self.sel = keys.get(self.sel_idx).cloned();
            }
        }
        if self.sel != previous {
            self.detail_scroll = 0;
            self.card_view = None;
            self.card_view_asked = None;
        }
        self.load_selected_view();
        self.ask_search();
        self.sync_open_views();
    }

    fn on_msg(&mut self, mut m: Msg) {
        if let Msg::ViewHome(_, Ok(view)) | Msg::ViewCard { result: Ok(view), .. } | Msg::ViewSection { result: Ok(view), .. }
        | Msg::FormView { result: Ok(view), .. } = &mut m
        {
            view_render::placeholders(view);
        }
        if matches!(m, Msg::Posted { .. } | Msg::MessageSent { .. }) {
            self.action_answered();
        }
        match m {
            Msg::ViewHome(ticket, Ok(view)) => {
                if view.key != self.screen_view_key() || ticket < self.home_ticket {
                    return;
                }
                self.home_ticket = ticket;
                self.screen_view_asked = None;
                self.optimistic.reconcile(&view.version, &view.data_epoch, ticket);
                self.view_data_epoch = Some(view.data_epoch.clone());
                self.view_status = Some(view.status.clone());
                self.refresh_programs_line();
                let changed = self.home_view.as_ref().is_none_or(|home| home.key != view.key || home.version != view.version);
                self.home_view = Some(view);
                if changed {
                    for section in self.open_sections.clone() {
                        self.load_section(&section);
                    }
                }
                self.loaded = true;
                if self.connection.is_unreachable() {
                    self.reread_failed_settings(|_| false);
                }
                self.mac_answered();
                self.reconcile();
            }
            Msg::ViewSection { section, key, result } => self.page_arrived(section, key, result),
            Msg::ViewHome(ticket, Err(error)) => {
                if ticket < self.home_ticket {
                    return;
                }
                self.home_ticket = ticket;
                self.mac_failed(&error);
                self.screen_view_asked = None;
                if self.home_view.is_none() {
                    self.fail(format!("{:#}", error.error));
                }
            }
            Msg::ViewCard {
                key,
                result: Ok(view),
            } => {
                if self.rules_read(&key) {
                    self.rules_loaded(Ok(&view));
                }
                if key == mcp_servers::VIEW {
                    self.mcp_servers_loaded(Ok(&view));
                }
                if key == mcp_servers::MODELS {
                    self.models_loaded(Ok(&view));
                }
                if key == mcp_servers::PROGRAMS {
                    self.programs_loaded(Ok(&view));
                }
                if key == mcp_servers::GENERAL {
                    self.general_loaded(&view);
                }
                if key == mcp_servers::ACCOUNTS {
                    self.accounts_loaded(&view);
                }
                if metrics::reads(&key) {
                    self.metrics_loaded(&key, Ok(&view));
                }
                if key.starts_with("search?") {
                    self.search_answered(&key, Ok(view));
                } else if view.view == alondra_view_model::SETTLED_VIEW {
                    if self.selected_view_key().as_deref() == Some(&key) {
                        self.close_settled_card(&key, view);
                    }
                } else if self.selected_view_key().as_deref() == Some(&key) {
                    self.card_view_asked = None;
                    self.view_data_epoch = Some(view.data_epoch.clone());
                    self.card_view = Some(view);
                    self.shell_view_arrived();
                    self.sync_open_views();
                }
            }
            Msg::ViewCard {
                key,
                result: Err(error),
            } => {
                if self.rules_read(&key) {
                    self.rules_loaded(Err(&error));
                }
                if key == mcp_servers::VIEW {
                    self.mcp_servers_loaded(Err(&error));
                }
                if key == mcp_servers::MODELS {
                    self.models_loaded(Err(&error));
                }
                if key == mcp_servers::PROGRAMS {
                    self.programs_loaded(Err(&error));
                }
                if metrics::reads(&key) {
                    self.metrics_loaded(&key, Err(&error));
                }
                self.settings_read_failed(&key, &error);
                if key.starts_with("search?") {
                    self.search_answered(&key, Err(error));
                } else if self.card_view_asked.as_deref() == Some(&key) {
                    self.card_view_asked = None;
                    self.refused.remember(&key);
                    self.fail(error);
                }
            }
            Msg::ViewFeed(Ok(feed)) => {
                let pushed = feed.reset || !feed.stale.is_empty()
                    || self.view_status.as_ref().is_some_and(|status| status.version != feed.status.version);
                if pushed || self.connection.is_unreachable() {
                    self.reread_failed_settings(|key| feed.reset || feed.stale.iter().any(|stale| stale == key));
                }
                self.view_data_epoch = Some(feed.data_epoch);
                self.view_status = Some(feed.status);
                self.refresh_programs_line();
                if feed.reset {
                    self.home_view = None;
                    self.card_view = None;
                    self.card_view_asked = None;
                    self.screen_view_asked = None;
                    self.load_screen_view();
                }
                if self.connection.is_unreachable() {
                    self.refused.ask_all_again();
                }
                self.mac_answered();
                if self.home_view.is_none() { self.load_screen_view(); }
            }
            Msg::ViewFeed(Err(error)) => {
                self.mac_failed(&error);
                if self.view_status.is_none() {
                    self.fail(format!("{:#}", error.error));
                }
            }
            Msg::SpecPart { open, result } => self.spec_part(open, result),
            Msg::SpecChecked(checked) => self.spec_checked(*checked),
            Msg::SpecSaved { id, result } => self.spec_saved(id, result),
            Msg::SpecCurrent { id, result } => self.spec_current(id, result),
            Msg::ViewAction { request, result } => {
                self.action_answered();
                self.view_action_done(request, result);
            }
            Msg::Service(service) => self.service_seen(service),
            Msg::DiskVersion { version, disk } => self.disk_checked(version, disk),
            Msg::SyncError(error) => self.fail(error),
            Msg::Opened(text) => self.flash(text),
            Msg::Offline => {
                self.connection.lost(now_millis());
            }
            Msg::TaskActions {
                task,
                revision,
                result,
            } => match result {
                Ok(actions) => {
                    self.task_actions.insert(task, (revision, actions));
                }
                Err(error) => {
                    self.task_actions_asked.remove(&(task, revision));
                    self.fail(error);
                }
            },
            Msg::Runtime(runtime) => self.runtime = runtime.map(|r| *r),
            Msg::Daemon(daemon) => self.daemon = daemon.map(|d| *d),
            Msg::DaemonIdentity(answer) => self.daemon_identity = Some(answer),
            Msg::PendingDevices(pending) => {
                let now = now_millis();
                self.pairing_answered
                    .retain(|id| pending.iter().any(|d| &d.id == id));
                self.pairing = pending
                    .into_iter()
                    .filter(|d| d.expires_at_ms > now && !self.pairing_answered.contains(&d.id))
                    .collect();
            }
            Msg::Report(answer) => self.crash_report_answered(answer),
            Msg::PairingAnswered {
                device,
                allow,
                result,
            } => {
                let name = device.name.clone();
                match result {
                    Ok(()) if allow => self.flash(trf!(
                        "“{name}” can use Alondra now",
                        "«{name}» ya puede usar Alondra"
                    )),
                    Ok(()) => self.flash(trf!("“{name}” was denied", "«{name}» denegado")),
                    Err(e) => {
                        self.pairing_answered.remove(&device.id);
                        self.pairing.insert(0, device);
                        self.fail(trf!(
                            "Could not answer “{name}”: {e}",
                            "No pude responder a «{name}»: {e}"
                        ));
                    }
                }
            }
            Msg::MessageSent { id, result } => self.message_sent(id, result),
            Msg::Posted { key, result } => match result {
                Ok(text) => self.posted_ok(key, text),
                Err(e) => {
                    self.fail(trf!(
                        "Not confirmed: {e}. Check before repeating.",
                        "Sin confirmar: {e}. Revísalo antes de repetir."
                    ));
                }
            },
            Msg::McpOpened { card, server, result } => self.mcp_opened(card, server, result),
            Msg::File { route, result } => {
                self.loading.remove(&route);
                match result {
                    Ok(files::FileBody::Image { image, pixels }) => self.pictures.arrived(&route, image, pixels),
                    result => {
                        if let Err(error) = &result {
                            self.pictures.failed(&route, error);
                        }
                        self.files.insert(route.clone(), result);
                    }
                }
                if self.reader.as_ref().is_some_and(|r| {
                    r.parts.iter().any(|p| p.key().as_deref() == Some(route.as_str()))
                }) {
                    self.rebuild_reader();
                }
            }
            Msg::Uploaded { seq, result } => self.uploaded(seq, result),
            Msg::Preview { seq, image } => self.pictures.add_preview(seq, image),
            Msg::FormView {
                view,
                project,
                result,
            } => {
                let Some(form) = self
                    .composer
                    .as_mut()
                    .and_then(|c| c.form.as_mut())
                    .filter(|form| form.view == view && form.reload_value() == project)
                else {
                    return;
                };
                match result {
                    Ok(document) => {
                        let first = !form.loaded;
                        form.loaded(&document);
                        if first
                            && let Some(text) = form
                                .primary()
                                .and_then(|field| field.value.as_str())
                                .filter(|text| !text.is_empty())
                                .map(str::to_owned)
                            && let Some(composer) = self.composer.as_mut()
                            && composer.input.text().is_empty()
                        {
                            composer.input = TextInput::with(&text);
                        }
                    }
                    Err(e) => {
                        form.failed(e.clone());
                        self.fail(trf!(
                            "Could not load the form: {e}",
                            "No se pudo cargar el formulario: {e}"
                        ));
                    }
                }
            }
            Msg::Issues(result) => {
                if let Some(f) = self.composer.as_mut().and_then(|c| c.form.as_mut()) {
                    f.issues_loaded(result);
                }
            }
            Msg::Threads {
                agent,
                threads: Some(threads),
            } => self.threads = Some((agent, threads)),
            Msg::Threads { threads: None, .. } => {}
            Msg::History { task, result } => match result {
                Ok(history) => {
                    self.histories.insert(task, history);
                }
                Err(e) => self.fail(trf!("Task history: {e}", "Historia de la tarea: {e}")),
            },
        }
    }

    fn view_action_done(&mut self, request: Value, result: Result<ViewActionReply, Delivery>) {
        let command = request["command_id"].as_str().unwrap_or_default();
        let mut opening = None;
        let outcome = match result {
            Ok(ViewActionReply::Outcome(outcome)) => outcome,
            Ok(ViewActionReply::Opening(outcome, open)) => {
                opening = Some(open);
                outcome
            }
            Err(Delivery::Unsent | Delivery::Unanswered) => {
                self.optimistic.failed(command);
                return;
            }
            Err(Delivery::Running) => {
                self.optimistic.running(command);
                return;
            }
            Err(Delivery::Unknown(reason)) => alondra_view_model::unknown_outcome(reason, crate::i18n::lang()),
            Err(Delivery::Answered(message)) => Outcome {
                kind: OutcomeKind::Failed,
                title: tr!("Your Mac couldn't do it.", "Tu Mac no pudo hacerlo.").to_owned(),
                body: message,
                next: None,
            },
        };
        let applied = matches!(outcome.kind, OutcomeKind::Done | OutcomeKind::Started);
        let refused = matches!(outcome.kind, OutcomeKind::Refused | OutcomeKind::Failed);
        let shown = self.home_view.as_ref().map(|home| home.version.clone());
        let settled = self.optimistic.settle(command, applied, shown, self.view_tickets.load(std::sync::atomic::Ordering::SeqCst))
            .unwrap_or(optimistic::Settled { target: None, was_overdue: false, comes_back: false });
        let origin = settled.target.clone();
        let review = self.review_sends.remove(command);
        let text = match &outcome.body {
            Some(body) => format!("{}\n{body}", outcome.title),
            None => outcome.title.clone(),
        };
        self.account_order_answered(command, applied);
        self.rule_answered(command, applied);
        self.setting_answered(request["action_id"].as_str().unwrap_or_default(), applied);
        self.answer_typed(command, refused);
        match opening.filter(|_| applied) {
            Some(open) => self.follow_spec_open(request["action_id"].as_str().unwrap_or_default(), open),
            None if applied => self.leave_spec_preview(request["action_id"].as_str().unwrap_or_default()),
            None => {}
        }
        match outcome.kind {
            OutcomeKind::Done | OutcomeKind::Started => {
                if let Some(key) = &origin {
                    self.left_on.remove(key);
                    self.left_views.remove(key);
                    if settled.was_overdue {
                        self.reconcile();
                    }
                }
                let text = match review {
                    Some(key) => self.review_delivered(key),
                    None => text,
                };
                // A program's row already says what became of the press.
                if request["action_id"].as_str().is_some_and(|action| action.starts_with("program")) {
                } else if outcome.kind == OutcomeKind::Done {
                    self.flash(text);
                } else {
                    self.pending(text);
                }
            }
            OutcomeKind::Refused | OutcomeKind::Failed => {
                if settled.comes_back {
                    self.show_again(origin);
                }
                self.fail(text);
            }
            OutcomeKind::Changed => {
                self.flash = None;
                if settled.comes_back {
                    self.show_again(origin.clone());
                }
                let Some(next) = outcome.next else {
                    self.fail(text);
                    return;
                };
                let modal = Modal {
                    cancel: None,
                    title: outcome.title,
                    body: outcome.body.unwrap_or_default(),
                    button: next.label.clone(),
                    destructive: false,
                    then: ModalThen::Changed {
                        request,
                        action_id: next.id.clone(),
                        hides: next.resolves_card,
                        origin,
                        review,
                        label: next.label.clone(),
                    },
                };
                if self.typing() || self.modal.is_some() {
                    self.deferred_modal = Some(modal);
                } else {
                    self.ask(modal);
                }
            }
        }
    }

    fn posted_ok(&mut self, key: Option<Key>, text: String) {
        if let Some(k) = key {
            self.reviews.remove(&k);
            if self.reader.as_ref().is_some_and(|reader| reader.key == k) {
                self.close_reading();
            }
        }
        self.flash(text);
    }

    /// The Mac answered: whatever waited for it goes out again at once.
    fn mac_answered(&mut self) {
        self.connection.reached();
        let now = now_millis();
        self.unsent.wake(now);
        self.optimistic.wake(now);
        self.retry_spec_saves();
    }

    fn mac_failed(&mut self, failure: &crate::client::availability::ViewFailure) {
        if failure.availability == crate::client::availability::Availability::Responding {
            self.mac_answered();
        } else {
            self.connection.lost(now_millis());
        }
    }

    /// Whether the user is told the Mac does not answer, which takes thirty seconds of silence.
    pub fn offline_shown(&self) -> bool {
        self.connection.notice_due(now_millis())
    }

    /// Sends again what is due and brings back the cards whose answer is overdue.
    fn tick_answers(&mut self, now: i64) -> bool {
        for id in self.unsent.due(now) {
            self.send_draft(id);
        }
        for request in self.optimistic.due(now) {
            self.post_action(request);
        }
        let overdue = self.optimistic.expire(now);
        let any = !overdue.is_empty();
        for overdue in overdue {
            self.answer_overdue(overdue);
        }
        any
    }

    /// An answer the daemon has not confirmed in time: its card is back where it was, and the user
    /// is told which answer did not arrive. It goes on being sent. One the Mac said it holds and is
    /// still applying keeps its card out, and the user is told the Mac has it.
    fn answer_overdue(&mut self, overdue: optimistic::Overdue) {
        let optimistic::Answer { card, label } = overdue.answer;
        if overdue.received {
            self.pending(match (card.is_empty(), label.is_empty()) {
                (false, false) => trf!(
                    "Your Mac received your answer “{label}” to “{card}” and is still applying it.",
                    "Tu Mac recibió tu respuesta «{label}» a «{card}» y aún la está aplicando."
                ),
                (false, true) => trf!(
                    "Your Mac received your answer to “{card}” and is still applying it.",
                    "Tu Mac recibió tu respuesta a «{card}» y aún la está aplicando."
                ),
                (true, false) => trf!(
                    "Your Mac received your answer “{label}” and is still applying it.",
                    "Tu Mac recibió tu respuesta «{label}» y aún la está aplicando."
                ),
                (true, true) => tr!(
                    "Your Mac received your answer and is still applying it.",
                    "Tu Mac recibió tu respuesta y aún la está aplicando."
                )
                .to_owned(),
            });
            return;
        }
        self.rule_overdue(&overdue.command);
        self.show_again(overdue.target);
        self.notice(match (card.is_empty(), label.is_empty()) {
            (false, false) => trf!(
                "Your Mac has not confirmed your answer “{label}” to “{card}”. The card is back; Alondra keeps sending it.",
                "Tu Mac aún no ha confirmado tu respuesta «{label}» a «{card}». La tarjeta ha vuelto; Alondra sigue enviándola."
            ),
            (false, true) => trf!(
                "Your Mac has not confirmed your answer to “{card}”. The card is back; Alondra keeps sending it.",
                "Tu Mac aún no ha confirmado tu respuesta a «{card}». La tarjeta ha vuelto; Alondra sigue enviándola."
            ),
            (true, false) => trf!(
                "Your Mac has not confirmed your answer “{label}”. Alondra keeps sending it.",
                "Tu Mac aún no ha confirmado tu respuesta «{label}». Alondra sigue enviándola."
            ),
            (true, true) => tr!(
                "Your Mac has not confirmed an answer. Alondra keeps sending it.",
                "Tu Mac aún no ha confirmado una respuesta. Alondra sigue enviándola."
            )
            .to_owned(),
        });
    }

    /// The comments reached the Mac: they leave the reader, which closes, and the user is told
    /// where they went.
    fn review_delivered(&mut self, key: Key) -> String {
        self.reviews.remove(&key);
        let agent = self
            .reader
            .as_ref()
            .filter(|reader| reader.key == key)
            .map(|reader| reader.agent.clone())
            .or_else(|| self.review_agents.remove(&key))
            .unwrap_or_default();
        if self.reader.as_ref().is_some_and(|reader| reader.key == key) {
            self.close_reading();
        }
        self.review_sent = Some(key);
        let sent = if agent.is_empty() {
            tr!("Comments sent", "Comentarios enviados").to_owned()
        } else {
            trf!("Comments sent to {agent}", "Comentarios enviados a {agent}")
        };
        sent
    }

    fn show_again(&mut self, origin: Option<Key>) {
        let Some(key) = origin else {
            return;
        };
        let left_on = self.left_on.remove(&key);
        let view = self.left_views.remove(&key);
        if left_on.is_none_or(|left_on| left_on == self.sel) {
            self.sel = Some(key);
            self.card_view = view;
            self.card_view_asked = None;
        }
        self.reconcile();
    }

    /// The home view as the user sees it: cards whose action is in flight are not there.
    pub(super) fn shown_home(&self) -> Option<std::borrow::Cow<'_, ViewDocument>> {
        if let Some(results) = self.search_list() {
            return Some(std::borrow::Cow::Owned(results));
        }
        let home = self.home_view.as_ref()?;
        let paged = |section: &alondra_view_model::Section| section.collapsed && section.items.is_empty()
            && self.open_sections.contains(&section.id) && self.section_pages.contains_key(&section.id);
        let blocks = home.sections.iter().any(view_render::has_blocks);
        if self.optimistic.is_empty() && !home.sections.iter().any(paged) && !blocks {
            return Some(std::borrow::Cow::Borrowed(home));
        }
        let mut shown = home.clone();
        view_render::lift_blocks(&mut shown.sections);
        // Clearing ended work empties both of its groups, whichever header it was pressed from.
        let cleared = ENDED_GROUPS.iter().any(|id| self.optimistic.hides(&Key(view_render::section_key(id))));
        for section in &mut shown.sections {
            if paged(section) && let Some(Loaded { section: page, .. }) = self.section_pages.get(&section.id) {
                section.items = page.items.clone();
                section.more = page.more.clone();
            }
            if self.optimistic.hides(&Key(view_render::section_key(&section.id)))
                || cleared && ENDED_GROUPS.contains(&section.id.as_str())
            {
                section.items.clear();
                section.more = None;
                section.actions.clear();
                section.count = section.count.map(|_| 0);
                continue;
            }
            let before = section.items.len();
            section.items.retain(|item| match item {
                alondra_view_model::Item::Card(card) => !self.optimistic.hides(&Key(card.id.clone())),
                _ => true,
            });
            let gone = (before - section.items.len()) as u32;
            if let Some(count) = section.count.as_mut() {
                *count = count.saturating_sub(gone);
            }
        }
        Some(std::borrow::Cow::Owned(shown))
    }

    /// Once a direct Mac's late answer showed this computer's clock is off, the user is told how
    /// far and how to fix it; the requests already go out sealed on the Mac's clock.
    fn tell_clock_skew(&mut self) -> bool {
        let MacTarget::Direct(connection) = &self.target else { return false };
        let Some(skew) = connection.clock_skew() else { return false };
        let notable = alondra_client_port::transport::NOTABLE_SKEW_MS;
        if self.skew_told.is_some_and(|told| (told - skew).abs() < notable) {
            return false;
        }
        let text = alondra_client_port::transport::skew_text(connection.name(), skew);
        self.skew_told = Some(skew);
        self.notice(text);
        true
    }

    fn on_timers(&mut self) -> bool {
        let now = now_millis();
        let mut dirty = false;
        if self.flash.as_ref().is_some_and(|f| now - f.at > f.ttl) {
            self.flash = None;
            dirty = true;
        }
        if now - self.last_clock >= CLOCK_MS {
            self.last_clock = now;
            dirty = true;
        }
        dirty |= self.tick_answers(now);
        let offline = self.offline_shown();
        dirty |= std::mem::replace(&mut self.offline_drawn, offline) != offline;
        dirty |= self.tell_clock_skew();
        if matches!(self.target, MacTarget::Local)
            && let Some(notice) = alondra_client_port::transport::transport().local_notice()
        {
            self.flash = Some(Flash { text: notice, kind: FlashKind::Success, at: now, ttl: NOTICE_MS });
            dirty = true;
        }
        dirty |= self.pairing_shown.is_some() && self.pairing_armed_at(Instant::now()) != self.pairing_drawn_armed;
        let waiting = self.pairing.len();
        self.pairing.retain(|d| d.expires_at_ms > now);
        dirty |= self.pairing.len() != waiting;
        dirty |= self.version_tick();
        self.load_threads();
        dirty
    }

    fn on_paste(&mut self, s: &str) {
        self.note_activity();
        if self.spec.editor.is_some() {
            if self.modal.is_none() && self.spec.conflict.is_none() {
                self.spec_paste(s);
            }
            return;
        }
        if let Some(form) = self.elicitation.as_mut().filter(|form| form.editing()) {
            form.paste(s);
            return;
        }
        if let Some(form) = self.composer.as_mut().and_then(|composer| composer.form.as_mut()).filter(|form| form.loaded && form.primary().is_none()) {
            if form.popup.is_some() {
                for character in md::one_line(s).chars() { let _ = form.key(KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE)); }
                return;
            }
            if dropped::dropped_files(s).is_none() { return; }
        }
        if self.composer.as_ref().is_some_and(|c| c.target.takes_files())
            && let Some(files) = dropped::dropped_files(s)
        {
            for f in files {
                self.attach(f);
            }
        } else if let Some(c) = self.composer.as_mut() {
            c.input.insert_str(s);
        } else {
            self.type_in_search(|input| input.insert_str(&md::one_line(s)));
        }
    }

    fn on_key(&mut self, k: KeyEvent) -> Flow {
        self.note_activity();
        let flow = self.on_key_pressed(k);
        let flow = match self.pending_flow.take() {
            Some(pending) if matches!(flow, Flow::Go) => pending,
            _ => flow,
        };
        if self.modal.is_none() && !self.typing() {
            self.modal = self.deferred_modal.take();
        }
        flow
    }

    fn on_key_pressed(&mut self, k: KeyEvent) -> Flow {
        self.pressed = k.code;
        if let Some(text) = self.mouse.selected_text() {
            self.mouse.clear();
            match k.code {
                KeyCode::Char('y') if k.modifiers.is_empty() => {
                    self.copy_text(&text);
                    return Flow::Go;
                }
                KeyCode::Esc => return Flow::Go,
                _ => {}
            }
        }
        if self.modal.is_none() && self.spec.conflict.is_some() {
            return self.conflict_key(k);
        }
        if self.modal.is_none() && self.spec.editor.is_some() {
            return self.spec_editor_key(k);
        }
        if k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char('c') {
            return Flow::Quit;
        }
        if let Some(flow) = self.version_key(&k) {
            return flow;
        }
        if self.modal.is_some() {
            return self.press(k);
        }
        if self.help {
            self.help_key(k);
            return Flow::Go;
        }
        if self.usage_sheet {
            self.usage_key(k);
            return Flow::Go;
        }
        if self.composer.is_some() {
            self.composer_key(k);
            return Flow::Go;
        }
        if let Some(form) = &self.elicitation {
            if self.typed_card_id().as_deref() == Some(form.card.as_str()) {
                return self.elicitation_key(k);
            }
            self.elicitation = None;
        }
        if self.cmdline.is_some() {
            return self.cmdline_key(k);
        }
        if self
            .reader
            .as_ref()
            .is_some_and(|r| r.find.as_ref().is_some_and(|f| f.editing))
        {
            self.find_key(k);
            return Flow::Go;
        }
        if self.shell.as_ref().is_some_and(|shell| shell.map.find.as_ref().is_some_and(|find| find.editing)) {
            self.map_find_key(k);
            return Flow::Go;
        }
        if self.screen == Screen::Tasks
            && self.reader.is_none()
            && !self.schedules_open
            && self.search.is_some()
        {
            self.search_key(k);
            return Flow::Go;
        }
        let key = match self.keymap.read(k) {
            Cmd::Pending => return Flow::Go,
            Cmd::Move(keys::Motion::Top) if k.code == KeyCode::Char('g') => KeyEvent::new(KeyCode::Home, KeyModifiers::NONE),
            _ => k,
        };
        self.press(key)
    }

    fn switch_screen(&mut self) {
        self.show(match self.screen {
            Screen::Inbox => Screen::Tasks,
            Screen::Tasks => Screen::Inbox,
        });
    }

    fn show(&mut self, screen: Screen) {
        self.screen = screen;
        self.search = None;
        self.kept_detail = None;
        self.card_menu = None;
        self.elicitation = None;
        self.view_navigation.clear();
        self.settings_after_view = None;
        self.schedules_open = false;
        self.rules = None;
        self.mcp_servers = None;
        self.metrics = None;
        self.focus = Pane::List;
        self.agent_zoom = false;
        self.task_zoom = false;
        self.threads_asked = None;
        self.card_view = None;
        self.card_view_asked = None;
        self.home_view = None;
        self.screen_view_asked = None;
        self.sel = None;
        self.sel_idx = 0;
        self.load_screen_view();
        self.load_selected_view();
        self.sync_open_views();
    }

    fn reload_schedules(&mut self) {
        self.home_view = None;
        self.screen_view_asked = None;
        self.load_screen_view();
    }


    fn help_key(&mut self, k: KeyEvent) {
        match self.keymap.read(k) {
            Cmd::Move(m) => {
                self.help_scroll =
                    keys::scroll(self.help_scroll, m, self.help_view.h, self.help_view.total)
            }
            Cmd::Pending => {}
            _ => self.help = false,
        }
    }

    fn usage_key(&mut self, k: KeyEvent) {
        match self.keymap.read(k) {
            Cmd::Move(m) => self.usage_scroll = keys::scroll(self.usage_scroll, m, self.usage_view.h, self.usage_view.total),
            Cmd::Pending => {}
            _ => self.usage_sheet = false,
        }
    }

    fn cmdline_key(&mut self, k: KeyEvent) -> Flow {
        let Some(input) = self.cmdline.as_mut() else {
            return Flow::Go;
        };
        match k.code {
            KeyCode::Esc => self.cmdline = None,
            KeyCode::Backspace if input.text().is_empty() => self.cmdline = None,
            KeyCode::Enter => {
                let line = input.text();
                self.cmdline = None;
                return self.run_command(line.trim());
            }
            _ => {
                input.handle(k);
            }
        }
        Flow::Go
    }

    fn compose(&mut self, target: Target, prefill: &str) {
        let view = match &target {
            Target::Form { view } => Some(view.clone()),
            _ => None,
        };
        let form = view.as_deref().map(work::OptionsForm::new);
        self.composer = Some(Composer {
            target,
            input: TextInput::with(prefill),
            chips: vec![],
            form,
        });
        if let Some(view) = view {
            self.load_form(&view, None);
        }
    }

    /// Asks alondrad for the open issues, which it keeps for ten minutes unless `refresh`.
    fn load_issues(&self, refresh: bool) {
        self.spawn(move |tx, target| {
            let key = if refresh {
                "issue_picker?refresh=1"
            } else {
                "issue_picker"
            };
            let result = Client::for_target(target, Duration::from_secs(40))
                .views(key, None)
                .map_err(|e| format!("{e:#}"))
                .map(|view| {
                    let issues = view
                        .sections
                        .iter()
                        .flat_map(|section| &section.items)
                        .filter_map(|item| {
                            let alondra_view_model::Item::Row(row) = item else {
                                return None;
                            };
                            let (repo, number) = row.id.rsplit_once('#')?;
                            let number = number.parse().ok()?;
                            let updated_at = match &row.trailing {
                                Some(alondra_view_model::Trailing::Time { at, .. }) => {
                                    Some(at.clone())
                                }
                                _ => None,
                            };
                            Some(alondra_core::issues::Issue {
                                repo: repo.to_owned(),
                                number,
                                title: row.subtitle.clone().unwrap_or_else(|| row.title.clone()),
                                url: format!("https://github.com/{repo}/issues/{number}"),
                                author: None,
                                association: None,
                                labels: row.badges.iter().map(|badge| badge.text.clone()).collect(),
                                updated_at,
                                comments: 0,
                            })
                        })
                        .collect();
                    (issues, view.empty.map(|notice| notice.text))
                });
            let _ = tx.send(Msg::Issues(result));
        });
    }

    /// The server's form for `view`, with the fields it offers for `project`.
    fn load_form(&self, view: &str, project: Option<String>) {
        let view = view.to_owned();
        let key = match &project {
            Some(project) => format!("{view}?project={}", crate::routes::urlencode(project)),
            None => view.clone(),
        };
        self.spawn(move |tx, target| {
            let result = Client::for_target(target, Duration::from_secs(25))
                .views(&key, None)
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::FormView {
                view,
                project,
                result,
            });
        });
    }


    fn composer_key(&mut self, k: KeyEvent) {
        let Some(c) = self.composer.as_mut() else {
            return;
        };
        if let Some(form) = c.form.as_mut() {
            match form.key(k) {
                work::FormKey::Handled => return,
                work::FormKey::Reload(project) => {
                    let view = form.view.clone();
                    return self.load_form(&view, Some(project));
                }
                work::FormKey::LoadIssues(refresh) => return self.load_issues(refresh),
                work::FormKey::NotMine => {}
            }
        }
        if c.form.as_ref().is_some_and(|form| form.loaded && form.primary().is_none())
            && (!matches!(k.code, KeyCode::Esc | KeyCode::Enter) || k.code == KeyCode::Enter && k.modifiers.intersects(KeyModifiers::ALT | KeyModifiers::SHIFT)) { return; }
        match k.code {
            KeyCode::Esc => self.composer = None,
            KeyCode::Enter
                if k.modifiers
                    .intersects(KeyModifiers::ALT | KeyModifiers::SHIFT) =>
            {
                c.input.handle(k);
            }
            KeyCode::Enter => self.submit(),
            KeyCode::Backspace if c.input.text().is_empty() && !c.chips.is_empty() => {
                if let Some(chip) = c.chips.pop() {
                    self.pictures.forget_preview(chip.seq);
                }
            }
            _ => {
                c.input.handle(k);
            }
        }
    }

    fn submit(&mut self) {
        let Some(mut c) = self.composer.take() else {
            return;
        };
        let text = c.input.text().trim().to_string();
        let needs_text = match &c.target {
            Target::ViewAction { required, .. } => *required,
            Target::Message { message, .. } if message.kind == ops::MessageKind::MoreContext => {
                false
            }
            Target::Message { .. } => c.chips.is_empty(),
            Target::Form { .. } => false,
            Target::Comment { .. } | Target::General { .. } => false,
            Target::McpReturn { .. } | Target::AccountPosition => true,
            Target::ReportDescription { .. } => false,
        };
        if needs_text && text.is_empty() {
            self.composer = Some(c);
            return;
        }
        if c.chips.iter().any(|c| c.upload == Upload::Sending) {
            self.composer = Some(c);
            self.flash(tr!(
                "Still copying the attachments: ⏎ again in a moment",
                "Aún se están copiando los adjuntos: ⏎ otra vez en un momento"
            ));
            return;
        }
        if matches!(c.target, Target::Form { .. }) {
            return self.submit_form(c, text);
        }
        let attachments = dropped::stored(&c.chips);
        if !matches!(c.target, Target::Comment { .. } | Target::General { .. }) {
            for chip in &c.chips {
                self.pictures.forget_preview(chip.seq);
            }
        }
        match c.target {
            Target::ViewAction {
                action_id,
                label,
                data_epoch,
                option_id,
                allow_attachments,
                acting,
                review,
                secret,
                fields,
                ..
            } => {
                if secret {
                    self.optimistic.secret_action(&action_id);
                }
                let mut input = json!({});
                if !text.trim().is_empty() {
                    input["text"] = Value::String(text);
                }
                if !fields.is_empty() {
                    input["fields"] = json!(fields);
                }
                if allow_attachments && !attachments.is_empty() {
                    let ids = attachments
                        .iter()
                        .map(|attachment| attachment.id.clone())
                        .collect::<Vec<_>>();
                    input["attachments"] = json!(ids);
                }
                let request =
                    Client::action_body(&data_epoch, &action_id, option_id.as_deref(), input);
                if let (Some(key), Some(command)) = (review, request["command_id"].as_str()) {
                    self.review_sends.insert(command.to_owned(), key);
                }
                self.keep_typed(&request, &label);
                self.submit_view_request(request, acting);
            }
            Target::Message {
                key,
                mut message,
                name,
                title,
            } => {
                message.text = text;
                message.attachments = attachments;
                let ok = if message.mark_read {
                    trf!(
                        "Sent to {name} and marked read",
                        "Enviado a {name} y marcado leído"
                    )
                } else {
                    trf!("Sent to {name}", "Enviado a {name}")
                };
                let draft = unsent::Draft::new(key, message, name, title, c.chips.clone(), ok, now_millis());
                self.message(draft);
            }
            Target::Form { .. } => {}
            Target::McpReturn { card, server, .. } => self.mcp_give_back(&card, &server, text),
            Target::ReportDescription { failure } => self.build_crash_report(failure, text),
            Target::AccountPosition => self.account_order_positioned(&text),
            Target::Comment { block, quote } => {
                let Some(key) = self.reader.as_ref().map(|r| r.key.clone()) else {
                    return;
                };
                let review = self.reviews.entry(key).or_default();
                review.chips.extend(c.chips);
                review.comments.retain(|c| c.block != block);
                if !text.is_empty() {
                    review.comments.push(Comment { block, quote, text });
                    review.comments.sort_by_key(|c| c.block);
                }
            }
            Target::General { send } => {
                let Some(key) = self.reader.as_ref().map(|r| r.key.clone()) else {
                    return;
                };
                let review = self.reviews.entry(key).or_default();
                review.general = text;
                review.chips.extend(c.chips);
                if send {
                    self.send_review();
                }
            }
        }
    }

    fn submit_form(&mut self, c: Composer, text: String) {
        let attachments = dropped::stored(&c.chips);
        let ids: Vec<String> = attachments.iter().map(|a| a.id.clone()).collect();
        let Some((form, submit)) = c
            .form
            .as_ref()
            .and_then(|form| form.submit.as_ref().map(|submit| (form, submit)))
        else {
            self.composer = Some(c);
            self.flash(tr!("Still loading the form", "Aún se está cargando el formulario"));
            return;
        };
        if let Some(reason) = form.intent_error() { self.composer = Some(c); self.fail(reason); return; }
        let fields = form.submitted(&text, &ids);
        let checked = validate_view_fields(&form.fields, &fields);
        let request = Client::action_body(
            &submit.data_epoch,
            &submit.action_id,
            None,
            form.input(&text, &ids),
        );
        if let Err(error) = checked {
            self.composer = Some(c);
            self.fail(error.to_string());
            return;
        }
        for chip in &c.chips {
            self.pictures.forget_preview(chip.seq);
        }
        self.submit_view_request(request, None);
    }

    pub(super) fn close_reading(&mut self) {
        self.reader = None;
        self.shell = None;
    }

    /// Opens the reader on what is selected, or the tabs of a card that has them.
    fn open_reader(&mut self) {
        if let Some(view) = self
            .card_view
            .as_ref()
            .filter(|view| self.selected_view_key().as_deref() == Some(view.key.as_str()))
            .cloned()
        {
            if view.tabs.is_empty() {
                self.read_card_view(view, None);
            } else {
                self.open_shell(view);
            }
            return;
        }
        self.open_reader_of_detail();
    }

    pub(super) fn open_shell(&mut self, view: ViewDocument) {
        let first = view.tabs.first().map(|tab| tab.id.clone());
        let map = spec_map::map_of(&view, first.as_deref()).map(spec_map::MapState::new);
        let on_map = map.is_some();
        self.shell = Some(spec_map::Shell { key: view.key.clone(), tab: 0, map: map.unwrap_or_default(), reader_cursor: 0 });
        self.reader = None;
        if !on_map {
            self.read_card_view(view, first.as_deref());
        }
    }

    /// Tab and Shift+Tab: the next tab of the card on screen, or the one before.
    pub(super) fn switch_tab(&mut self, forward: bool) {
        let Some(view) = self.card_view.clone().filter(|view| self.shell.as_ref().is_some_and(|shell| shell.key == view.key)) else { return };
        let count = view.tabs.len();
        let Some(shell) = self.shell.as_mut().filter(|_| count > 1) else { return };
        if let Some(reader) = &self.reader {
            shell.reader_cursor = reader.cursor;
        }
        shell.tab = (shell.tab + if forward { 1 } else { count - 1 }) % count;
        let tab = view.tabs[shell.tab].id.clone();
        let cursor = shell.reader_cursor;
        match spec_map::map_of(&view, Some(&tab)) {
            Some(map) => {
                self.reader = None;
                if let Some(shell) = self.shell.as_mut() {
                    shell.map.settle(map);
                }
            }
            None => {
                self.read_card_view(view, Some(&tab));
                if let Some(reader) = self.reader.as_mut() {
                    reader.cursor = cursor.min(reader.blocks.len().saturating_sub(1));
                    reader.settle_cursor();
                }
            }
        }
    }

    fn read_card_view(&mut self, view: ViewDocument, tab: Option<&str>) {
        {
            let title = view_render::typed_card(&view).map(|card| card.title.clone())
                .or_else(|| view.title.clone()).unwrap_or_else(|| view.key.clone());
            let title_of_card = title.clone();
            let mut text = format!("# {title}");
            let mut parts = Vec::new();
            let mut read = Vec::new();
            let mut options = Vec::new();
            let offered: Vec<&str> = view.sections.iter().filter(|section| section.id == "agent_actions").flat_map(|section| &section.items)
                .filter_map(|item| match item { alondra_view_model::Item::Actions(bar) => Some(&bar.actions), _ => None })
                .flatten().map(|action| action.id.as_str()).collect();
            let mut offered_numbers: Vec<(String, usize)> = Vec::new();
            let on_tab = |section: &&alondra_view_model::Section| tab.is_none() || section.tab.is_none() || section.tab.as_deref() == tab;
            for section in view.sections.iter().filter(on_tab) {
                if matches!(section.id.as_str(), "context" | "history") && !options.is_empty() {
                    read.push(Part::Text(std::mem::take(&mut text)));
                    read.push(Part::Blocks(std::mem::take(&mut options)));
                }
                let words = || section.items.iter().filter_map(|item| match item {
                    alondra_view_model::Item::Markdown(markdown) => Some(markdown.text.as_str()),
                    _ => None,
                }).collect::<Vec<_>>().join("\n\n");
                // implements: delivery-card/agent-actions
                if section.id == "agent_actions" {
                    if let Some(title) = &section.title {
                        text.push_str(&format!("\n\n## {title}"));
                    }
                    for item in &section.items {
                        match item {
                            alondra_view_model::Item::Markdown(markdown) => text.push_str(&format!("\n\n{}", markdown.text)),
                            alondra_view_model::Item::Notice(notice) => text.push_str(&format!("\n\n{}", notice.text)),
                            alondra_view_model::Item::Actions(bar) => {
                                read.push(Part::Text(std::mem::take(&mut text)));
                                read.push(Part::Blocks(bar.actions.iter().filter_map(|action| {
                                    let number = offered_numbers.iter().find(|(id, _)| *id == action.id)?.1;
                                    let words: Vec<&str> = action.description.as_deref().into_iter()
                                        .chain(action.disabled_reason.as_deref().filter(|_| !action.enabled)).collect();
                                    Some(md::Block::choice(&number.to_string(), view_render::role_color(action.role, action.enabled), &action.label, Some(&words.join("\n"))))
                                }).collect()));
                            }
                            _ => {}
                        }
                    }
                    continue;
                }
                if let Some(title) = &section.title {
                    if section.collapsed && !section.items.is_empty() {
                        read.push(Part::Text(std::mem::take(&mut text)));
                        read.push(Part::Folded { key: section.id.clone(), title: title.clone(), body: view_render::folded_body(section, &title_of_card) });
                        continue;
                    }
                    if matches!(section.id.as_str(), "specs" | "plan") {
                        text.push_str(&format!("\n\n## {title}"));
                    }
                    if section.style == Some(alondra_view_model::SectionStyle::Callout) {
                        let quoted: String = format!("**{title}**\n\n{}", words()).lines().map(|line| format!("> {line}\n")).collect();
                        text.push_str(&format!("\n\n{quoted}"));
                        continue;
                    }
                }
                for item in &section.items {
                    match item {
                        alondra_view_model::Item::Markdown(markdown) => {
                            if let Some((before, detail)) = view_render::technical_split(&markdown.text) {
                                text.push_str(&format!("\n\n{before}"));
                                read.push(Part::Text(std::mem::take(&mut text)));
                                read.push(Part::Blocks(std::mem::take(&mut options)));
                                read.push(Part::Blocks(vec![md::Block::toned(tr!("TECHNICAL DETAIL", "DETALLE TÉCNICO"), ratatui::style::Color::DarkGray)]));
                                text.push_str(detail);
                            } else if !markdown.text.is_empty() {
                                text.push_str(&format!("\n\n{}", view_render::report_body(&markdown.text, &title)));
                            }
                        }
                        alondra_view_model::Item::ContentRef(content)
                            if content.kind != alondra_view_model::ContentKind::Diff =>
                        {
                            parts.push(Part::File {
                                name: content.title.clone(),
                                route: content.fetch.clone(),
                                kind: None,
                                size: None,
                            });
                        }
                        alondra_view_model::Item::Card(card) => {
                            if md::inline_text(&card.title) != md::inline_text(&title) {
                                text.push_str(&format!("\n\n## {}", card.title));
                            }
                            if let Some(subject) = view_render::card_subject(card) {
                                let task = view_render::card_task_id(card);
                                let block = md::Block::toned(&subject, ratatui::style::Color::DarkGray);
                                read.push(Part::Text(std::mem::take(&mut text)));
                                read.push(Part::Blocks(vec![match task {
                                    Some(task) => block.opening(md::Target { kind: md::TargetKind::View, url: format!("task:{}", task.0), label: subject }),
                                    None => block,
                                }]));
                            }
                            offered_numbers = card.actions.iter().take(view_render::BUTTONS).enumerate()
                                .filter(|(_, action)| offered.contains(&action.id.as_str())).map(|(index, action)| (action.id.clone(), index + 1)).collect();
                            options = card.actions.iter().take(view_render::BUTTONS).enumerate().filter(|(_, action)| !offered.contains(&action.id.as_str())).map(|(index, action)| {
                                let words = action.disabled_reason.as_ref().filter(|_| !action.enabled).or(action.description.as_ref());
                                md::Block::choice(&(index + 1).to_string(), view_render::role_color(action.role, action.enabled), &action.label, words.map(String::as_str))
                            }).collect();
                            if let Some(why) = card.why.as_ref().filter(|why| !why.is_empty()) {
                                text.push_str(&format!("\n\n{why}"));
                            }
                            for context in &card.context {
                                if context.text != card.title && !card.meta.as_ref().is_some_and(|meta| meta.contains(&context.text)) {
                                    text.push_str(&format!("\n\n{}", context.text));
                                }
                            }
                            if let Some(body) = &card.body {
                                text.push_str(&format!("\n\n{}", view_render::report_body(&body.text, &card.title)));
                            }
                            parts.extend(card.attachments.iter().map(Part::attachment));
                        }
                        alondra_view_model::Item::Notice(notice) if matches!(section.id.as_str(), "specs" | "summary") => text.push_str(&format!("\n\n! {}", notice.text)),
                        item @ (alondra_view_model::Item::SpecSheet(_) | alondra_view_model::Item::DecisionSheet(_)) => {
                            read.push(Part::Text(std::mem::take(&mut text)));
                            read.push(Part::Sheet(Box::new(item.clone())));
                        }
                        item @ (alondra_view_model::Item::Facts(_) | alondra_view_model::Item::Checks(_) | alondra_view_model::Item::Timeline(_) | alondra_view_model::Item::Row(_)) => {
                            view_render::item_words(&mut text, item);
                        }
                        _ => {}
                    }
                }
            }
            read.push(Part::Text(text));
            read.push(Part::Blocks(options));
            read.append(&mut parts);
            let parts = read;
            for part in &parts {
                if let Part::File { route, kind, .. } = part
                    && files::read_up_front(*kind)
                {
                    self.fetch(route);
                }
            }
            let first_card = view
                .sections
                .iter()
                .filter(on_tab)
                .flat_map(|section| section.items.iter())
                .find_map(|item| match item {
                    alondra_view_model::Item::Card(card) => Some(card),
                    _ => None,
                });
            let (glyph, kind, color) = match first_card {
                Some(card) => (
                    view_render::icon(card.icon),
                    view_render::document_kind(&view).unwrap_or_default(),
                    view_render::icon_color(card.icon),
                ),
                None => (
                    "▤",
                    tr!("document", "documento").to_owned(),
                    ratatui::style::Color::Cyan,
                ),
            };
            let agent = first_card
                .and_then(view_render::card_agent)
                .map(|line| line.text.clone())
                .unwrap_or_default();
            let task_id = first_card.and_then(view_render::card_task_id)
                .or_else(|| view_render::fact_task_id(&view));
            let header = first_card.map(view_render::card_header).unwrap_or_default();
            self.reader = Some(Reader {
                header,
                key: Key(view.key),
                agent,
                task_id,
                title,
                kind,
                glyph,
                color,
                parts,
                blocks: vec![],
                cursor: 0,
                scroll: 0,
                ranges: vec![],
                view_h: 0,
                total: 0,
                find: None,
                picking: false,
                copying: false,
                show_from: None,
                folds: BTreeSet::new(),
            });
            self.rebuild_reader();
        }
    }

    fn open_reader_of_detail(&mut self) {
        if let Some(card) = self
            .card_view
            .as_ref()
            .and_then(view_render::detail_card)
            .cloned()
        {
            let key = self.sel.clone().unwrap_or_else(|| Key(card.id.clone()));
            let kind = card
                .eyebrow
                .as_ref()
                .map(|eyebrow| eyebrow.text.to_lowercase())
                .unwrap_or_default();
            let agent = view_render::card_agent(&card)
                .map(|line| line.text.clone())
                .unwrap_or_default();
            let task_id = view_render::card_task_id(&card);
            let (glyph, color) = (view_render::icon(card.icon), view_render::icon_color(card.icon));
            let mut text = format!("# {}", card.title);
            if let Some(why) = card.why.as_ref().filter(|why| !why.is_empty()) {
                text.push_str(&format!("\n\n{why}"));
            }
            for context in &card.context {
                text.push_str(&format!("\n\n{}", context.text));
            }
            if let Some(body) = &card.body {
                text.push_str(&format!("\n\n{}", body.text));
            }
            let mut parts = vec![Part::Text(text)];
            parts.extend(card.attachments.iter().map(Part::attachment));
            for part in &parts {
                if let Part::File { route, kind, .. } = part
                    && files::read_up_front(*kind)
                {
                    self.fetch(route);
                }
            }
            self.reader = Some(Reader {
                header: view_render::card_header(&card),
                key,
                agent,
                task_id,
                title: card.title,
                kind,
                glyph,
                color,
                parts,
                blocks: vec![],
                cursor: 0,
                scroll: 0,
                ranges: vec![],
                view_h: 0,
                total: 0,
                find: None,
                picking: false,
                copying: false,
                show_from: None,
                folds: BTreeSet::new(),
            });
            self.rebuild_reader();
            return;
        }
    }

    fn rebuild_reader(&mut self) {
        let Some(r) = self.reader.as_mut() else {
            return;
        };
        let mut blocks = vec![];
        for part in &r.parts {
            match part {
                Part::Text(t) => blocks.extend(md::parse(t)),
                Part::Blocks(ready) => blocks.extend(ready.iter().cloned()),
                Part::Folded { key, title, body } => {
                    let open = r.folds.contains(key);
                    let mut head = md::Block::of_sheet(md::Kind::Head { glyph: if open { "▾" } else { "▸" }, right: vec![] }, 1, title);
                    head.fold = Some(key.clone());
                    blocks.push(head);
                    if open {
                        blocks.extend(md::parse(body));
                    }
                }
                Part::Sheet(item) => match item.as_ref() {
                    alondra_view_model::Item::SpecSheet(spec) => blocks.extend(sheet::spec_blocks(spec, &r.folds)),
                    alondra_view_model::Item::DecisionSheet(decision) => blocks.extend(sheet::decision_blocks(decision)),
                    _ => {}
                },
                Part::File { name, route, kind, size } => {
                    blocks.push(Block::label(&format!("{} {name}", files::glyph(*kind))));
                    let opens = md::Target {
                        kind: md::TargetKind::Stored,
                        url: route.clone(),
                        label: name.clone(),
                    };
                    if !files::read_up_front(*kind) {
                        blocks.push(Block::para(&files::not_read(name, *kind, *size)).opening(opens));
                        continue;
                    }
                    if *kind == Some(alondra_view_model::AttachmentKind::Image) || (self.pictures.has(route) && !self.files.contains_key(route)) {
                        blocks.push(Block::attached_image(name, route, *size));
                        continue;
                    }
                    match self.files.get(route) {
                        Some(Ok(files::FileBody::Text(text))) => blocks.extend(md::parse(text)),
                        Some(Ok(body)) => blocks.push(Block::para(&files::not_text(name, body, *size)).opening(opens)),
                        Some(Err(e)) => blocks.push(Block::para(&trf!(
                            "Could not load the file: {e}",
                            "No he podido cargar el fichero: {e}"
                        ))),
                        None => blocks.push(Block::para(tr!("Loading…", "Cargando…"))),
                    }
                }
            }
        }
        md::add_path_targets(&mut blocks);
        r.blocks = blocks;
        r.settle_cursor();
    }

    fn reader_cmd(&mut self, cmd: Cmd) {
        let Some(r) = self.reader.as_mut() else {
            return;
        };
        match cmd {
            Cmd::Move(keys::Motion::Down) => r.down(),
            Cmd::Move(keys::Motion::Up) => r.up(),
            Cmd::Move(keys::Motion::Top) => r.top(),
            Cmd::Move(keys::Motion::Bottom) => r.bottom(),
            Cmd::Move(m) => {
                let d = keys::lines(m, r.view_h).unwrap_or(0);
                r.scroll_by(d);
            }
            Cmd::Back | Cmd::Left | Cmd::Expand | Cmd::Right | Cmd::Pending | Cmd::Other(_) => {}
        }
    }

    fn find_key(&mut self, k: KeyEvent) {
        let Some(r) = self.reader.as_mut() else {
            return;
        };
        let Some(f) = r.find.as_mut() else { return };
        match k.code {
            KeyCode::Esc => r.find = None,
            KeyCode::Enter => {
                f.editing = false;
                let q = f.input.text();
                if q.trim().is_empty() {
                    r.find = None;
                } else if !r.jump(true, true) {
                    self.fail(trf!("Not found: {q}", "No aparece: {q}"));
                }
            }
            _ => {
                f.input.handle(k);
            }
        }
    }

    /// A digit in the reader answers with that option, and the comments go with it.
    fn answer_with_comments(&mut self, k: KeyEvent) {
        let Some(key) = self.reader.as_ref().map(|r| r.key.clone()) else {
            return;
        };
        let has_review = self
            .reviews
            .get(&key)
            .is_some_and(|review| !review.is_empty());
        if has_review {
            let accepts_text = self
                .card_view
                .as_ref()
                .and_then(|view| inbox::view_key_choice(view, k))
                .is_some_and(|(action, option)| inbox::carries_words(&action, option.as_ref()));
            if !accepts_text {
                self.fail(tr!("That key sends no words: your comments stay here. Press an option to send them with it.",
                    "Esa tecla no envía texto: tus comentarios se quedan aquí. Pulsa una opción para enviarlos con ella."));
                return;
            }
        }
        let screens = self.view_navigation.len();
        let _ = self.view_action_key(k);
        if self.view_navigation.len() > screens {
            self.close_reading();
        }
        if has_review
            && let Some(review) = self.reviews.get(&key)
            && let Some(composer) = self.composer.as_mut()
        {
            composer.input = TextInput::with(&review.feedback());
            composer.chips.extend(review.chips.clone());
            if let Target::ViewAction { review, .. } = &mut composer.target {
                *review = Some(key);
            }
        }
    }

    /// Folds or unfolds what the selected block heads; each comment stays on the part it quotes,
    /// or on the head that now hides it.
    fn fold_block(&mut self) {
        let Some(r) = self.reader.as_mut() else { return };
        let Some(fold) = r.blocks.get(r.cursor).and_then(|block| block.fold.clone()) else { return };
        if !r.folds.remove(&fold) {
            r.folds.insert(fold.clone());
        }
        let key = r.key.clone();
        self.rebuild_reader();
        let Some(r) = self.reader.as_mut() else { return };
        if let Some(at) = r.blocks.iter().position(|block| block.fold.as_ref() == Some(&fold)) {
            r.cursor = at;
        }
        if let Some(review) = self.reviews.get_mut(&key) {
            for comment in &mut review.comments {
                let found = r.blocks.iter().position(|block| block.commentable() && block.quote() == comment.quote)
                    .or_else(|| r.blocks.iter().position(|block| block.commentable() && comment.quote.starts_with(&block.quote())));
                if let Some(at) = found {
                    comment.block = at;
                }
            }
        }
    }

    fn open_block(&mut self) {
        self.pick_target_or(false);
    }

    fn copy_link(&mut self) {
        self.pick_target_or(true);
    }

    fn pick_target_or(&mut self, copying: bool) {
        let Some(r) = self.reader.as_mut() else {
            return;
        };
        let Some(b) = r.blocks.get(r.cursor) else {
            return;
        };
        match b.targets.as_slice() {
            [] => {}
            [target] => {
                let target = target.clone();
                self.use_target(&target, copying);
            }
            _ => {
                r.picking = true;
                r.copying = copying;
                self.flash = None;
            }
        }
    }

    fn pick_target(&mut self, key: KeyEvent) {
        let Some(r) = self.reader.as_mut() else {
            return;
        };
        r.picking = false;
        let copying = r.copying;
        let KeyCode::Char(c @ '1'..='9') = key.code else {
            return;
        };
        let target = r
            .blocks
            .get(r.cursor)
            .and_then(|b| b.targets.get(c as usize - '1' as usize))
            .cloned();
        if let Some(target) = target {
            self.use_target(&target, copying);
        }
    }

    fn use_target(&mut self, target: &md::Target, copying: bool) {
        if !copying {
            self.open_target(target);
            return;
        }
        let text = if target.stored().is_some() { target.label.clone() } else { target.url.clone() };
        self.copy_text(&text);
    }

    /// The mouse: a drag selects text inside the panel where it began and copies it when it ends,
    /// and the wheel scrolls the panel under the pointer.
    fn on_mouse(&mut self, event: crossterm::event::MouseEvent) {
        use crossterm::event::{MouseButton, MouseEventKind};
        self.note_activity();
        if self.spec.editor.is_some() {
            if self.modal.is_none() && !self.help && self.spec.conflict.is_none() {
                self.spec_mouse(event);
            }
            return;
        }
        let (x, y) = (event.column, event.row);
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => self.mouse.down(x, y, now_millis()),
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some((zone, edge)) = self.mouse.drag(x, y) {
                    self.scroll_zone(zone, if edge == selection::Edge::Above { -1 } else { 1 });
                }
            }
            MouseEventKind::Up(MouseButton::Left) => {
                if let Some(text) = self.mouse.up() {
                    self.copy_text(&text);
                }
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let delta = if event.kind == MouseEventKind::ScrollUp { -3 } else { 3 };
                if let Some(zone) = self.mouse.region_at(x, y).map(|region| region.zone) {
                    self.scroll_zone(zone, delta);
                }
            }
            _ => {}
        }
    }

    /// Scrolls the panel of a zone by lines; the list moves its selection instead.
    fn scroll_zone(&mut self, zone: selection::Zone, lines: isize) {
        match zone {
            selection::Zone::Reader => {
                if let Some(r) = self.reader.as_mut() {
                    r.scroll_by(lines);
                }
            }
            selection::Zone::Detail => {
                let max = self.detail_view.total.saturating_sub(self.detail_view.h);
                self.detail_scroll = self.detail_scroll.saturating_add_signed(lines).min(max);
            }
            selection::Zone::List => {
                let motion = if lines < 0 { keys::Motion::Up } else { keys::Motion::Down };
                self.inbox_cmd(Cmd::Move(motion));
            }
            selection::Zone::Help => {
                let max = self.help_view.total.saturating_sub(self.help_view.h);
                self.help_scroll = self.help_scroll.saturating_add_signed(lines).min(max);
            }
            selection::Zone::Comments => {}
        }
    }

    fn copy_block(&mut self) {
        let text = self.reader.as_ref().and_then(|r| r.blocks.get(r.cursor)).map(Block::source);
        if let Some(text) = text {
            self.copy_text(&text);
        }
    }

    fn copy_reader(&mut self) {
        let Some(r) = self.reader.as_ref() else { return };
        let mut text = String::new();
        let mut before: Option<&Block> = None;
        for block in &r.blocks {
            let source = block.source();
            if source.is_empty() {
                continue;
            }
            if before.is_some() {
                text.push_str("\n\n");
            }
            text.push_str(&source);
            before = Some(block);
        }
        self.copy_text(&text);
    }

    fn copy_card(&mut self) {
        let text = self.current_view().and_then(view_render::detail_card).map(view_render::card_source);
        if let Some(text) = text {
            self.copy_text(&text);
        }
    }

    fn copy_card_link(&mut self) {
        let link = self.current_view().and_then(view_render::detail_card).and_then(view_render::card_link);
        if let Some(link) = link {
            self.copy_text(&link);
        }
    }

    fn copy_text(&mut self, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        if !clipboard::copy(text) {
            self.fail(tr!(
                "Could not copy: this terminal gives no access to the clipboard",
                "No he podido copiar: este terminal no da acceso al portapapeles"
            ));
            return;
        }
        let what = md::truncate(&md::one_line(text), 40);
        self.flash(trf!("Copied: {what}", "Copiado: {what}"));
    }

    fn open_target(&mut self, target: &md::Target) {
        self.use_stored_or_link(target, Opening::App);
    }

    fn preview_block(&mut self) {
        let target = self
            .reader
            .as_ref()
            .and_then(|r| r.blocks.get(r.cursor))
            .and_then(|b| b.targets.iter().find(|t| t.stored().is_some()))
            .cloned();
        if let Some(target) = target {
            self.use_stored_or_link(&target, Opening::QuickLook);
        }
    }

    fn use_stored_or_link(&mut self, target: &md::Target, how: Opening) {
        let label = md::one_line(&target.label);
        if target.kind == md::TargetKind::View {
            self.reader = None;
            self.navigate_view(&target.url);
        } else if let Some(route) = target.stored() {
            let name = match crate::doc_images::stored_image(route) {
                Some(reference) => reference.rsplit('/').next().unwrap_or(reference).to_owned(),
                None => target.label.clone(),
            };
            let route = route.to_owned();
            self.pending(trf!("Downloading “{label}”…", "Bajando «{label}»…"));
            self.spawn(move |tx, mac| {
                let _ = tx.send(match open_stored(mac, &name, &route, how) {
                    Ok(true) => Msg::Opened(trf!("Opened “{label}”", "Abierto «{label}»")),
                    Ok(false) => Msg::Opened(trf!("Shown in the Finder: “{label}”", "Mostrado en el Finder: «{label}»")),
                    Err(e) => Msg::SyncError(trf!(
                        "Could not open {name}: {e}",
                        "No he podido abrir {name}: {e}"
                    )),
                });
            });
        } else if target.kind == md::TargetKind::Path {
            self.open_path(&target.url);
        } else if target.openable() {
            open_with_mac(&target.url);
            self.flash(trf!("Opened “{label}”", "Abierto «{label}»"));
        } else if target.local() {
            self.fail(tr!(
                "This image is a file on the Mac that wrote the document: it cannot be opened from here",
                "Esta imagen es un fichero del Mac que escribió el documento: no se puede abrir desde aquí"
            ));
        } else {
            let url = &target.url;
            self.fail(trf!(
                "Only web and mail links open from a document: {url}",
                "Desde un documento solo se abren enlaces web y de correo: {url}"
            ));
        }
    }

    fn open_path(&mut self, path: &str) {
        let label = md::one_line(path);
        if !self.target.is_local() {
            self.fail(trf!(
                "{label} is on the Mac that runs Alondra, not on this one: copy it with Shift+L",
                "{label} está en el Mac donde corre Alondra, no en este: cópiala con Shift+L"
            ));
            return;
        }
        let Some(found) = local_path(path) else {
            self.fail(trf!(
                "{label} does not exist on this Mac",
                "{label} no existe en este Mac"
            ));
            return;
        };
        let target = found.to_string_lossy();
        let opened = if runs_or_holds_files(&found) {
            reveal_in_finder(&target);
            false
        } else {
            hand_to_mac(&target, Opening::App)
        };
        self.flash(if opened {
            trf!("Opened “{label}”", "Abierto «{label}»")
        } else {
            trf!("Shown in the Finder: “{label}”", "Mostrado en el Finder: «{label}»")
        });
    }

    fn comment_block(&mut self) {
        if self.request_change_on_passage() {
            return;
        }
        let Some(r) = self.reader.as_ref() else {
            return;
        };
        let Some(b) = r.blocks.get(r.cursor).filter(|b| b.commentable()) else {
            return;
        };
        let (block, quote) = (r.cursor, b.quote());
        let prefill = self
            .reviews
            .get(&r.key)
            .and_then(|rv| rv.comments.iter().find(|c| c.block == block))
            .map(|c| c.text.clone())
            .unwrap_or_default();
        self.compose(Target::Comment { block, quote }, &prefill);
    }

    fn comment_general(&mut self) {
        let Some(key) = self.reader.as_ref().map(|r| r.key.clone()) else {
            return;
        };
        let prefill = self
            .reviews
            .get(&key)
            .map(|rv| rv.general.clone())
            .unwrap_or_default();
        self.compose(Target::General { send: false }, &prefill);
    }

    fn delete_comment(&mut self) {
        let Some((key, block)) = self.reader.as_ref().map(|r| (r.key.clone(), r.cursor)) else {
            return;
        };
        if let Some(rv) = self.reviews.get_mut(&key) {
            let before = rv.comments.len();
            rv.comments.retain(|c| c.block != block);
            if rv.comments.len() < before {
                self.flash(tr!("Comment deleted", "Comentario borrado"));
            }
        }
    }

    /// The view on screen while it still answers for what is being read. A document's screen stays
    /// when the card asking about it goes, with nothing left to press.
    fn answering_view(&self, key: &str) -> Option<&ViewDocument> {
        self.card_view.as_ref().filter(|view| {
            view.key == key && !(key.starts_with("document:") && view_render::actions(view).is_empty())
        })
    }

    /// The action the reader's comments are sent with: feedback on a delivery, a reply otherwise.
    fn review_action(&self, view: &ViewDocument) -> Option<alondra_view_model::Action> {
        view_render::actions(view).into_iter().find(|action| {
            action.enabled
                && matches!(action.input, alondra_view_model::Input::Text { .. })
                && alondra_view_model::action_id::ActionId::parse(&action.id).is_ok_and(|id| {
                    matches!(
                        id.verb,
                        alondra_view_model::action_id::Verb::Changes
                            | alondra_view_model::action_id::Verb::Reply
                    )
                })
        })
    }

    /// The reader's comments go back to whoever the reading is about: feedback on a delivery, a
    /// reply to information, and on a question the option the user picks carries them.
    fn send_review(&mut self) {
        let Some(key) = self.reader.as_ref().map(|r| r.key.clone()) else {
            return;
        };
        if let Some(view) = self.answering_view(&key.0) {
            let Some(action) = self.review_action(view) else {
                self.fail(tr!(
                    "Press the number of the option your comments go with",
                    "Pulsa el número de la opción con la que van tus comentarios"
                ));
                return;
            };
            let required = match &action.input {
                alondra_view_model::Input::Text { required, .. } => *required,
                _ => return,
            };
            let epoch = view.data_epoch.clone();
            let acting = Acting {
                origin: self.sel.clone().unwrap_or_else(|| Key(view.key.clone())),
                stamp: action.stamp.clone(),
                hides: action.resolves_card,
                label: action.label.clone(),
            };
            let review = self.reviews.get(&key);
            let text = review
                .filter(|review| !review.is_empty())
                .map(Review::feedback)
                .unwrap_or_default();
            let chips = review
                .map(|review| review.chips.clone())
                .unwrap_or_default();
            self.compose(
                Target::ViewAction {
                    action_id: action.id,
                    label: action.label,
                    data_epoch: epoch,
                    option_id: None,
                    required,
                    allow_attachments: action.attachments,
                    acting: Some(acting),
                    review: Some(key.clone()),
                    secret: false,
                    fields: Default::default(),
                },
                &text,
            );
            if let Some(composer) = self.composer.as_mut() {
                composer.chips.extend(chips);
            }
            return;
        }
        self.send_review_to_node(key);
    }

    /// The card went (its node asked again about a newer revision, or withdrew it) while the user
    /// was commenting: the comments go to that node as a message, about what the user read.
    fn send_review_to_node(&mut self, key: Key) {
        let Some(review) = self.reviews.get(&key).filter(|review| !review.is_empty()) else {
            self.fail(tr!(
                "No comments to send",
                "No hay comentarios que enviar"
            ));
            return;
        };
        let Some((task, name, title)) = self.reader.as_ref().and_then(|reader| {
            Some((reader.task_id.clone()?, reader.agent.clone(), reader.title.clone()))
        }) else {
            self.fail(tr!(
                "This card is gone and has no node to send your comments to: they stay here.",
                "Esta tarjeta ya no está y no tiene nodo al que enviar tus comentarios: se quedan aquí."
            ));
            return;
        };
        let title = md::one_line(&title);
        let text = format!(
            "{}\n\n{}",
            trf!(
                "My comments on “{title}”, on the version I was reading (its card was gone when I sent them):",
                "Mis comentarios sobre «{title}», sobre la versión que estaba leyendo (su tarjeta ya no estaba cuando los envié):"
            ),
            review.feedback()
        );
        let mut message = ops::Message::to(None, ops::MessageKind::Message, text);
        message.attachments = dropped::stored(&review.chips);
        message.task = Some(task.clone());
        let ok = if name.is_empty() {
            tr!("Comments sent", "Comentarios enviados").to_owned()
        } else {
            trf!("Comments sent to {name}", "Comentarios enviados a {name}")
        };
        self.pending(tr!("Sending…", "Enviando…"));
        #[cfg(test)]
        self.posted.borrow_mut().push((format!("task:{task}"), message.body()));
        self.action_sent();
        self.spawn(move |tx, target| {
            let client = Client::for_target(target, Duration::from_secs(30));
            let result = task_node(&client, &task)
                .map(|agent| ops::Message { agent: Some(agent), ..message })
                .and_then(|message| client.post(&message.path(), &message.body()).map_err(|e| format!("{e:#}")))
                .and_then(|reply| comments_delivered(&reply, ok));
            let _ = tx.send(Msg::Posted { key: Some(key), result });
        });
    }

}

/// The node working on a task, read from the message action its detail offers.
fn task_node(client: &Client, task: &alondra_domain_model::TaskId) -> Result<AgentId, String> {
    let view = client.views(&format!("task:{task}"), None).map_err(|e| format!("{e:#}"))?;
    alondra_client_port::views::view_action(&view, |action| action.id.starts_with("msg:") && !action.id.starts_with("msg:view@"))
        .and_then(|action| alondra_view_model::action_id::ActionId::parse(&action.id).ok())
        .map(|id| AgentId(id.subject))
        .ok_or_else(|| tr!("This task has no node to send your comments to: they stay here.",
            "Esta tarea no tiene nodo al que enviar tus comentarios: se quedan aquí.").to_owned())
}

/// Whether comments sent to a node reached it: handed to its session, or queued for it, as a
/// node of the Agent SDK takes them while a turn of its runs.
fn comments_delivered(reply: &serde_json::Value, ok: String) -> Result<String, String> {
    use alondra_core::delivery::State;
    match reply.get("delivery_state").map(|state| serde_json::from_value::<State>(state.clone())) {
        None | Some(Ok(State::Handed | State::Dispatching)) => Ok(ok),
        Some(Ok(state)) => Err(crate::delivery::state_text(state).to_owned()),
        Some(Err(_)) => Err(tr!("Unknown delivery outcome", "Resultado de entrega desconocido").to_owned()),
    }
}

/// The daemon's reason an action is off, in the user's language where it is one it names.
pub fn unavailable(action: &AvailableAction) -> String {
    let reason = action.disabled_reason.clone().unwrap_or_default();
    match reason.as_str() {
        "already_read" => tr!("It is already read", "Ya está leído").into(),
        "task_not_active" => {
            tr!("The task is no longer active", "La tarea ya no está activa").into()
        }
        "invalid_action_for_kind" => tr!("It is already answered", "Ya está contestada").into(),
        "forbidden" => tr!("It is not addressed to you", "No va dirigida a ti").into(),
        _ => reason,
    }
}
