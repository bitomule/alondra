// implements: settings-screen
//! Settings, the terminal's settings screen (`,` or `:settings` from any screen). General first:
//! this Mac's settings, the `settings` section of the machine view (how PRs merge, nodes at once),
//! each picked from its menu. Then provider accounts: each account with how it is and what it takes,
//! how new work is spread, and adding one, whose sign-in runs on this screen. Then MCP servers, one
//! row with how many there are, that opens their own screen (`:mcp` opens it directly): per
//! project, each server its nodes use with how it is, and the projects no node runs in, each checked
//! on demand. Then Programs, one row with the quiet line of what can be updated, that opens their
//! own screen. Then Models and prices, one row that opens their own screen. Then Metrics, one row
//! that opens that screen (`M` and `:metrics` open it directly).
//! General and Accounts are there from the first frame, loading or saying why they could not be
//! read; a failed one is read again only when something happens, never by a clock.
//! Its buttons are the view's: Connect opens the sign-in as a card's does, Reconnect,
//! Sign out, Delete and Check go to the daemon.

use std::borrow::Cow;
use std::collections::HashMap;
use std::time::Duration;

use alondra_view_model::{Action, Icon, Item, Row, View};
use alondra_core::accounts::AccountKey;
use serde_json::json;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use super::keys::Motion;
use super::palette::{ACCENT, TEXT, selection_bar};
use super::{App, Client, Flow, Key, Msg};

pub const VIEW: &str = alondra_view_model::mcp::SERVERS_KEY;
pub const GENERAL: &str = "machine";
pub const MODELS: &str = alondra_view_model::models::MODELS_KEY;
pub const PROGRAMS: &str = alondra_view_model::programs::PROGRAMS_KEY;
pub const ACCOUNTS: &str = alondra_view_model::accounts::KEY;
const GENERAL_SECTION: &str = "settings";
const SERVERS_ROW: &str = "mcp_servers";
const REPORT_ROW: &str = "crash_report";
const METRICS_ROW: &str = "metrics";
const MODELS_ROW: &str = "models";
const PROGRAMS_ROW: &str = "programs";
const RETRY_ROW: &str = "retry";

/// A screen of its own that a row of Settings opens.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Detail {
    Servers,
    Models,
    Programs,
}

impl Detail {
    pub(super) fn row(self) -> &'static str {
        match self {
            Detail::Servers => SERVERS_ROW,
            Detail::Models => MODELS_ROW,
            Detail::Programs => PROGRAMS_ROW,
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Detail::Servers => tr!("MCP servers", "Servidores MCP"),
            Detail::Models => tr!("Models and prices", "Modelos y precios"),
            Detail::Programs => tr!("Programs", "Programas"),
        }
    }
}

/// The two parts of Settings each read apart.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    General,
    Accounts,
}

impl Part {
    const ALL: [Part; 2] = [Part::General, Part::Accounts];

    pub(super) fn key(self) -> &'static str {
        match self {
            Part::General => GENERAL,
            Part::Accounts => ACCOUNTS,
        }
    }

    fn of_key(key: &str) -> Option<Part> {
        Part::ALL.into_iter().find(|part| part.key() == key)
    }

    fn failure(self, error: &str) -> String {
        match self {
            Part::General => trf!("Can't read the general settings: {error}", "No se pueden leer los ajustes generales: {error}"),
            Part::Accounts => trf!("Can't read the accounts: {error}", "No se pueden leer las cuentas: {error}"),
        }
    }
}

/// How the reading of a part goes: whether one is under way, what the screen says of a failed one,
/// and the row that tries it again.
#[derive(Default)]
pub struct PartRead {
    reading: bool,
    error: Option<String>,
    message: Option<String>,
    retry: Option<Row>,
}

impl PartRead {
    fn set(&mut self, part: Part, reading: bool, error: Option<String>) {
        self.message = error.as_deref().map(|error| {
            let said = part.failure(error);
            match reading {
                true => format!("{said}. {}", tr!("Trying again…", "Reintentando…")),
                false => said,
            }
        });
        self.retry = (error.is_some() && !reading).then(|| plain_row(&format!("{RETRY_ROW}:{}", part.key()), Icon::History, tr!("Retry", "Reintentar").into(), None));
        (self.reading, self.error) = (reading, error);
    }

    /// What the part says besides its rows.
    fn entries(&self, loaded: bool) -> impl Iterator<Item = Entry<'_>> {
        let loading = (!loaded && self.message.is_none()).then(|| Entry::Note(tr!("Loading…", "Cargando…")));
        loading.into_iter().chain(self.message.as_deref().map(Entry::Note)).chain(self.retry.as_ref().map(Entry::Row))
    }
}

fn plain_row(id: &str, icon: Icon, title: String, subtitle: Option<String>) -> Row {
    Row {
        id: id.into(), link: None, icon, title, subtitle, badges: vec![], trailing: None, depth: 0,
        struck: false, kind: None, children: vec![], folded: false, actions: vec![], account: None, model: None, worktrees: vec![], listed_in: None,
    }
}

/// A line of the screen: a project's heading, what a section says of itself, or one of its rows.
pub enum Entry<'a> {
    Group(&'static str),
    Heading(&'a str),
    Note(&'a str),
    Row(&'a Row),
}

#[derive(Default)]
pub struct McpServers {
    pub general: Option<View>,
    pub accounts: Option<View>,
    general_read: PartRead,
    accounts_read: PartRead,
    pub view: Option<View>,
    pub models: Option<View>,
    pub programs: Option<View>,
    programs_row: Option<Row>,
    /// What the user just pressed on a row of Programs, by the action's id: the row says it at
    /// once, until the Mac refuses it or says how the program is now.
    pressed: HashMap<String, Pressed>,
    pub failed: Option<String>,
    pub sel: usize,
    pub scroll: usize,
    /// The screen open instead of Settings.
    pub detail: Option<Detail>,
    pub account_detail: Option<Row>,
    pub order: Option<AccountOrderDraft>,
    servers: Option<Row>,
    models_row: Option<Row>,
    report: Option<Row>,
    metrics: Option<Row>,
    /// What the user just picked on a General row, by the action's id: the row says it at once,
    /// until the Mac refuses it or a view of the Mac says how it is now.
    pub chosen: HashMap<String, Chosen>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chosen {
    row: String,
    line: String,
    before: Option<String>,
    applied: bool,
}

#[derive(Clone, Debug)]
struct Pressed {
    row: String,
    line: &'static str,
    applied: bool,
}

#[derive(Clone, Debug)]
pub struct AccountOrderDraft {
    pub rows: Vec<Row>,
    pub version: String,
    pub initial: Vec<AccountKey>,
    pub epoch: String,
    pub action: Action,
    pub conflict: bool,
    pub command: Option<String>,
}

impl AccountOrderDraft {
    pub fn keys(&self) -> Vec<AccountKey> { self.rows.iter().filter_map(|row| row.account.as_ref().map(|account| account.key.clone())).collect() }
    pub fn move_to(&mut self, selected: usize, target: usize) -> Option<usize> {
        if self.command.is_some() || self.conflict || selected >= self.rows.len() || target >= self.rows.len() { return None; }
        let row = self.rows.remove(selected);
        self.rows.insert(target, row);
        Some(target)
    }
}

impl McpServers {
    pub fn title(&self) -> Option<&str> {
        self.shown_view()?.title.as_deref()
    }

    /// The view of the screen open: the MCP servers' one while on Settings.
    pub fn shown_view(&self) -> Option<&View> {
        match self.detail {
            Some(Detail::Models) => self.models.as_ref(),
            Some(Detail::Programs) => self.programs.as_ref(),
            Some(Detail::Servers) | None => self.view.as_ref(),
        }
    }

    pub fn entries(&self) -> Vec<Entry<'_>> {
        if let Some(order) = &self.order {
            let mut entries = vec![Entry::Group(tr!("Account order", "Orden de cuentas"))];
            entries.push(Entry::Note(if order.command.is_some() { tr!("Waiting for confirmation. This save keeps its original command.", "Esperando confirmación. Este guardado conserva su comando original.") }
                else if order.conflict { tr!("The account configuration changed. Reload to start a new draft.", "La configuración de cuentas cambió. Recarga para empezar un borrador nuevo.") }
                else { tr!("Changes stay here until Save. New work tries accounts from top to bottom.", "Los cambios se quedan aquí hasta Guardar. El trabajo nuevo prueba las cuentas de arriba abajo.") }));
            entries.extend(order.rows.iter().map(Entry::Row));
            return entries;
        }
        if let Some(row) = &self.account_detail { return vec![Entry::Row(row)]; }
        if self.detail.is_some() {
            return sections(self.shown_view());
        }
        let mut entries = vec![Entry::Group(tr!("General", "General"))];
        entries.extend(self.general.iter().flat_map(|view| &view.sections)
            .filter(|section| section.id == GENERAL_SECTION)
            .flat_map(|section| &section.items)
            .filter_map(|item| match item {
                Item::Row(row) => Some(Entry::Row(row)),
                _ => None,
            }));
        entries.extend(self.general_read.entries(self.general.is_some()));
        entries.push(Entry::Group(tr!("Accounts", "Cuentas")));
        entries.extend(sections(self.accounts.as_ref()));
        entries.extend(self.accounts_read.entries(self.accounts.is_some()));
        if let Some(servers) = &self.servers {
            entries.push(Entry::Group(tr!("MCP servers", "Servidores MCP")));
            entries.push(Entry::Row(servers));
        }
        if let Some(programs) = &self.programs_row {
            entries.push(Entry::Group(Detail::Programs.name()));
            entries.push(Entry::Row(programs));
        }
        if let Some(models) = &self.models_row {
            entries.push(Entry::Group(tr!("Models", "Modelos")));
            entries.push(Entry::Row(models));
        }
        if let Some(metrics) = &self.metrics {
            entries.push(Entry::Group(tr!("Metrics", "Métricas")));
            entries.push(Entry::Row(metrics));
        }
        if let Some(report) = &self.report {
            entries.push(Entry::Group(tr!("Help", "Ayuda")));
            entries.push(Entry::Row(report));
        }
        entries
    }

    /// Whether the selected row is the one that opens a new crash report.
    pub fn on_report_row(&self) -> bool {
        self.detail.is_none() && self.selected().is_some_and(|row| row.id == REPORT_ROW)
    }

    fn report_row() -> Row {
        plain_row(REPORT_ROW, Icon::Warning, tr!("Send a crash report", "Enviar informe de fallo").into(), Some(tr!(
            "The logs of this Mac with everything private left out; you see exactly what is sent before it leaves",
            "Los logs de este Mac con todo lo privado fuera; antes de que salga ves exactamente lo que se envía"
        ).into()))
    }

    /// The part whose Retry the selected row is.
    pub fn on_retry_row(&self) -> Option<Part> {
        let selected = self.selected().filter(|_| self.detail.is_none())?;
        [(Part::General, &self.general_read), (Part::Accounts, &self.accounts_read)].into_iter()
            .find_map(|(part, read)| read.retry.as_ref().is_some_and(|retry| std::ptr::eq(retry, selected)).then_some(part))
    }

    fn part_read(&mut self, part: Part) -> &mut PartRead {
        match part {
            Part::General => &mut self.general_read,
            Part::Accounts => &mut self.accounts_read,
        }
    }

    /// Whether the rows of `part` have arrived at least once.
    fn loaded(&self, part: Part) -> bool {
        match part {
            Part::General => self.general.is_some(),
            Part::Accounts => self.accounts.is_some(),
        }
    }

    /// Whether the selected row is the one that opens Metrics.
    pub fn on_metrics_row(&self) -> bool {
        self.detail.is_none() && self.selected().is_some_and(|row| row.id == METRICS_ROW)
    }

    /// Whether the selected row is the one that opens the MCP servers' screen.
    pub fn on_servers_row(&self) -> bool {
        self.detail.is_none() && self.selected().is_some_and(|row| row.id == SERVERS_ROW)
    }

    /// The screen the selected row of Settings opens.
    pub fn opens(&self) -> Option<Detail> {
        let selected = self.selected().filter(|_| self.detail.is_none())?;
        [Detail::Servers, Detail::Programs, Detail::Models].into_iter().find(|detail| selected.id == detail.row())
    }

    /// Opens a screen of its own, or goes back from it to Settings, on its row.
    pub fn show_detail(&mut self, detail: Option<Detail>) {
        let from = self.detail;
        self.detail = detail;
        self.scroll = 0;
        self.sel = from.filter(|_| detail.is_none())
            .and_then(|from| self.rows().iter().position(|row| row.id == from.row())).unwrap_or(0);
    }

    /// The row Settings leads to Programs with: the quiet line, when there is something to update.
    pub(super) fn set_programs_line(&mut self, line: Option<String>) {
        let title = line.unwrap_or_else(|| tr!("Versions and updates", "Versiones y actualizaciones").to_owned());
        self.programs_row = Some(plain_row(PROGRAMS_ROW, Icon::Machine, title, None));
    }

    fn models_row() -> Row {
        plain_row(MODELS_ROW, Icon::Node, Detail::Models.name().to_owned(), None)
    }

    /// The row Settings leads to the MCP servers with: what their view says of itself.
    fn servers_row(view: Option<&View>) -> Row {
        let title = match view {
            Some(view) => view.summary.clone().unwrap_or_else(|| tr!("Open to see them", "Ábrelo para verlos").to_owned()),
            None => tr!("Loading…", "Cargando…").to_owned(),
        };
        plain_row(SERVERS_ROW, Icon::Machine, title, None)
    }

    fn metrics_row() -> Row {
        plain_row(METRICS_ROW, Icon::History, tr!("Cost, tokens and how tasks went", "Coste, tokens y cómo fueron las tareas").to_owned(), None)
    }

    pub fn rows(&self) -> Vec<&Row> {
        self.entries().into_iter().filter_map(|entry| match entry {
            Entry::Row(row) => Some(row),
            Entry::Group(_) | Entry::Heading(_) | Entry::Note(_) => None,
        }).collect()
    }

    pub fn selected(&self) -> Option<&Row> {
        self.rows().get(self.sel).copied()
    }

    pub fn step(&mut self, motion: Motion) {
        let last = self.rows().len().saturating_sub(1);
        self.sel = match motion {
            Motion::Down => self.sel + 1,
            Motion::Up => self.sel.saturating_sub(1),
            Motion::Top => 0,
            Motion::Bottom => last,
            _ => self.sel,
        }
        .min(last);
    }

    /// `row` as the screen draws it: with what the user just picked in place of what it said.
    pub fn shown<'a>(&self, row: &'a Row) -> Cow<'a, Row> {
        if let Some(order) = &self.order && let Some(position) = order.rows.iter().position(|item| item.id == row.id) {
            return Cow::Owned(Row { title: format!("{}. {}", position + 1, row.title), actions: vec![], ..row.clone() });
        }
        if let Some(pressed) = self.pressed_on(&row.id) {
            return Cow::Owned(Row { subtitle: Some(pressed.line.to_owned()), actions: vec![], ..row.clone() });
        }
        match self.chosen.values().find(|chosen| chosen.row == row.id) {
            Some(chosen) => Cow::Owned(Row { subtitle: Some(chosen.line.clone()), ..row.clone() }),
            None => Cow::Borrowed(row),
        }
    }

    fn pressed_on(&self, row: &str) -> Option<&Pressed> {
        self.pressed.values().find(|pressed| self.detail == Some(Detail::Programs) && pressed.row == row)
    }

    fn press(&mut self, row: &str, action: &Action) {
        if self.detail != Some(Detail::Programs) {
            return;
        }
        let line = match action.id.split(':').next() {
            Some("program_update") => tr!("Preparing the update…", "Preparando la actualización…"),
            Some("program_cancel") => tr!("Cancelling…", "Cancelando…"),
            Some("programs_check") => tr!("Checking…", "Comprobando…"),
            _ => tr!("Saving…", "Guardando…"),
        };
        self.pressed.insert(action.id.clone(), Pressed { row: row.to_owned(), line, applied: false });
    }

    /// The user picked `option` of `action` on the General row `row`.
    pub fn choose(&mut self, row: &Row, action: &Action, option: &alondra_view_model::ActionOption) {
        let general = self.general.iter().flat_map(|view| &view.sections).filter(|section| section.id == GENERAL_SECTION)
            .flat_map(|section| &section.items).any(|item| matches!(item, Item::Row(general) if general.id == row.id));
        if !general {
            return;
        }
        let label = option.label.split(" · ").next().unwrap_or(&option.label);
        let line = format!("{}: {label}", row.title);
        self.chosen.insert(action.id.clone(), Chosen { row: row.id.clone(), line, before: row.subtitle.clone(), applied: false });
    }

    /// The data epoch the screen's buttons act on.
    pub fn epoch(&self) -> Option<String> {
        self.shown_view().or(self.accounts.as_ref()).or(self.general.as_ref()).map(|view| view.data_epoch.clone())
    }

    /// The row the user moved to; none while the selection is still where Settings opened it, so
    /// the parts that arrive above it leave it at the top.
    fn moved_to(&self) -> Option<String> {
        self.selected().filter(|_| self.sel > 0).map(|row| row.id.clone())
    }

    /// Selects `row` again once the rows around it changed.
    fn select_again(&mut self, row: Option<String>) {
        if let Some(position) = row.and_then(|row| self.rows().iter().position(|shown| shown.id == row)) {
            self.sel = position;
        }
        self.clamp();
    }

    fn clamp(&mut self) {
        self.sel = self.sel.min(self.rows().len().saturating_sub(1));
    }
}

/// What `view` shows, section by section: its heading, its rows and what it says of itself.
fn sections(view: Option<&View>) -> Vec<Entry<'_>> {
    let mut entries = vec![];
    for section in view.iter().flat_map(|view| &view.sections) {
        if let Some(title) = &section.title {
            entries.push(Entry::Heading(title));
        }
        entries.extend(section.items.iter().filter_map(|item| match item {
            Item::Row(row) => Some(Entry::Row(row)),
            Item::Notice(notice) => Some(Entry::Note(&notice.text)),
            _ => None,
        }));
    }
    entries
}

/// The buttons of a row, numbered from 1 in the order the view gives them.
pub fn actions(row: &Row) -> Vec<&Action> {
    row.actions.iter().filter(|action| action.enabled).take(9).collect()
}

/// What a row's button says: a setting's menu is named like its row, so it reads «Change…».
pub fn button_label<'a>(row: &Row, action: &'a Action) -> &'a str {
    match action.label == row.title {
        true => tr!("Change…", "Cambiar…"),
        false => &action.label,
    }
}

fn trailing(row: &Row) -> Option<Span<'static>> {
    match &row.trailing {
        Some(alondra_view_model::Trailing::Text { text }) => Some(Span::styled(format!("  {text}"), Style::new().fg(TEXT))),
        _ => None,
    }
}

fn badge(row: &Row) -> Option<Span<'static>> {
    let label = row.badges.first()?;
    let color = match label.tone {
        alondra_view_model::Tone::Success => Color::Green,
        alondra_view_model::Tone::Critical => Color::LightRed,
        alondra_view_model::Tone::YourTurn | alondra_view_model::Tone::Warning => Color::Yellow,
        alondra_view_model::Tone::Info | alondra_view_model::Tone::Accent => Color::Cyan,
        alondra_view_model::Tone::Neutral => TEXT,
    };
    Some(Span::styled(format!("  {}", label.text), Style::new().fg(color)))
}

/// A server's name and how it is, what it says of it, its buttons when selected, and below it what
/// a check found, indented. With `always_buttons` a row not selected names its buttons too.
pub fn row_lines(row: &Row, width: usize, selected: bool, always_buttons: bool) -> Vec<Line<'static>> {
    let bar = selection_bar(selected);
    let text_width = width.saturating_sub(2);
    let lead = vec![bar.clone(), Span::raw(" ")];
    let mut title = vec![Span::styled(row.title.clone(), if selected { Style::new().add_modifier(Modifier::BOLD) } else { Style::new() })];
    title.extend(badge(row));
    title.extend(trailing(row));
    let mut lines = super::md::wrap(title, text_width, lead.clone(), lead.clone());
    for line in row.subtitle.iter().flat_map(|subtitle| subtitle.lines()).filter(|line| !line.is_empty()) {
        lines.extend(super::md::wrap(vec![Span::styled(line.to_owned(), Style::new().fg(TEXT))], text_width, lead.clone(), lead.clone()));
    }
    if let Some(reason) = row.account.as_ref().and_then(|account| account.reason.as_ref()) {
        lines.extend(super::md::wrap(vec![Span::raw(reason.clone())], text_width, lead.clone(), lead.clone()));
    }
    for child in &row.children {
        let indent = vec![bar.clone(), Span::raw("   ")];
        let mut spans = vec![Span::raw(child.title.clone())];
        spans.extend(badge(child));
        lines.extend(super::md::wrap(spans, text_width.saturating_sub(2), indent.clone(), indent));
    }
    if selected {
        let buttons: Vec<Span<'static>> = actions(row).into_iter().enumerate().flat_map(|(index, action)| [
            Span::styled(format!("{}", index + 1), Style::new().fg(ACCENT).bold()),
            Span::raw(format!(" {}   ", button_label(row, action))),
        ]).collect();
        if !buttons.is_empty() {
            lines.extend(super::md::wrap(buttons, text_width, lead.clone(), lead));
        }
    } else if always_buttons && !actions(row).is_empty() {
        let labels: Vec<&str> = actions(row).into_iter().map(|action| button_label(row, action)).collect();
        lines.extend(super::md::wrap(vec![Span::styled(labels.join("   "), Style::new().fg(crate::tui::palette::DIM))], text_width, lead.clone(), lead));
    }
    if selected {
        for action in row.actions.iter().filter(|action| !action.enabled) { if let Some(reason) = &action.disabled_reason {
            lines.extend(super::md::wrap(vec![Span::styled(format!("{}: {reason}", action.label), Style::new().fg(TEXT))], text_width, vec![bar.clone(), Span::raw(" ")], vec![bar.clone(), Span::raw(" ")]));
        } }
    }
    lines
}

impl App {
    pub(super) fn open_mcp_servers(&mut self, detail: Option<Detail>) {
        self.mcp_servers = Some(McpServers {
            detail, servers: Some(McpServers::servers_row(None)), models_row: Some(McpServers::models_row()), report: Some(McpServers::report_row()),
            metrics: Some(McpServers::metrics_row()), ..McpServers::default()
        });
        self.refresh_programs_line();
        self.load_screen(VIEW);
        if detail == Some(Detail::Programs) {
            self.load_screen(PROGRAMS);
        }
        self.load_part(Part::General);
        self.load_part(Part::Accounts);
    }

    fn load_part(&mut self, part: Part) {
        let Some(screen) = self.mcp_servers.as_mut() else { return };
        let selected = screen.moved_to();
        let read = screen.part_read(part);
        let error = read.error.take();
        read.set(part, true, error);
        screen.select_again(selected);
        self.spawn(move |tx, target| {
            let result = Client::for_target(target, Duration::from_secs(25))
                .views(part.key(), None)
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::ViewCard { key: part.key().into(), result });
        });
    }

    /// A read of the view `key` failed: when it is a part of Settings, its part says so and keeps
    /// the rows it had.
    pub(super) fn settings_read_failed(&mut self, key: &str, error: &str) {
        let Some(part) = Part::of_key(key) else { return };
        let Some(screen) = self.mcp_servers.as_mut() else { return };
        let selected = screen.moved_to();
        screen.part_read(part).set(part, false, Some(error.to_owned()));
        screen.select_again(selected);
    }

    pub(super) fn retry_settings(&mut self) {
        if let Some(part) = self.mcp_servers.as_ref().and_then(McpServers::on_retry_row) {
            self.load_part(part);
        }
    }

    /// Something happened that may let a failed part be read: the daemon pushed a change or the
    /// connection came back. A part the change feed is about to read itself is left to it.
    pub(super) fn reread_failed_settings(&mut self, feed_reads: impl Fn(&str) -> bool) {
        let Some(screen) = self.mcp_servers.as_mut() else { return };
        let due: Vec<Part> = Part::ALL.into_iter().filter(|&part| {
            let fed = screen.loaded(part) && feed_reads(part.key());
            let read = screen.part_read(part);
            read.error.is_some() && !read.reading && !fed
        }).collect();
        for part in due {
            self.load_part(part);
        }
    }

    pub(super) fn accounts_loaded(&mut self, view: &View) {
        let Some(screen) = self.mcp_servers.as_mut() else { return };
        let selected = screen.moved_to();
        if let Some(order) = &mut screen.order {
            if order.epoch != view.data_epoch { order.command = None; }
            if order.epoch != view.data_epoch || (order.command.is_none() && view.account_configuration.as_ref().map(|configuration| &configuration.version) != Some(&order.version)) { order.conflict = true; }
        }
        if let Some(open) = &screen.account_detail {
            let key = open.account.as_ref().map(|account| &account.key);
            screen.account_detail = sections(Some(view)).into_iter().find_map(|entry| match entry {
                Entry::Row(row) if row.account.as_ref().map(|account| &account.key) == key => Some(account_detail(row)), _ => None,
            });
        }
        screen.accounts = Some(view.clone());
        screen.accounts_read.set(Part::Accounts, false, None);
        screen.select_again(selected.filter(|_| screen.order.is_none() && screen.account_detail.is_none()));
        self.sync_open_views();
    }

    pub(super) fn general_loaded(&mut self, view: &View) {
        let Some(screen) = self.mcp_servers.as_mut() else { return };
        let selected = screen.moved_to();
        screen.general = Some(view.clone());
        screen.general_read.set(Part::General, false, None);
        let rows: Vec<&Row> = view.sections.iter().flat_map(|section| &section.items)
            .filter_map(|item| match item {
                Item::Row(row) => Some(row),
                _ => None,
            }).collect();
        screen.chosen.retain(|_, chosen| !chosen.applied
            && rows.iter().any(|row| row.id == chosen.row && row.subtitle == chosen.before));
        screen.select_again(selected);
        self.sync_open_views();
    }

    /// The Mac answered a pick on a General row: refused, the row says again how it is; done, the
    /// row is asked again.
    pub(super) fn setting_answered(&mut self, action_id: &str, applied: bool) {
        let Some(screen) = self.mcp_servers.as_mut() else { return };
        if let Some(pressed) = screen.pressed.get_mut(action_id) {
            pressed.applied = true;
            if !applied {
                screen.pressed.remove(action_id);
            }
            return self.load_screen(PROGRAMS);
        }
        if !applied {
            screen.chosen.remove(action_id);
            return;
        }
        let Some(chosen) = screen.chosen.get_mut(action_id) else { return };
        chosen.applied = true;
        self.load_part(Part::General);
    }

    /// Back: from the MCP servers' screen to Settings, and from Settings out.
    pub(super) fn restore_settings_after_view(&mut self) {
        if !self.settings_after_view.as_ref().is_some_and(|(_, depth)| self.view_navigation.len() <= *depth) { return; }
        self.mcp_servers = self.settings_after_view.take().map(|(settings, _)| settings);
        self.load_screen(VIEW);
        if self.mcp_servers.as_ref().is_some_and(|screen| screen.detail == Some(Detail::Models)) {
            self.load_screen(MODELS);
        }
        if self.mcp_servers.as_ref().is_some_and(|screen| screen.detail == Some(Detail::Programs)) {
            self.load_screen(PROGRAMS);
        }
        self.load_part(Part::General);
        self.load_part(Part::Accounts);
    }

    pub(super) fn close_mcp_servers(&mut self) {
        match self.mcp_servers.as_mut() {
            Some(screen) if screen.order.as_ref().is_some_and(|order| order.command.is_some()) => {},
            Some(screen) if screen.order.is_some() => { screen.order = None; screen.sel = 0; },
            Some(screen) if screen.account_detail.is_some() => { screen.account_detail = None; screen.sel = 0; },
            Some(screen) if screen.detail.is_some() => screen.show_detail(None),
            _ => {
                self.mcp_servers = None;
                self.sync_open_views();
            }
        }
    }

    pub(super) fn open_account_detail(&mut self) {
        let Some(screen) = &mut self.mcp_servers else { return };
        if let Some(row) = screen.selected().filter(|row| row.account.is_some()).cloned() { screen.account_detail = Some(account_detail(&row)); screen.sel = 0; screen.scroll = 0; }
    }

    pub(super) fn begin_account_order(&mut self) {
        let Some(screen) = &mut self.mcp_servers else { return };
        if screen.order.as_ref().is_some_and(|order| order.command.is_some()) { return; }
        let Some(view) = &screen.accounts else { return };
        let Some(configuration) = &view.account_configuration else { return };
        let Some(action) = view.sections.iter().flat_map(|section| &section.actions).find(|action| action.enabled && action.id.starts_with("account_order:")).cloned() else { return };
        let rows: Vec<Row> = sections(Some(view)).into_iter().filter_map(|entry| match entry { Entry::Row(row) if row.account.is_some() => Some(row.clone()), _ => None }).collect();
        let initial = rows.iter().filter_map(|row| row.account.as_ref().map(|account| account.key.clone())).collect();
        screen.order = Some(AccountOrderDraft { rows, initial, version: configuration.version.clone(), epoch: view.data_epoch.clone(), action, conflict: false, command: None });
        screen.sel = 0; screen.scroll = 0; screen.account_detail = None;
    }

    pub(super) fn move_account_order(&mut self, down: bool) {
        let Some(screen) = &mut self.mcp_servers else { return };
        let target = if down { screen.sel.saturating_add(1) } else { screen.sel.saturating_sub(1) };
        if let Some(order) = &mut screen.order && let Some(selected) = order.move_to(screen.sel, target) { screen.sel = selected; }
    }

    pub(super) fn account_order_position(&mut self) {
        if self.mcp_servers.as_ref().and_then(|screen| screen.order.as_ref()).is_some_and(|order| order.command.is_none() && !order.conflict) { self.compose(super::Target::AccountPosition, ""); }
    }

    pub(super) fn account_order_positioned(&mut self, text: &str) {
        let Some(screen) = &mut self.mcp_servers else { return };
        if let Ok(position) = text.trim().parse::<usize>() && let Some(order) = &mut screen.order && position > 0 && let Some(selected) = order.move_to(screen.sel, position - 1) { screen.sel = selected; return; }
        self.fail(tr!("Enter a position within the account list.", "Introduce una posición dentro de la lista de cuentas."));
    }

    pub(super) fn save_account_order(&mut self) {
        let Some(screen) = &mut self.mcp_servers else { return };
        let Some(order) = &mut screen.order else { return };
        if order.conflict || order.command.is_some() || order.keys() == order.initial { return; }
        let request = Client::action_body(&order.epoch, &order.action.id, None, json!({"fields": {"order": order.keys(), "expected_config_version": order.version}}));
        order.command = request["command_id"].as_str().map(str::to_owned);
        self.submit_view_request(request, None);
    }

    pub(super) fn account_order_answered(&mut self, command: &str, applied: bool) {
        let Some(screen) = &mut self.mcp_servers else { return };
        if !screen.order.as_ref().is_some_and(|order| order.command.as_deref() == Some(command)) { return; }
        if applied { screen.order = None; screen.sel = 0; self.load_part(Part::Accounts); }
        else if let Some(order) = &mut screen.order { order.command = None; order.conflict = true; }
    }

    pub(super) fn open_settings_detail(&mut self) {
        if let Some(screen) = self.mcp_servers.as_mut() && let Some(detail) = screen.opens() {
            screen.show_detail(Some(detail));
            match detail {
                Detail::Models => self.load_screen(MODELS),
                Detail::Programs => self.load_screen(PROGRAMS),
                Detail::Servers => {}
            }
        }
    }

    fn load_screen(&mut self, key: &'static str) {
        self.spawn(move |tx, target| {
            let result = Client::for_target(target, Duration::from_secs(25))
                .views(key, None)
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::ViewCard { key: key.into(), result });
        });
    }

    pub(super) fn models_loaded(&mut self, result: Result<&View, &str>) {
        let Some(screen) = self.mcp_servers.as_mut() else { return };
        match result {
            Ok(view) => {
                screen.models = Some(view.clone());
                screen.failed = None;
                screen.clamp();
                self.sync_open_views();
            }
            Err(error) if screen.models.is_none() && screen.detail == Some(Detail::Models) => screen.failed = Some(error.to_owned()),
            Err(_) => {}
        }
    }

    pub(super) fn refresh_programs_line(&mut self) {
        let line = self.view_status.as_ref().and_then(|status| status.programs.as_ref()).map(|notice| notice.text.clone());
        if let Some(screen) = self.mcp_servers.as_mut() {
            screen.set_programs_line(line);
        }
    }

    pub(super) fn programs_loaded(&mut self, result: Result<&View, &str>) {
        let Some(screen) = self.mcp_servers.as_mut() else { return };
        match result {
            Ok(view) => {
                let selected = screen.moved_to();
                screen.programs = Some(view.clone());
                screen.pressed.retain(|_, pressed| !pressed.applied);
                screen.failed = None;
                screen.select_again(selected);
                self.sync_open_views();
            }
            Err(error) if screen.programs.is_none() && screen.detail == Some(Detail::Programs) => screen.failed = Some(error.to_owned()),
            Err(_) => {}
        }
    }

    pub(super) fn mcp_servers_loaded(&mut self, result: Result<&View, &str>) {
        let Some(screen) = self.mcp_servers.as_mut() else { return };
        match result {
            Ok(view) => {
                screen.view = Some(view.clone());
                screen.servers = Some(McpServers::servers_row(Some(view)));
                screen.failed = None;
                screen.clamp();
                self.sync_open_views();
            }
            Err(error) if screen.view.is_none() => screen.failed = Some(error.to_owned()),
            Err(_) => {}
        }
    }

    /// The selected row's button `index`, from 0: its menu of options first when it has one, and
    /// through the view's confirmation when it asks for one.
    pub(super) fn mcp_server_action(&mut self, index: usize) -> Flow {
        let Some(screen) = self.mcp_servers.as_ref() else { return Flow::Go };
        let Some(epoch) = screen.epoch() else { return Flow::Go };
        let Some((row, action)) = screen.selected().and_then(|row| Some((row.id.clone(), (*actions(&screen.shown(row)).get(index)?).clone()))) else {
            return Flow::Go;
        };
        let label = button_label(screen.selected().expect("selected above"), &action).to_owned();
        let (sending, flashed) = (self.optimistic.unconfirmed_count(), self.flash.as_ref().map(|flash| flash.at));
        if let Some(screen) = self.mcp_servers.as_mut() {
            screen.press(&row, &action);
        }
        // A program's row already says what became of the press.
        let told_in_row = action.id.as_deref().is_some_and(|id| id.starts_with("program"));
        let flow = self.press_card_action(action, None, &Key(row), epoch);
        if !told_in_row && self.optimistic.unconfirmed_count() > sending && self.flash.as_ref().map(|flash| flash.at) == flashed {
            self.pending(format!("{label}…"));
        }
        flow
    }
}

fn account_detail(source: &Row) -> Row {
    let mut row = source.clone();
    let Some(account) = &source.account else { return row };
    let provider = alondra_view_model::accounts::provider_name(account.key.provider);
    let mut lines = vec![format!("{} · {} · {}", provider, account.key.account, account.availability.text), account.freshness.text.clone()];
    if let Some(email) = &account.email { lines.push(email.clone()); }
    if let Some(plan) = &account.plan { lines.push(plan.clone()); }
    if let Some(source) = &account.quota_source { lines.push(source.clone()); }
    let count = account.active_nodes;
    lines.push(trf!("{count} active nodes", "{count} nodos activos"));
    if account.windows.is_empty() { lines.push(tr!("Usage not reported", "Uso no comunicado").into()); }
    for window in &account.windows {
        let used = window.used_percent; let label = &window.label; let measured = account_time(window.measured_at);
        lines.push(trf!("{label}: {used}% used · reported {measured}", "{label}: {used}% usado · comunicado {measured}"));
        if let Some(reset) = window.resets_at { let reset = account_time(reset); lines.push(trf!("Resets {reset}", "Se restablece {reset}")); }
        if window.stale { lines.push(tr!("Waiting for a new reading", "Esperando una lectura nueva").into()); }
    }
    if let Some(catalog) = &account.model_catalog {
        lines.push(tr!("Available models", "Modelos disponibles").into());
        for model in &catalog.models {
            lines.push(format!("{} · {}", model.display_name, model.model));
            if !model.reasoning_efforts.is_empty() { let efforts = model.reasoning_efforts.join(", "); lines.push(trf!("Reasoning effort: {efforts}", "Esfuerzo de razonamiento: {efforts}")); }
            if let Some(context) = model.context_window { lines.push(trf!("Context: {context} tokens", "Contexto: {context} tokens")); }
        }
    }
    for action in source.actions.iter().filter(|action| !action.enabled) { if let Some(reason) = &action.disabled_reason { lines.push(format!("{}: {reason}", action.label)); } }
    row.subtitle = Some(lines.join("\n")); row
}

fn account_time(time: alondra_core::Millis) -> String {
    super::view_render::date_time_at_offset(time, 0).map(|(date, clock)| format!("{date} {clock} UTC")).unwrap_or_else(|| tr!("Unknown", "Desconocido").into())
}
