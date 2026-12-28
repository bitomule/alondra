// implements: settings-screen
use crate::{Client, Item, Lang, LiveSnapshot, Notice, RenderContext, Row, Tone, Transport, View};
use alondra_core::program_updates::Program;
use alondra_domain_model::{DomainState, ReadSnapshot};
use alondra_view_model::programs::{ProgramAction, ProgramRow, ProgramsSnapshot};
use std::sync::Arc;

fn screen(live: LiveSnapshot, client: Client, lang: Lang) -> View {
    let read = ReadSnapshot::build(Arc::new(DomainState::new("epoch")));
    crate::build("programs", RenderContext {
        domain: read.state(), index: read.index(), live: &live, client, lang, transport: Transport::Loopback, cursor: "", rendered_at: "",
    }).unwrap()
}

fn rows(view: &View) -> Vec<&Row> {
    view.sections.iter().flat_map(|section| &section.items).filter_map(|item| if let Item::Row(row) = item { Some(row) } else { None }).collect()
}

fn codex(text: &str, action: Option<ProgramAction>) -> ProgramRow {
    ProgramRow { program: Program::Codex, text: text.into(), notes: vec!["The last check failed: there is no network".into()], action, versions: None, finished_minutes_ago: None }
}

#[test]
fn a_row_has_the_button_of_its_state_and_its_notes_below_it() {
    for (action, button) in [(Some(ProgramAction::Update), Some("Update")), (Some(ProgramAction::Cancel), Some("Cancel")), (Some(ProgramAction::Retry), Some("Retry")), (None, None)] {
        let programs = ProgramsSnapshot { programs: vec![codex("0.163.0", action)], ..Default::default() };
        let view = screen(LiveSnapshot { programs: Some(programs), ..Default::default() }, Client::Ios, Lang::En);
        let row = rows(&view)[0];
        assert_eq!((row.id.as_str(), row.title.as_str()), ("codex", "Codex"));
        assert_eq!(row.actions.first().map(|action| action.label.as_str()), button);
        assert!(matches!(&view.sections[0].items[1], Item::Notice(Notice { tone: Tone::Warning, .. })));
    }
}

#[test]
fn the_row_says_when_an_update_ended() {
    for (minutes, lang, said) in [(0, Lang::En, "just now"), (0, Lang::Es, "ahora mismo"), (12, Lang::En, "12 min ago")] {
        let row = ProgramRow { finished_minutes_ago: Some(minutes), ..codex("Updated from 0.163.0 to 0.180.0", None) };
        let programs = ProgramsSnapshot { programs: vec![row], ..Default::default() };
        let view = screen(LiveSnapshot { programs: Some(programs), ..Default::default() }, Client::Ios, lang);
        assert_eq!(rows(&view)[0].badges[0].text, said);
    }
}

#[test]
fn check_now_cannot_be_pressed_while_a_check_runs() {
    for checking in [false, true] {
        let programs = ProgramsSnapshot { checking, ..Default::default() };
        let view = screen(LiveSnapshot { programs: Some(programs), ..Default::default() }, Client::Tui, Lang::En);
        let check = rows(&view).into_iter().find(|row| row.id == "check").unwrap();
        assert_eq!(check.actions[0].enabled, !checking);
    }
}

#[test]
fn the_quiet_line_is_in_the_status_of_every_view() {
    let line = Notice { text: "Codex 0.180.0 available".into(), tone: Tone::Info, action: None };
    let view = screen(LiveSnapshot { programs_line: Some(line.clone()), ..Default::default() }, Client::Mac, Lang::En);
    assert_eq!(view.status.programs, Some(line));
}
