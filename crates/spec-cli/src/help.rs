// implements: spec-cli
use clap::{Arg, ArgAction, Command};

/// clap writes "Usage", "Commands", "Arguments", "Options", "Print help" and the `help`
/// subcommand in English; this gives every command those texts in the user's language.
pub fn translated(cmd: Command) -> Command {
    let mut cmd = localize(cmd);
    cmd.build();
    localize_help_subcommands(&mut cmd);
    cmd
}

fn localize(cmd: Command) -> Command {
    cmd.help_template(template())
        .subcommand_help_heading(tr!("Commands", "Comandos"))
        .disable_help_flag(true)
        .arg(Arg::new("help").short('h').long("help").action(ArgAction::Help).help(tr!("Print help", "Muestra la ayuda")))
        .mut_args(|arg| {
            let heading = if arg.is_positional() { tr!("Arguments", "Argumentos") } else { tr!("Options", "Opciones") };
            arg.help_heading(heading)
        })
        .mut_subcommands(localize)
}

fn template() -> String {
    let usage = tr!("Usage", "Uso");
    format!("{{before-help}}{{about-with-newline}}\n{usage}: {{usage}}\n\n{{all-args}}{{after-help}}")
}

fn localize_help_subcommands(cmd: &mut Command) {
    if let Some(help) = cmd.find_subcommand_mut("help") {
        *help = std::mem::take(help)
            .about(tr!("Print this message or the help of the given subcommand(s)", "Muestra esta ayuda o la de los subcomandos indicados"))
            .help_template(template())
            .subcommand_help_heading(tr!("Commands", "Comandos"))
            .mut_args(|arg| {
                arg.help(tr!("Print help for the subcommand(s)", "Muestra la ayuda de los subcomandos")).help_heading(tr!("Arguments", "Argumentos"))
            });
    }
    for sub in cmd.get_subcommands_mut() {
        localize_help_subcommands(sub);
    }
}
