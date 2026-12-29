//! "Programs" of Settings: each installed program with its version and its button, the switch of
//! the automatic mode and "Check now".
// implements: settings-screen
use super::{
    Item, Label, Notice, RenderContext, Style, Tone, View,
    action_id::Verb,
    common,
    text::t,
};
use alondra_core::program_updates as updates;
use alondra_view_model::programs::{PROGRAMS_KEY, ProgramAction, ProgramRow, ProgramsSnapshot};

pub const KEY: &str = PROGRAMS_KEY;

fn plain_row(id: &str, title: String, subtitle: Option<String>) -> super::Row {
    let mut row = common::row(id, KEY, super::Icon::Machine, title, subtitle);
    row.link = None;
    row
}

fn list(mut section: super::Section) -> super::Section {
    section.style = Some(super::SectionStyle::List);
    section
}

fn notice(text: String, tone: Tone) -> Item {
    Item::Notice(Notice { text, tone, action: None })
}

fn program_items(context: &RenderContext<'_>, shown: &ProgramRow) -> Vec<Item> {
    let lang = context.lang;
    let id = shown.program.id();
    let mut row = plain_row(id, shown.program.name().into(), Some(shown.text.clone()));
    if let Some(action) = shown.action {
        let (verb, label, style) = match action {
            ProgramAction::Update => (Verb::ProgramUpdate, updates::update_button(lang), Style::Primary),
            ProgramAction::Retry => (Verb::ProgramUpdate, updates::retry_button(lang), Style::Primary),
            ProgramAction::Cancel => (Verb::ProgramCancel, updates::cancel_button(lang), Style::Secondary),
        };
        row.actions.extend(common::action(verb, id, context.domain.revision, label, style));
    }
    let ended = shown.finished_minutes_ago.map(|minutes| match minutes {
        ..1 => t!(lang, "just now", "ahora mismo").into(),
        _ => super::model_prices::ago(minutes, lang),
    });
    let aside: Vec<String> = shown.versions.iter().cloned().chain(ended).collect();
    if !aside.is_empty() {
        row.badges.push(Label { text: aside.join(" · "), tone: Tone::Neutral, elapsed: None });
    }
    let mut items = vec![Item::Row(row)];
    items.extend(shown.notes.iter().map(|note| notice(note.clone(), Tone::Warning)));
    items
}

fn automatic_section(context: &RenderContext<'_>, programs: &ProgramsSnapshot) -> super::Section {
    let lang = context.lang;
    let on = programs.automatic;
    let mut switch = plain_row("automatic", updates::automatic_switch(lang).into(), None);
    switch.badges.push(Label {
        text: if on { t!(lang, "On", "Activado") } else { t!(lang, "Off", "Desactivado") }.into(),
        tone: if on { Tone::Success } else { Tone::Neutral },
        elapsed: None,
    });
    let label = if on { t!(lang, "Turn off", "Desactivar") } else { t!(lang, "Turn on", "Activar") };
    if let Some(mut action) = common::action(Verb::ProgramsAutomatic, "view", context.domain.revision, label, Style::Secondary) {
        action.option_id = Some(if on { "off" } else { "on" }.into());
        switch.actions.push(action);
    }
    list(common::section("automatic", None, vec![Item::Row(switch), notice(updates::automatic_footer(lang).into(), Tone::Neutral)]))
}

fn check_section(context: &RenderContext<'_>, programs: &ProgramsSnapshot) -> super::Section {
    let lang = context.lang;
    let checked = match programs.checked_minutes_ago {
        Some(minutes) => updates::checked_ago(minutes, lang),
        None => t!(lang, "Not checked yet", "Sin comprobar todavía").into(),
    };
    let mut row = plain_row("check", t!(lang, "Last check", "Última comprobación").into(), Some(checked));
    let label = if programs.checking { t!(lang, "Checking…", "Comprobando…") } else { updates::check_now_button(lang) };
    if let Some(mut action) = common::action(Verb::ProgramsCheck, "view", context.domain.revision, label, Style::Secondary) {
        action.enabled = !programs.checking;
        row.actions.push(action);
    }
    list(common::section("check", None, vec![Item::Row(row)]))
}

pub(super) fn build(context: &RenderContext<'_>) -> View {
    let lang = context.lang;
    let mut view = common::view(KEY, KEY, Some(t!(lang, "Programs", "Programas").into()), context, vec![]);
    let Some(programs) = context.live.programs.as_ref() else { return view };
    let mut rows: Vec<Item> = programs.programs.iter().flat_map(|row| program_items(context, row)).collect();
    if rows.is_empty() {
        rows.push(notice(t!(lang, "This Mac has no Claude Code, Codex or Antigravity", "Este Mac no tiene Claude Code, Codex ni Antigravity").into(), Tone::Neutral));
    }
    view.sections.push(list(common::section("programs", None, rows)));
    view.sections.push(automatic_section(context, programs));
    view.sections.push(check_section(context, programs));
    view.summary = context.live.programs_line.as_ref().map(|line| line.text.clone());
    view
}

#[cfg(test)]
#[path = "programs_tests.rs"]
mod tests;
