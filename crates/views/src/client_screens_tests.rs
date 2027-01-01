// implements: settings-screen
//! The invented screens the terminal, the iPhone and the Mac draw in their own tests, each in
//! English and Spanish, in `fixtures/views/card-catalog/client-screens-*.json`.
use super::delivery_card_tests::{captured_delivery, captured_stack, decided, text_only_saying};
use super::probata_diagrams_tests::changed_machine;
use super::spec_edit_tests::{applied, edited};
use super::spec_summary_tests::change_card_saying;
use super::task_lists_tests::ended_on_different_days;
use super::task_specs_screen_tests::approved;
use super::*;
use alondra_core::program_updates::Program;
use alondra_domain_model::spec_summary::SpecSummary;
use alondra_view_model::ClientCapabilities;
use alondra_view_model::spec_editor::preview_key;
use alondra_view_model::programs::{ProgramAction, ProgramRow, ProgramsSnapshot};
use serde_json::{Value, json};

const AT: &str = "2026-11-30T10:00:00Z";

fn program(program: Program, text: &str, action: Option<ProgramAction>, versions: Option<&str>, finished_minutes_ago: Option<i64>) -> ProgramRow {
    ProgramRow { program, text: text.into(), notes: vec![], action, versions: versions.map(Into::into), finished_minutes_ago }
}

fn programs(rows: Vec<ProgramRow>, line: Option<&str>) -> LiveSnapshot {
    LiveSnapshot {
        programs: Some(ProgramsSnapshot { automatic: false, checking: false, checked_minutes_ago: Some(12), programs: rows }),
        programs_line: line.map(|text| Notice { text: text.into(), tone: Tone::Info, action: None }),
        ..LiveSnapshot::default()
    }
}

/// One program with a new version, one waiting for its turns and one being prepared.
fn programs_to_update(lang: Lang) -> LiveSnapshot {
    let say = |english: &'static str, spanish: &'static str| if lang == Lang::Es { spanish } else { english };
    programs(vec![
        program(Program::ClaudeCode, say("Preparing the update…", "Preparando la actualización…"), Some(ProgramAction::Cancel), Some("2.1.350 → 2.1.358"), None),
        program(Program::Codex, say("0.163.0 · 0.180.0 available, with GPT-9 Nova", "0.163.0 · 0.180.0 disponible, con GPT-9 Nova"), Some(ProgramAction::Update), None, None),
        program(Program::Antigravity, say("Updates when 1 turn ends", "Se actualiza cuando acabe 1 turno"), Some(ProgramAction::Cancel), Some("1.6.2 → 1.6.4"), None),
    ], Some(say("Codex 0.180.0 available", "Codex 0.180.0 disponible")))
}

/// One program being updated, one updated and one whose update failed.
fn programs_updated(lang: Lang) -> LiveSnapshot {
    let say = |english: &'static str, spanish: &'static str| if lang == Lang::Es { spanish } else { english };
    programs(vec![
        program(Program::ClaudeCode, say("Updated from 2.1.350 to 2.1.358", "Actualizado de la 2.1.350 a la 2.1.358"), None, None, Some(3)),
        program(Program::Codex, say("0.163.0 · Not updated: No space left on the disk", "0.163.0 · No se actualizó: No space left on the disk"), Some(ProgramAction::Retry), None, Some(5)),
        program(Program::Antigravity, say("Updating…", "Actualizando…"), None, Some("1.6.2 → 1.6.4"), None),
    ], None)
}

fn own_decisions(lang: Lang) -> DomainState {
    let two = match lang {
        Lang::Es => [("El botón dice «Devolver una parte»", "El plan no daba el texto"), ("El historial muestra 20 devoluciones", "Abrirlas todas tardaba")],
        Lang::En => [("The button reads “Refund a part”", "The plan gave no text"), ("The history shows 20 refunds", "Opening all of them was slow")],
    };
    let [first, second] = two;
    let mut state = text_only_saying(Some(vec![decided(first.0, first.1, false, None), decided(second.0, second.1, true, None)]));
    let headline = if lang == Lang::Es { "Se puede devolver una parte de un pedido" } else { "Refunds can be partial" };
    state.interactions.get_mut(&"i-3".into()).unwrap().card.summary = Some(Box::new(SpecSummary::plain(headline)));
    state
}

fn change_card(lang: Lang) -> DomainState {
    let summary = if lang == Lang::Es {
        json!({
            "headline": "Alondra lee GitHub más a menudo cuando hay muchas pull requests abiertas",
            "why": "Con 4 llamadas por hora, una pull request fusionada seguía hasta 15 minutos en la bandeja",
            "technical": "Las lecturas de cada repositorio se juntan en una sola petición", "language": "es",
            "blocks": [
                { "kind": "before_after", "rows": [
                    { "case": "40 pull requests quietas", "before": "4 llamadas por hora", "after": "8 llamadas por hora" },
                    { "case": "Una pull request con cambios", "before": "Cada 15 minutos", "after": "En cuanto cambia" }] },
                { "kind": "mermaid", "mermaid": "flowchart LR\n  cambio[Cambia] --> lee{¿Queda cupo?}\n  lee -->|Sí| ahora[Lee ya]\n  lee -->|No| espera[Espera]" }],
        })
    } else {
        json!({
            "headline": "Alondra reads GitHub more often when many pull requests are open",
            "why": "With 4 calls an hour a merged pull request stayed up to 15 minutes in the inbox",
            "technical": "The reads of each repository go together in one request", "language": "en",
            "blocks": [
                { "kind": "before_after", "rows": [
                    { "case": "40 quiet pull requests", "before": "4 calls an hour", "after": "8 calls an hour" },
                    { "case": "A pull request that changes", "before": "Every 15 minutes", "after": "As soon as it changes" }] },
                { "kind": "mermaid", "mermaid": "flowchart LR\n  change[Changes] --> left{Calls left?}\n  left -->|Yes| now[Read now]\n  left -->|No| wait[Wait]" }],
        })
    };
    let title = if lang == Lang::Es { "Lecturas de GitHub" } else { "GitHub reads" };
    change_card_saying(title, serde_json::from_value(summary).unwrap(), lang)
}

fn screens(client: Client) -> Value {
    let quiet = LiveSnapshot::default;
    let (ended, ended_live) = ended_on_different_days();
    let (estimated, estimated_live) = estimated_cost_fixture();
    let (stack, stack_live) = captured_stack();
    let preview = preview_key("t-1");
    [Lang::En, Lang::Es].into_iter().flat_map(|lang| {
        let specs = approved();
        [
            ("programs to update", fixture(), programs_to_update(lang), "programs"),
            ("programs updated", fixture(), programs_updated(lang), "programs"),
            ("programs line", ended.clone(), LiveSnapshot { programs_line: programs_to_update(lang).programs_line, ..ended_live.clone() }, if client == Client::Mac { "sidebar" } else { "tasks" }),
            ("model prices", fixture(), model_prices_fixture(), "model_prices"),
            ("estimated cost", estimated.clone(), estimated_live.clone(), "task:t-1"),
            ("own decisions", own_decisions(lang), quiet(), "card:i-3"),
            ("delivery", captured_delivery(lang == Lang::Es), quiet(), "card:i-3"),
            ("delivered spec", captured_delivery(lang == Lang::Es), quiet(), "delivery_spec:i-3:billing.refunds"),
            ("change card", change_card(lang), quiet(), "card:i-1"),
            ("task with specs", specs.clone(), quiet(), "task:t-1"),
            ("specs of the task", specs, quiet(), "task_specs:t-1"),
            ("specs with a changed machine", changed_machine(), quiet(), "task_specs:t-1"),
            ("specs edited", edited(), quiet(), preview.as_str()),
            ("plan with its specs edited", applied(), quiet(), "card:i-1"),
            ("stack", stack.clone(), stack_live.clone(), if client == Client::Mac { "sidebar" } else { "home" }),
            ("ended groups", ended.clone(), ended_live.clone(), "tasks"),
            ("delivered", ended.clone(), ended_live.clone(), "tasks?section=finished&after=0"),
            ("cancelled", ended.clone(), ended_live.clone(), "tasks?section=cancelled&after=0"),
        ].map(|(name, state, live, key)| {
            let mut view = render(&state, &live, client, lang, key, AT);
            if name.contains("specs") {
                ClientCapabilities::parse("probata_map,spec_editor").unwrap().adapt_view(&mut view, lang);
            }
            json!({ "name": name, "lang": if lang == Lang::Es { "es" } else { "en" }, "view": view })
        })
    }).collect()
}

/// `ALONDRA_GOLDEN_OUT=<dir>` writes there the three files instead of comparing them.
#[test]
fn the_screens_the_clients_draw_match_their_goldens() {
    for (client, name, stored) in [
        (Client::Ios, "ios", include_str!("../../../fixtures/views/card-catalog/client-screens-ios.json")),
        (Client::Mac, "mac", include_str!("../../../fixtures/views/card-catalog/client-screens-mac.json")),
        (Client::Tui, "tui", include_str!("../../../fixtures/views/card-catalog/client-screens-tui.json")),
    ] {
        let shown = screens(client);
        if let Ok(dir) = std::env::var("ALONDRA_GOLDEN_OUT") {
            std::fs::write(std::path::Path::new(&dir).join(format!("client-screens-{name}.json")), format!("{}\n", serde_json::to_string_pretty(&shown).unwrap())).unwrap();
        } else {
            assert_eq!(shown, serde_json::from_str::<Value>(stored).unwrap(), "{name}");
        }
    }
}
