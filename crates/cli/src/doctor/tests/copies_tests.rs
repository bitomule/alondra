use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use alondra_host::program_copies::{self, Copies, Places};
use alondra_host::program_update::Program;
use alondra_views::Lang;

use super::*;

/// The programs a Mac holds: each path, the file it ends at and the version it says.
#[derive(Default)]
pub(super) struct Installed {
    places: Places,
    files: BTreeMap<PathBuf, (PathBuf, Option<String>)>,
    asked: RefCell<Vec<PathBuf>>,
}

impl Installed {
    fn with_paths(service: &str, terminal: &str) -> Self {
        let places = Places { service: service.into(), terminal: terminal.into(), installers: program_copies::installer_folders(Path::new("/h")) };
        Installed { places, ..Default::default() }
    }

    fn copy(mut self, path: &str, version: Option<&str>) -> Self {
        self.files.insert(path.into(), (path.into(), version.map(str::to_owned)));
        self
    }

    fn link(mut self, path: &str, to: &str) -> Self {
        let version = self.files[Path::new(to)].1.clone();
        self.files.insert(path.into(), (to.into(), version));
        self
    }

    pub(super) fn find(&self, program: Program) -> Copies {
        program_copies::find(self, program.command(), &self.places)
    }
}

impl program_copies::Disk for Installed {
    fn file(&self, path: &Path) -> Option<PathBuf> {
        self.files.get(path).map(|(file, _)| file.clone())
    }

    fn version(&self, path: &Path) -> Option<String> {
        self.asked.borrow_mut().push(path.into());
        self.files.get(path)?.1.clone()
    }
}

fn mac(provider: &str, copies: Installed) -> Fake {
    let mut sys = Fake::healthy();
    *sys.options.borrow_mut() = Some(format!("projects_root = \"/\"\n[accounts]\nconnected = [\"{provider}\"]\n"));
    sys.copies = copies;
    sys
}

fn line(sys: &Fake, id: &str, lang: Lang) -> Outcome {
    crate::i18n::set_for_this_thread(lang);
    let outcomes = diagnose(&Env { select: Selection::Only(vec![id.into()]), ..env(sys) });
    find(&outcomes, id).clone()
}

// spec: program-updates/copies/doctor-says-which-copy [unit]
#[test]
fn doctor_says_the_version_and_path_of_the_copy_alondra_uses() {
    let programs = [
        ("claude", "claude", "claude", "2.1.358", "2.1.358 (Claude Code)"),
        ("codex", "codex", "codex", "0.180.0", "codex-cli 0.180.0"),
        ("antigravity", "antigravity", "agy", "1.6.4", "1.6.4"),
    ];
    for (provider, check, command, version, printed) in programs {
        let path = format!("/h/.local/bin/{command}");
        let mut sys = mac(provider, Installed::with_paths("/h/.local/bin:/usr/bin", "/h/.local/bin").copy(&path, Some(version)));
        sys.tools.insert(command.into(), printed.into());
        sys.claude.borrow_mut().insert("--version".into(), (true, "2.1.358 (Claude Code)".into()));
        let id = format!("{check}.copy");
        let english = line(&sys, &id, Lang::En);
        assert_eq!((english.status, english.detail), (Status::Pass, format!("Alondra uses ~/.local/bin/{command} ({version})")));
        assert_eq!(line(&sys, &id, Lang::Es).detail, format!("Alondra usa ~/.local/bin/{command} ({version})"));
        let about = line(&sys, check, Lang::En);
        assert_eq!((about.status, about.detail.as_str()), (Status::Pass, printed));
    }
}

// spec: program-updates/copies/doctor-warns-of-another-version [unit]
#[test]
fn doctor_warns_of_another_version_and_says_which_one_the_terminal_runs() {
    let sys = mac("claude", Installed::with_paths("/opt/homebrew/bin:/usr/bin", "/h/tools/bin:/opt/homebrew/bin")
        .copy("/opt/homebrew/bin/claude", Some("2.1.333"))
        .copy("/h/tools/bin/claude", Some("2.1.355")));
    let english = line(&sys, "claude.copy", Lang::En);
    assert_eq!((english.status, english.detail.as_str()), (Status::Warn,
        "Alondra uses /opt/homebrew/bin/claude (2.1.333). There is another copy: ~/tools/bin/claude (2.1.355), the one this terminal runs"));
    assert_eq!(english.fix, Some(Fix::Manual("update or remove the copy you do not use".into())));
    let spanish = line(&sys, "claude.copy", Lang::Es);
    assert_eq!(spanish.detail,
        "Alondra usa /opt/homebrew/bin/claude (2.1.333). Hay otra copia: ~/tools/bin/claude (2.1.355), la que usa esta terminal");
    assert_eq!(spanish.fix, Some(Fix::Manual("actualiza o quita la copia que no uses".into())));
    assert_eq!(exit_code(&diagnose(&env(&sys))), 0);
    assert_eq!(sys.writes(), 0);
}

// spec: program-updates/copies/several-copies [unit]
#[test]
fn every_other_copy_is_named_also_one_that_does_not_say_its_version() {
    let sys = mac("codex", Installed::with_paths("/h/.local/bin", "/h/old/bin")
        .copy("/h/.local/bin/codex", Some("0.180.0"))
        .copy("/h/old/bin/codex", Some("0.163.0"))
        .copy("/usr/local/bin/codex", None));
    let english = line(&sys, "codex.copy", Lang::En);
    assert_eq!((english.status, english.detail.as_str()), (Status::Warn,
        "Alondra uses ~/.local/bin/codex (0.180.0). There are other copies: ~/old/bin/codex (0.163.0), the one this terminal runs; /usr/local/bin/codex (version unknown)"));
    assert!(line(&sys, "codex.copy", Lang::Es).detail.ends_with("/usr/local/bin/codex (versión desconocida)"));
}

// spec: program-updates/copies/where-copies-are-looked-for [unit]
#[test]
fn copies_are_looked_for_in_known_folders_only() {
    let places = [
        ("/srv/second/claude", true),
        ("/h/terminal/claude", true),
        ("/h/.claude/local/claude", true),
        ("/h/.local/bin/claude", true),
        ("/opt/homebrew/bin/claude", true),
        ("/usr/local/bin/claude", true),
        ("/h/elsewhere/claude", false),
        ("relative/bin/claude", false),
    ];
    for (path, named) in places {
        let sys = mac("claude", Installed::with_paths("/srv/first:/srv/second", "relative/bin:/h/terminal")
            .copy("/srv/first/claude", Some("2.1.358"))
            .copy(path, Some("2.1.291")));
        let copies = line(&sys, "claude.copy", Lang::En);
        assert_eq!(copies.detail.contains("(2.1.291)"), named, "{path}: {}", copies.detail);
        assert_eq!(sys.copies.asked.borrow().contains(&PathBuf::from(path)), named, "{path}");
    }
}

// spec: program-updates/copies/not-another-copy [unit]
#[test]
fn what_is_not_a_different_version_gives_no_warning() {
    let used = |terminal| Installed::with_paths("/h/a", terminal).copy("/h/a/claude", Some("2.1.358"));
    let seconds = [
        used("/h/b").link("/h/b/claude", "/h/a/claude"),
        used("/h/a"),
        used("/h/b").copy("/h/b/claude", Some("2.1.358")),
    ];
    for copies in seconds {
        let files: BTreeSet<PathBuf> = copies.files.values().map(|(file, _)| file.clone()).collect();
        let sys = mac("claude", copies);
        let outcome = line(&sys, "claude.copy", Lang::En);
        assert_eq!((outcome.status, outcome.detail.as_str()), (Status::Pass, "Alondra uses ~/a/claude (2.1.358)"));
        let mut asked = sys.copies.asked.borrow().clone();
        asked.sort();
        assert_eq!(asked, files.into_iter().collect::<Vec<_>>());
    }
}

// spec: program-updates/copies/only-the-terminal-has-it [unit]
#[test]
fn a_program_only_the_terminal_finds_is_named() {
    let sys = mac("codex", Installed::with_paths("/usr/bin", "/h/tools/bin").copy("/h/tools/bin/codex", Some("0.180.0")));
    let english = line(&sys, "codex.copy", Lang::En);
    assert_eq!((english.status, english.detail.as_str()), (Status::Warn,
        "Alondra does not find Codex, but this terminal runs ~/tools/bin/codex (0.180.0)"));
    assert_eq!(line(&sys, "codex.copy", Lang::Es).detail,
        "Alondra no encuentra Codex, pero esta terminal usa ~/tools/bin/codex (0.180.0)");
    assert_eq!(line(&sys, "codex", Lang::En).status, Status::Fail);
    assert_eq!(sys.copies.find(Program::Codex).used, None);
}

#[test]
fn doctor_never_calls_a_claude_that_reaches_the_minimum_up_to_date() {
    use alondra_host::claude_update::Outcome as Update;
    for (lang, works) in [(Lang::En, "Claude Code 2.1.333 works with Alondra"), (Lang::Es, "Claude Code 2.1.333 funciona con Alondra")] {
        crate::i18n::set_for_this_thread(lang);
        assert_eq!(super::super::claude_update::describe(&Update::Current("2.1.333".into())), works);
        let sys = mac("claude", Installed::with_paths("/h/a", "/h/a").copy("/h/a/claude", Some("2.1.333")));
        sys.claude.borrow_mut().insert("--version".into(), (true, "2.1.333 (Claude Code)".into()));
        let mut ui = Recorded::default();
        let repaired = repair(&env(&sys), &mut ui).unwrap();
        let mut said = render::grouped("Alondra", &repaired.outcomes);
        said.extend(ui.lines);
        assert!(said.iter().all(|line| !line.contains("up to date") && !line.contains("al día")), "{said:#?}");
    }
}

// spec: program-updates/copies/minimum-is-not-up-to-date [unit]
#[test]
fn reaching_the_minimum_is_never_called_up_to_date() {
    let path = "/h/.local/bin/claude";
    let sys = mac("claude", Installed::with_paths("/h/.local/bin", "/h/.local/bin").copy(path, Some("2.1.333")));
    sys.claude.borrow_mut().insert("--version".into(), (true, "2.1.333 (Claude Code)".into()));
    for (lang, works) in [(Lang::En, "Claude Code 2.1.333 works with Alondra"), (Lang::Es, "Claude Code 2.1.333 funciona con Alondra")] {
        let lines = [line(&sys, "claude", lang), line(&sys, "claude.copy", lang)];
        for said in lines.iter().map(|outcome| &outcome.detail) {
            assert!(!said.contains("up to date") && !said.contains("al día"), "{said}");
        }
        let fixed = crate::doctor::claude_update::describe(&alondra_host::claude_update::Outcome::Current("2.1.333".into()));
        assert_eq!(fixed, works);
    }
}

// spec: program-updates/versions/failing-version-installed [unit]
#[test]
fn a_failing_version_installed_is_a_warning_of_doctor() {
    let path = "/h/.local/bin/codex";
    let mut sys = mac("codex", Installed::with_paths("/h/.local/bin", "/h/.local/bin").copy(path, Some("0.181.0")));
    sys.tools.insert("codex".into(), "codex-cli 0.181.0".into());
    *sys.catalog.borrow_mut() = "format = 1\nrevision = 9\n[[model]]\nid = \"claude/opus\"\n[[broken]]\nprogram = \"codex\"\nversion = \"0.181.0\"\nreason = \"it cannot resume a session\"\n".into();
    for (lang, said) in [
        (Lang::En, "0.181.0 has a known problem: it cannot resume a session"),
        (Lang::Es, "La 0.181.0 tiene un problema conocido: it cannot resume a session"),
    ] {
        let outcome = line(&sys, "codex", lang);
        assert_eq!((outcome.status, outcome.detail.as_str()), (Status::Warn, said));
        assert_eq!(crate::doctor::exit_code(&[outcome]), 0);
    }
}
