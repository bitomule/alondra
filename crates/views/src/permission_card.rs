//! What a held permission prompt asks, worded in the viewer's language from the command itself:
//! the title says what it does, the message its risks and what the node said about it.

use alondra_core::allow_always::{RiskKind, risks};
use alondra_core::text::{Lang, t, tf};
use alondra_domain_model::{ContentKind, DomainState, Hold, Interaction};

/// The title Alondra stored for a held Bash prompt, without its destructive mark: what the node said
/// the command does, or the command itself.
fn held_bash<'a>(interaction: &'a Interaction, domain: &DomainState) -> Option<&'a str> {
    if domain.holds.get(&interaction.id) != Some(&Hold::Permission) || !interaction.card.why.is_empty() {
        return None;
    }
    let full = interaction.body.lines().next().unwrap_or_default();
    let title = full.strip_prefix("⚠️ destructivo · ").unwrap_or(full);
    title.strip_prefix("Bash").filter(|rest| rest.is_empty() || rest.starts_with(':'))
        .map(|rest| rest.trim_start_matches(':').trim())
}

/// The command a permission asks to run, without the risk lines stored above it. The prompt's body
/// still fences it; the card's content does not.
pub(super) fn command<'a>(interaction: &'a Interaction, domain: &DomainState) -> Option<&'a str> {
    held_bash(interaction, domain)?;
    let content = interaction.card.content.as_ref().filter(|content| content.kind == ContentKind::Command)?;
    let fenced = interaction.body.split_once("```\n").and_then(|(_, fenced)| fenced.rsplit_once("\n```"));
    Some(fenced.map_or(content.body.as_str(), |(command, _)| command))
}

pub(super) fn text(interaction: &Interaction, domain: &DomainState, lang: Lang) -> Option<(String, String)> {
    let said = held_bash(interaction, domain)?;
    let command = command(interaction, domain)?;
    let found = risks(command);
    let need = match found.first() {
        Some(risk) => act(risk.kind, lang).to_owned(),
        None => tf!(lang, "Run {program}", "Ejecutar {program}", program = program(command)),
    };
    let mut why: Vec<String> = found.iter().take(2).map(|risk| loses(risk.kind, lang).to_owned()).collect();
    let whole = command.split_whitespace().collect::<Vec<_>>().join(" ");
    if !said.is_empty() && !whole.starts_with(said.trim_end_matches('…').trim_end()) {
        why.push(tf!(lang, "In the node's words: “{said}”.", "En palabras del nodo: «{said}».", said = said.trim_end_matches('.')));
    }
    if why.is_empty() {
        why.push(t!(lang, "Alondra sees nothing in it that deletes or rewrites work.", "Alondra no ve en ella nada que borre o reescriba trabajo.").into());
    }
    Some((need, why.join(" ")))
}

/// The program a command starts with and its subcommand, such as `git push`.
fn program(command: &str) -> String {
    let mut words = command.split_whitespace().skip_while(|word| word.contains('='));
    let first = words.next().unwrap_or_default();
    let name = first.rsplit('/').next().unwrap_or(first);
    let sub = words.next().filter(|word| word.chars().all(|character| character.is_ascii_alphabetic() || character == '-') && !word.starts_with('-'));
    std::iter::once(name).chain(sub).collect::<Vec<_>>().join(" ")
}

fn act(kind: RiskKind, lang: Lang) -> &'static str {
    match kind {
        RiskKind::PushForce => t!(lang, "Rewrite the remote branch", "Reescribir la rama remota"),
        RiskKind::WorktreeRemoveForce => t!(lang, "Delete a working folder with its changes", "Borrar una carpeta de trabajo con sus cambios"),
        RiskKind::BranchForceDelete => t!(lang, "Delete a branch that may not be merged", "Borrar una rama quizá sin fusionar"),
        RiskKind::ResetHard => t!(lang, "Discard the uncommitted changes of its folder", "Borrar los cambios sin guardar de su carpeta"),
        RiskKind::CleanForce => t!(lang, "Delete the files git does not track", "Borrar los ficheros que git no sigue"),
        RiskKind::DiscardsChanges => t!(lang, "Discard uncommitted changes", "Descartar cambios sin guardar"),
        RiskKind::RewritesHistory => t!(lang, "Rewrite the git history", "Reescribir el historial de git"),
        RiskKind::MovesRef => t!(lang, "Delete or move a git reference", "Borrar o mover una referencia de git"),
        RiskKind::DropsReflog => t!(lang, "Delete entries of git's reference log", "Borrar entradas del registro de referencias de git"),
        RiskKind::Deletes => t!(lang, "Delete files for good", "Borrar ficheros sin vuelta atrás"),
        RiskKind::Overwrites => t!(lang, "Overwrite or change files", "Sobrescribir o cambiar ficheros"),
        RiskKind::Force | RiskKind::ForcedVariant => t!(lang, "Force a command past its checks", "Forzar una orden saltando sus comprobaciones"),
    }
}

fn loses(kind: RiskKind, lang: Lang) -> &'static str {
    match kind {
        RiskKind::PushForce => t!(lang, "Commits that only the server has can be lost.", "Se pueden perder commits que solo tiene el servidor."),
        RiskKind::WorktreeRemoveForce => t!(lang, "Whatever was not committed there is lost.", "Se pierde lo que allí no esté en un commit."),
        RiskKind::BranchForceDelete => t!(lang, "Its commits that were never pushed are lost.", "Se pierden sus commits que no se subieron."),
        RiskKind::ResetHard | RiskKind::DiscardsChanges => t!(lang, "Whatever is not in a commit is lost.", "Lo que no esté en un commit se pierde."),
        RiskKind::CleanForce => t!(lang, "New files that were never added to git disappear.", "Desaparecen los ficheros nuevos que nunca se añadieron a git."),
        RiskKind::RewritesHistory => t!(lang, "Commits already made can stop existing.", "Commits ya hechos pueden dejar de existir."),
        RiskKind::MovesRef | RiskKind::DropsReflog => t!(lang, "Commits that nothing else keeps can be lost.", "Se pueden perder los commits que nada más guarde."),
        RiskKind::Deletes => t!(lang, "They do not go to the Trash.", "No pasan por la papelera."),
        RiskKind::Overwrites => t!(lang, "What those files held before is not kept.", "No se guarda lo que esos ficheros tenían antes."),
        RiskKind::Force | RiskKind::ForcedVariant => t!(lang, "It skips the checks that would stop it from breaking something.", "Se salta las comprobaciones que evitan romper algo."),
    }
}
