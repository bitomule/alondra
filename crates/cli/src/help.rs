// implements: tui-commands
use alondra_spec_cli::translated;
use clap::Command;

/// The command line in the user's language, which the spec commands of their own crate follow too.
pub fn command() -> Command {
    alondra_spec_cli::set_for_this_thread(match crate::i18n::lang() {
        crate::i18n::Lang::En => alondra_spec_cli::Lang::En,
        crate::i18n::Lang::Es => alondra_spec_cli::Lang::Es,
    });
    localized(<crate::args::Cli as clap::CommandFactory>::command())
}

/// clap writes "Usage", "Commands", "Arguments", "Options", "Print help" and the `help`
/// subcommand in English; this gives every command those texts in the user's language.
pub fn localized(cmd: Command) -> Command {
    let cmd = translated(cmd);
    let root = root_template(&cmd);
    cmd.help_template(root)
}

/// The groups of the top-level help, in order; the rest is under `alondra help more`.
fn groups() -> [(&'static str, &'static [&'static str]); 3] {
    [
        (tr!("Set up", "Instalar"), &["doctor", "update", "rollback", "config"]),
        (tr!("Daily", "Día a día"), &["status", "answer", "send", "cancel", "move"]),
        (tr!("Devices and Macs", "Dispositivos y Macs"), &["device", "mac", "account", "accounts", "relay"]),
    ]
}

const MORE: &[&str] = &["cleanup", "files", "metrics", "observe", "state", "delivery", "orchestrator", "report", "report-wait", "spec"];

/// `name  about  (verb · verb)` for each command, aligned.
fn lines(cmd: &Command, names: &[&str]) -> String {
    names.iter().filter_map(|name| cmd.find_subcommand(name)).map(|sub| {
        let about = sub.get_about().map(ToString::to_string).unwrap_or_default();
        let verbs: Vec<&str> = sub.get_subcommands().filter(|v| !v.is_hide_set() && v.get_name() != "help").map(|v| v.get_name()).collect();
        let verbs = if verbs.is_empty() { String::new() } else { format!("  ({})", verbs.join(" · ")) };
        format!("  {:<13}{about}{verbs}\n", sub.get_name())
    }).collect()
}

fn root_template(cmd: &Command) -> String {
    let usage = tr!("Usage", "Uso");
    let more = tr!("More", "Más");
    let options = tr!("Options", "Opciones");
    let groups: String = groups().iter().map(|(title, names)| format!("{title}\n{}\n", lines(cmd, names))).collect();
    format!("{usage}: {{usage}}\n\n{{about-with-newline}}\n{groups}{more}\n  {}      (alondra help more)\n\n{options}: --json  --no-input  -V, --version  -h, --help\n",
        MORE.join(" · "))
}

/// What `alondra help more` prints: the advanced commands.
pub fn more(cmd: &Command) -> String {
    let title = tr!("More commands", "Más comandos");
    let hint = tr!("Each one's help: alondra <command> --help", "La ayuda de cada uno: alondra <comando> --help");
    format!("{title}\n{}\n{hint}\n", lines(cmd, MORE))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use clap::CommandFactory;

    use super::*;
    use crate::i18n::{Lang, set_for_this_thread};

    fn cli(lang: Lang) -> Command {
        set_for_this_thread(lang);
        command()
    }

    /// Every visible command and argument, by path, with its help text.
    fn texts(cmd: &Command, path: &str, out: &mut Vec<(String, String)>) {
        if let Some(about) = cmd.get_about() {
            out.push((path.to_string(), about.to_string()));
        }
        for arg in cmd.get_arguments().filter(|a| !a.is_hide_set()) {
            if let Some(help) = arg.get_help() {
                out.push((format!("{path} {}", arg.get_id()), help.to_string()));
            }
        }
        for sub in cmd.get_subcommands().filter(|s| !s.is_hide_set()) {
            texts(sub, &format!("{path} {}", sub.get_name()), out);
        }
    }

    #[test]
    fn every_visible_help_text_exists_in_both_languages_and_differs() {
        let (mut en, mut es) = (vec![], vec![]);
        texts(&cli(Lang::En), "alondra", &mut en);
        texts(&cli(Lang::Es), "alondra", &mut es);
        let paths = |t: &[(String, String)]| t.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>();
        assert_eq!(paths(&en), paths(&es));
        let untranslated: Vec<_> = en.iter().zip(&es).filter(|(a, b)| a.1 == b.1).map(|(a, _)| a.clone()).collect();
        assert!(untranslated.is_empty(), "help text that reads the same in English and Spanish: {untranslated:#?}");
    }

    #[test]
    fn spanish_help_has_no_english_headings_from_clap() {
        let mut cmd = cli(Lang::Es);
        let mut pages = vec![cmd.render_long_help().to_string()];
        let names: Vec<String> = cmd.get_subcommands().map(|s| s.get_name().to_string()).collect();
        for name in names {
            pages.push(cmd.find_subcommand_mut(&name).unwrap().render_long_help().to_string());
        }
        for page in &pages {
            for english in ["Usage:", "Commands:", "Arguments:", "Options:", "Print help", "Print this message"] {
                assert!(!page.contains(english), "{english:?} in:\n{page}");
            }
        }
    }

    fn snapshot(name: &str) -> PathBuf {
        match std::env::var("TEST_SRCDIR") {
            Ok(root) => PathBuf::from(root).join(std::env::var("TEST_WORKSPACE").unwrap_or_else(|_| "_main".into())).join("fixtures/cli").join(name),
            Err(_) => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/cli").join(name),
        }
    }

    #[test]
    fn the_help_groups_every_visible_command_once_and_more_lists_the_advanced_ones() {
        let cmd = cli(Lang::En);
        let mut named: Vec<&str> = groups().iter().flat_map(|(_, names)| names.iter().copied()).chain(MORE.iter().copied()).collect();
        named.sort_unstable();
        let mut visible: Vec<&str> = cmd.get_subcommands().filter(|s| !s.is_hide_set() && s.get_name() != "help").map(|s| s.get_name()).collect();
        visible.sort_unstable();
        assert_eq!(named, visible);
        let help = cmd.clone().render_help().to_string();
        assert!(help.contains("  config       Show or change settings  (list · get · set · unset)"), "{help}");
        assert!(help.contains("cleanup · files · metrics · observe · state · delivery · orchestrator · report · report-wait · spec      (alondra help more)"), "{help}");
        let more = more(&cmd);
        assert!(more.contains("  orchestrator Stop, acknowledge or retry an orchestrator run  (cancel · acknowledge · retry)"), "{more}");
        assert!(!more.contains("doctor"), "{more}");
    }

    #[test]
    fn help_matches_its_snapshot_in_both_languages() {
        for (lang, code) in [(Lang::En, "en"), (Lang::Es, "es")] {
            let file = snapshot(&format!("help.{code}.txt"));
            let want = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
            let got = cli(lang).render_help().to_string();
            assert_eq!(
                got.trim_end(),
                want.trim_end(),
                "alondra --help ({code}) changed; if intended: ALONDRA_LANG={code} alondra --help > fixtures/cli/help.{code}.txt"
            );
        }
    }
}
