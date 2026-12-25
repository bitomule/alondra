//! The line of `doctor` that says which copy of a program Alondra uses and warns of the others.
// implements: program-updates/copies
use std::path::Path;

use alondra_core::accounts::Provider;
use alondra_host::program_copies::{Copies, ProgramCopy};
use alondra_host::program_update::Program;

use super::{Env, Fix, Group, Outcome, Status};

fn shown(path: &Path, home: &Path) -> String {
    path.strip_prefix(home).map_or_else(|_| path.display().to_string(), |rest| format!("~/{}", rest.display()))
}

fn described(copy: &ProgramCopy, home: &Path) -> String {
    let path = shown(&copy.path, home);
    let version = copy.version.as_deref().unwrap_or_else(|| tr!("version unknown", "versión desconocida"));
    format!("{path} ({version})")
}

/// None when neither the service nor the terminal finds the program.
fn line(program: Program, copies: &Copies, home: &Path) -> Option<(Status, String, Option<Fix>)> {
    let name = program.name();
    let Some(used) = &copies.used else {
        let terminal = described(copies.others.iter().find(|copy| copy.terminal)?, home);
        let detail = trf!("Alondra does not find {name}, but this terminal runs {terminal}",
            "Alondra no encuentra {name}, pero esta terminal usa {terminal}");
        return Some((Status::Warn, detail, None));
    };
    let using = described(used, home);
    let using = trf!("Alondra uses {using}", "Alondra usa {using}");
    let different: Vec<String> = copies.others.iter()
        .filter(|copy| copy.version.is_none() || copy.version != used.version)
        .map(|copy| {
            let other = described(copy, home);
            if copy.terminal { trf!("{other}, the one this terminal runs", "{other}, la que usa esta terminal") } else { other }
        })
        .collect();
    if different.is_empty() {
        return Some((Status::Pass, using, None));
    }
    let listed = different.join("; ");
    let others = if different.len() == 1 {
        trf!("There is another copy: {listed}", "Hay otra copia: {listed}")
    } else {
        trf!("There are other copies: {listed}", "Hay otras copias: {listed}")
    };
    let fix = Fix::Manual(tr!("update or remove the copy you do not use", "actualiza o quita la copia que no uses").into());
    Some((Status::Warn, format!("{using}. {others}"), Some(fix)))
}

fn check(env: &Env, provider: Provider, program: Program, id: &'static str, name: &'static str, group: Group) -> Option<Outcome> {
    if !super::checks::connected(env, provider) {
        return None;
    }
    let (status, detail, fix) = line(program, &env.sys.program_copies(program), &env.sys.user_home())?;
    Some(Outcome { id, name, group, status, detail, fix })
}

pub fn codex(env: &Env) -> Option<Outcome> {
    check(env, Provider::Codex, Program::Codex, "codex.copy", "Codex copy", Group::Service)
}

pub fn antigravity(env: &Env) -> Option<Outcome> {
    check(env, Provider::Antigravity, Program::Antigravity, "antigravity.copy", "Antigravity copy", Group::Service)
}

pub fn claude(env: &Env) -> Option<Outcome> {
    check(env, Provider::Claude, Program::ClaudeCode, "claude.copy", "claude copy", Group::Claude)
}
