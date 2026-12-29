use std::path::PathBuf;

use super::*;
use crate::accounts::Provider;
use crate::model_catalog::{BrokenVersion, CatalogModel};
use crate::text::Lang;

const HOUR: Millis = 3_600_000;

fn catalog(needing: &[(&str, &str)], broken: &[(&str, &str)]) -> Catalog {
    Catalog {
        revision: 1,
        models: needing.iter().map(|(name, requires)| CatalogModel {
            provider: Provider::Codex, model: name.to_lowercase().replace(' ', "-"), name: Some((*name).into()),
            price: None, requires: Some((*requires).into()),
        }).collect(),
        broken: broken.iter().map(|(version, reason)| BrokenVersion {
            program: "codex".into(), version: (*version).into(), reason: (*reason).into(),
        }).collect(),
    }
}

fn empty() -> Catalog {
    catalog(&[], &[])
}

fn cask(name: &str) -> Install {
    Install::Cask { name: name.into(), brew: PathBuf::from("/opt/homebrew/bin/brew") }
}

fn knows(version: &str, at: Millis) -> Record {
    let mut record = Record::default();
    record.checked(Program::Codex, Ok(version.into()), at);
    record
}

fn codex_row(record: &Record, installed: &str, catalog: &Catalog, lang: Lang) -> Row {
    row(record, Program::Codex, installed, true, record.next(Program::Codex, 0, false), catalog, lang)
}

// spec: program-updates/installing/updating-only-while-it-runs [unit]
#[test]
fn an_accepted_update_is_preparing_until_the_updater_has_started() {
    let mut record = knows("0.180.0", 0);
    record.press(Program::Codex, "0.163.0", &empty(), true, 0);
    record.begin(Program::Codex, "0.163.0", &empty(), 0);
    let shown = codex_row(&record, "0.163.0", &empty(), Lang::En);
    assert_eq!((shown.text.as_str(), shown.action), ("Preparing the update…", Some(Action::Cancel)));
    record.launch(Program::Codex);
    let shown = codex_row(&record, "0.163.0", &empty(), Lang::En);
    assert_eq!((shown.text.as_str(), shown.action), ("Preparing the update…", None));
    record.updater_started(Program::Codex, 41, Some(7));
    let shown = codex_row(&record, "0.163.0", &empty(), Lang::En);
    assert_eq!((shown.text.as_str(), shown.action), ("Updating…", None));
}

// spec: program-updates/versions/offered-only-when-newer [unit]
#[test]
fn only_a_newer_release_is_offered() {
    for (installed, newest, offered) in [
        ("0.163.0", "0.180.0", Some("0.180.0")),
        ("0.180.0", "0.180.0", None),
        ("0.181.0", "0.180.0", None),
        ("0.99.0", "0.100.0", Some("0.100.0")),
        ("0.180.0", "0.181.0-alpha.18", None),
    ] {
        let expected = offered.map_or(Offer::UpToDate, |version| Offer::Available { version: version.into(), models: Vec::new() });
        assert_eq!(offer(Program::Codex, installed, Some(newest), &empty()), expected, "{installed} then {newest}");
    }
    assert!(newer_release("0.181.0", "0.181.0-alpha.18"));
}

// spec: program-updates/versions/homebrew-build-number [unit]
#[test]
fn the_build_number_homebrew_adds_is_not_part_of_the_version() {
    let request = request(Program::Antigravity, &cask("antigravity-cli"), Channel::Latest, Arch::AppleSilicon).unwrap();
    let newest = request.newest(br#"{"version":"1.6.4,4620199824064512"}"#).unwrap();
    assert_eq!(newest, "1.6.4");
    assert_eq!(offer(Program::Antigravity, "1.6.4", Some(&newest), &empty()), Offer::UpToDate);
}

// spec: program-updates/versions/names-the-models-it-brings [unit]
#[test]
fn the_notice_names_the_models_the_new_version_brings() {
    let catalog = catalog(&[("GPT-9 Nova", "0.170.0"), ("GPT-9 Mini", "0.180.0"), ("GPT-6.1 Sol", "0.160.0")], &[]);
    let Offer::Available { models, .. } = offer(Program::Codex, "0.163.0", Some("0.180.0"), &catalog) else { panic!("offered") };
    assert_eq!(models, ["GPT-9 Nova", "GPT-9 Mini"]);
    let row = codex_row(&knows("0.180.0", 0), "0.163.0", &catalog, Lang::Es);
    assert_eq!(row.text, "0.163.0 · 0.180.0 disponible, con GPT-9 Nova y GPT-9 Mini");
}

// spec: program-updates/versions/failing-version-is-not-offered [unit]
#[test]
fn a_version_marked_as_failing_is_not_offered_and_the_row_says_why() {
    let catalog = catalog(&[], &[("0.181.0", "it cannot resume a session")]);
    let mut record = knows("0.181.0", 0);
    for (lang, said) in [
        (Lang::En, "0.181.0 is not offered: it cannot resume a session"),
        (Lang::Es, "La 0.181.0 no se ofrece: it cannot resume a session"),
    ] {
        let row = codex_row(&record, "0.180.0", &catalog, lang);
        assert_eq!((row.text.as_str(), row.action), (said, None));
    }
    assert_eq!(record.press(Program::Codex, "0.180.0", &catalog, true, 1), Pressed::NothingToInstall);
    record.checked(Program::Codex, Ok("0.181.1".into()), HOUR);
    assert_eq!(codex_row(&record, "0.180.0", &catalog, Lang::En).action, Some(Action::Update));
}

#[test]
fn each_install_is_asked_where_it_gets_its_versions() {
    let antigravity = "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests";
    for (program, install, channel, address) in [
        (Program::ClaudeCode, Install::Own, Channel::Latest, "https://downloads.claude.ai/claude-code-releases/latest".to_owned()),
        (Program::ClaudeCode, Install::Own, Channel::Stable, "https://downloads.claude.ai/claude-code-releases/stable".into()),
        (Program::ClaudeCode, Install::Npm, Channel::Latest, "https://registry.npmjs.org/-/package/@anthropic-ai/claude-code/dist-tags".into()),
        (Program::ClaudeCode, cask("claude-code"), Channel::Stable, "https://formulae.brew.sh/api/cask/claude-code.json".into()),
        (Program::ClaudeCode, cask("claude-code@latest"), Channel::Latest, "https://formulae.brew.sh/api/cask/claude-code@latest.json".into()),
        (Program::Codex, Install::Own, Channel::Latest, "https://releases.openai.com/codex/channels/latest".into()),
        (Program::Codex, Install::Npm, Channel::Latest, "https://registry.npmjs.org/-/package/@openai/codex/dist-tags".into()),
        (Program::Codex, cask("codex"), Channel::Latest, "https://formulae.brew.sh/api/cask/codex.json".into()),
        (Program::Antigravity, Install::Own, Channel::Latest, format!("{antigravity}/darwin_arm64.json")),
        (Program::Antigravity, cask("antigravity-cli"), Channel::Latest, "https://formulae.brew.sh/api/cask/antigravity-cli.json".into()),
    ] {
        assert_eq!(request(program, &install, channel, Arch::AppleSilicon).map(|request| request.url), Some(address));
    }
    assert_eq!(request(Program::Codex, &Install::Unknown, Channel::Latest, Arch::AppleSilicon), None);
}

#[test]
fn each_source_is_read_in_its_own_shape() {
    let newest = |program, install: &Install, channel, body: &[u8]| {
        request(program, install, channel, Arch::AppleSilicon).unwrap().newest(body)
    };
    assert_eq!(newest(Program::ClaudeCode, &Install::Own, Channel::Latest, b"2.1.358\n"), Ok("2.1.358".into()));
    let tags = br#"{"stable":"2.1.352","latest":"2.1.358"}"#;
    assert_eq!(newest(Program::ClaudeCode, &Install::Npm, Channel::Stable, tags), Ok("2.1.352".into()));
    assert_eq!(newest(Program::ClaudeCode, &Install::Npm, Channel::Latest, tags), Ok("2.1.358".into()));
    assert_eq!(newest(Program::Codex, &Install::Own, Channel::Latest, br#"{"assets":[],"tag_name":"rust-v0.180.0"}"#), Ok("0.180.0".into()));
    assert_eq!(newest(Program::Antigravity, &Install::Own, Channel::Latest, br#"{"version":"1.6.4"}"#), Ok("1.6.4".into()));
    for empty in [&b""[..], b"<html>", b"{}", br#"{"version":"soon"}"#] {
        assert_eq!(newest(Program::Codex, &cask("codex"), Channel::Latest, empty), Err(CheckError::NoVersion));
    }
    let large = vec![b' '; MAX_ANSWER_BYTES + 1];
    assert_eq!(newest(Program::Codex, &Install::Own, Channel::Latest, &large), Err(CheckError::TooLarge));
    assert_eq!(installed_version("codex-cli 0.180.0\n").as_deref(), Some("0.180.0"));
    assert_eq!(installed_version("2.1.354 (Claude Code)\n").as_deref(), Some("2.1.354"));
    assert_eq!(installed_version("command not found"), None);
}

#[test]
fn a_failed_check_keeps_the_last_version_known_and_says_why() {
    let mut record = knows("0.180.0", 0);
    record.checked(Program::Codex, Err(CheckError::Server(500)), 24 * HOUR);
    let row = codex_row(&record, "0.163.0", &empty(), Lang::En);
    assert_eq!(row.text, "0.163.0 · 0.180.0 available");
    assert_eq!(row.notes, ["The last check failed: the server answered 500"]);
    let mut unknown = Record::default();
    unknown.checked(Program::Codex, Err(CheckError::NoNetwork), 0);
    let row = codex_row(&unknown, "0.163.0", &empty(), Lang::En);
    assert_eq!((row.text.as_str(), row.action), ("Can't tell the newest version", None));
}

#[test]
fn a_replacing_update_holds_turns_until_it_ends_and_is_never_queued_twice() {
    let mut record = knows("0.180.0", 0);
    assert_eq!(record.press(Program::Codex, "0.163.0", &empty(), true, 1), Pressed::Queued);
    assert_eq!(record.press(Program::Codex, "0.163.0", &empty(), true, 2), Pressed::AlreadyUnderWay);
    assert!(record.holds_turns(Program::Codex));
    assert_eq!(record.next(Program::Codex, 2, false), Next::Turns(2));
    let row = row(&record, Program::Codex, "0.163.0", true, Next::Turns(2), &empty(), Lang::Es);
    assert_eq!((row.text.as_str(), row.action), ("Se actualiza cuando acaben 2 turnos", Some(Action::Cancel)));
    assert_eq!(record.next(Program::Codex, 0, false), Next::Start);
    assert_eq!(record.begin(Program::Codex, "0.163.0", &empty(), 3), Begin::Start);
    assert!(record.launch(Program::Codex));
    assert!(!record.launch(Program::Codex), "a second watcher of the same update runs nothing");
    assert!(!record.cancel(Program::Codex), "once it has begun there is no Cancel");
    assert_eq!(record.begin(Program::Codex, "0.163.0", &empty(), 4), Begin::NotNow);
    let ended = record.finished(Program::Codex, &Ran::Succeeded, Some("0.180.1"), 5).unwrap();
    assert_eq!(ended, Outcome::Updated { from: "0.163.0".into(), to: "0.180.1".into() });
    assert!(!record.holds_turns(Program::Codex));
    assert_eq!(codex_row(&record, "0.180.1", &empty(), Lang::En).text, "Updated from 0.163.0 to 0.180.1");
}

#[test]
fn an_update_that_waits_can_be_cancelled_and_a_beside_one_holds_nothing() {
    let mut record = knows("0.180.0", 0);
    record.press(Program::Codex, "0.163.0", &empty(), true, 1);
    assert!(record.cancel(Program::Codex));
    assert!(!record.holds_turns(Program::Codex));
    record.press(Program::Codex, "0.163.0", &empty(), false, 2);
    assert!(!record.holds_turns(Program::Codex));
    assert_eq!(record.next(Program::Codex, 3, true), Next::Start);
}

#[test]
fn one_update_runs_at_a_time_and_the_one_behind_holds_nothing() {
    let mut record = knows("0.180.0", 0);
    record.checked(Program::Antigravity, Ok("1.6.4".into()), 0);
    record.press(Program::Antigravity, "1.6.0", &empty(), true, 1);
    record.press(Program::Codex, "0.163.0", &empty(), true, 2);
    assert_eq!(record.begin(Program::Antigravity, "1.6.0", &empty(), 3), Begin::Start);
    assert_eq!(record.next(Program::Codex, 0, false), Next::AfterProgram(Program::Antigravity));
    assert_eq!(record.begin(Program::Codex, "0.163.0", &empty(), 4), Begin::NotNow);
    assert!(record.holds_turns(Program::Antigravity) && !record.holds_turns(Program::Codex));
    record.finished(Program::Antigravity, &Ran::Succeeded, Some("1.6.4"), 5);
    assert_eq!(record.next(Program::Codex, 0, false), Next::Start);
}

#[test]
fn a_failed_update_says_why_and_offers_retry() {
    for (ran, installed, said) in [
        (Ran::Failed("==> Upgrading\nNo space\n\n".into()), Some("0.163.0"), "0.163.0 · Not updated: No space"),
        (Ran::Succeeded, Some("0.163.0"), "0.163.0 · Not updated: it is still 0.163.0"),
        (Ran::Succeeded, None, "Codex does not answer after the update"),
        (Ran::TimedOut, Some("0.163.0"), "0.163.0 · Not updated: it did not finish within 20 minutes"),
    ] {
        let mut record = knows("0.180.0", 0);
        record.press(Program::Codex, "0.163.0", &empty(), true, 1);
        record.begin(Program::Codex, "0.163.0", &empty(), 2);
        record.finished(Program::Codex, &ran, installed, 3);
        let row = codex_row(&record, "0.163.0", &empty(), Lang::En);
        assert_eq!((row.text.as_str(), row.action), (said, Some(Action::Retry)));
        assert!(!record.holds_turns(Program::Codex));
    }
}

#[test]
fn what_was_offered_is_checked_again_before_it_runs() {
    let marked = catalog(&[], &[("0.181.0", "it cannot resume a session")]);
    let mut record = knows("0.180.0", 0);
    record.press(Program::Codex, "0.163.0", &marked, true, 1);
    record.checked(Program::Codex, Ok("0.181.0".into()), 2);
    assert_eq!(record.begin(Program::Codex, "0.163.0", &marked, 3), Begin::Dropped);
    assert!(!record.holds_turns(Program::Codex));
    assert_eq!(codex_row(&record, "0.163.0", &marked, Lang::En).text, "0.181.0 is not offered: it cannot resume a session");
}

#[test]
fn a_window_of_the_users_own_stops_the_update_and_an_automatic_one_says_nothing() {
    let mut record = knows("0.180.0", 0);
    record.press(Program::Codex, "0.163.0", &empty(), true, 1);
    assert_eq!(record.next(Program::Codex, 1, true), Next::AnotherWindow);
    record.another_window(Program::Codex, 2);
    assert!(!record.holds_turns(Program::Codex));
    assert_eq!(codex_row(&record, "0.163.0", &empty(), Lang::En).text,
        "Another window is using Codex. Close it and press Retry");
    record.set_auto(true);
    record.press(Program::Codex, "0.163.0", &empty(), true, 3);
    record.cancel(Program::Codex);
    assert!(record.start_due(Program::Codex, "0.163.0", &empty(), true, 24 * HOUR));
    record.another_window(Program::Codex, 24 * HOUR);
    assert_eq!(record.program(Program::Codex).unwrap().last, None);
    assert!(record.start_due(Program::Codex, "0.163.0", &empty(), true, 25 * HOUR));
}

#[test]
fn the_automatic_mode_waits_a_day_and_tries_a_version_once() {
    let mut record = knows("0.180.0", 10 * HOUR);
    assert!(!record.start_due(Program::Codex, "0.163.0", &empty(), true, 100 * HOUR), "off until turned on");
    record.set_auto(true);
    assert!(!record.start_due(Program::Codex, "0.163.0", &empty(), true, 34 * HOUR - 1));
    record.checked(Program::Codex, Ok("0.180.0".into()), 20 * HOUR);
    assert!(record.start_due(Program::Codex, "0.163.0", &empty(), true, 34 * HOUR));
    assert!(!record.holds_turns(Program::Codex), "it holds nobody while it waits");
    assert_eq!(record.begin(Program::Codex, "0.163.0", &empty(), 34 * HOUR), Begin::Start);
    assert!(record.holds_turns(Program::Codex));
    record.finished(Program::Codex, &Ran::Failed("No space".into()), Some("0.163.0"), 35 * HOUR);
    assert!(!record.start_due(Program::Codex, "0.163.0", &empty(), true, 200 * HOUR));
    record.checked(Program::Codex, Ok("0.181.0".into()), 200 * HOUR);
    assert_eq!(codex_row(&record, "0.163.0", &empty(), Lang::En).text, "0.163.0 · 0.181.0 available");
    assert!(!record.start_due(Program::Codex, "0.163.0", &empty(), true, 223 * HOUR));
    assert!(record.start_due(Program::Codex, "0.163.0", &empty(), true, 224 * HOUR));
    record.set_auto(false);
    assert_eq!(record.under_way(Program::Codex), None);
}

#[test]
fn a_required_update_runs_with_no_version_offered() {
    let mut record = Record::default();
    assert_eq!(record.require(Program::ClaudeCode, "2.1.320", false, 1), Pressed::Queued);
    assert_eq!(record.require(Program::ClaudeCode, "2.1.320", false, 2), Pressed::AlreadyUnderWay);
    assert_eq!(record.begin(Program::ClaudeCode, "2.1.320", &empty(), 3), Begin::Start);
}

#[test]
fn a_restart_never_runs_the_updater_again() {
    let mut record = knows("0.180.0", 0);
    record.press(Program::Codex, "0.163.0", &empty(), true, 1);
    assert_eq!(record.after_restart(Program::Codex, |_| None), Restart::StillWaiting);
    record.begin(Program::Codex, "0.163.0", &empty(), 2);
    assert_eq!(record.after_restart(Program::Codex, |_| Some(7)), Restart::AskVersion, "no process was recorded");
    record.updater_started(Program::Codex, 41, Some(7));
    assert_eq!(record.after_restart(Program::Codex, |pid| (pid == 41).then_some(7)), Restart::AwaitUpdater(41));
    assert_eq!(record.after_restart(Program::Codex, |_| Some(8)), Restart::AskVersion, "another process has its number");
    assert_eq!(record.after_restart(Program::Codex, |_| None), Restart::AskVersion);
    let mut cut = record.clone();
    assert_eq!(cut.interrupted(Program::Codex, Some("0.163.0"), 3), Some(Outcome::CutOff));
    assert_eq!(codex_row(&cut, "0.163.0", &empty(), Lang::En).action, Some(Action::Retry));
    assert_eq!(record.interrupted(Program::Codex, Some("0.180.0"), 3),
        Some(Outcome::Updated { from: "0.163.0".into(), to: "0.180.0".into() }));
}

#[test]
fn a_program_updated_by_hand_forgets_how_the_last_update_ended() {
    let mut record = knows("0.180.0", 0);
    record.press(Program::Codex, "0.163.0", &empty(), true, 1);
    record.begin(Program::Codex, "0.163.0", &empty(), 2);
    record.finished(Program::Codex, &Ran::TimedOut, Some("0.163.0"), 3);
    record.seen_installed(Program::Codex, "0.180.0");
    assert_eq!(codex_row(&record, "0.180.0", &empty(), Lang::En).text, "0.180.0 · up to date");
}

#[test]
fn the_record_is_kept_and_one_that_cannot_be_read_holds_nothing() {
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    assert_eq!(Record::load(&home), Record::default());
    let mut record = knows("0.180.0", 7);
    record.set_auto(true);
    record.checked(Program::ClaudeCode, Err(CheckError::Server(503)), 8);
    record.press(Program::Codex, "0.163.0", &empty(), true, 9);
    record.save(&home).unwrap();
    assert_eq!(Record::load(&home), record);
    let written = std::fs::read(home.join(FILE_NAME)).unwrap();
    std::fs::write(home.join(FILE_NAME), &written[..written.len() / 2]).unwrap();
    let cut = Record::load(&home);
    assert!(!cut.auto && !cut.holds_turns(Program::Codex));
    assert!(!home.join(FILE_NAME).exists());
}

#[test]
fn the_quiet_line_and_the_command_say_it_in_both_languages() {
    let codex = (Program::Codex, "0.180.0".to_owned());
    let claude = (Program::ClaudeCode, "2.1.358".to_owned());
    let one = std::slice::from_ref(&codex);
    assert_eq!(quiet_line(one, None, false, Lang::Es).as_deref(), Some("Codex 0.180.0 disponible"));
    assert_eq!(quiet_line(&[codex.clone(), claude], None, false, Lang::En).as_deref(), Some("2 programs can be updated"));
    assert_eq!(quiet_line(one, Some("0.4.0"), true, Lang::Es).as_deref(), Some("↑ 0.4.0 · alondra update"));
    assert_eq!(quiet_line(&[], Some("0.4.0"), false, Lang::En), None);
    let updated = Outcome::Updated { from: "2.1.354".into(), to: "2.1.358".into() };
    assert_eq!(command_line(Program::ClaudeCode, CommandResult::Ended(&updated), Lang::Es),
        "Claude Code: actualizado de la 2.1.354 a la 2.1.358");
    assert_eq!(command_line(Program::Codex, CommandResult::UpToDate { version: "0.180.0" }, Lang::Es), "Codex: la 0.180.0 está al día");
    assert_eq!(command_line(Program::Codex, CommandResult::WaitsForTurns { version: "0.180.0", turns: 2 }, Lang::En),
        "Codex: 0.180.0 will be installed when 2 turns end");
    let refused = Outcome::UpdaterFailed { line: "Updates are disabled".into() };
    assert_eq!(command_line(Program::ClaudeCode, CommandResult::Ended(&refused), Lang::En), "Claude Code: not updated: Updates are disabled");
    assert_eq!(command_line(Program::Codex, CommandResult::Available { installed: "0.163.0", version: "0.180.0" }, Lang::En),
        "Codex: 0.163.0; 0.180.0 is available");
    assert_eq!(held_turn(Program::Codex, Lang::Es), "espera a que se actualice Codex");
}
