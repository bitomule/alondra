// implements: delivery-card/agent-actions
//! A delivery with buttons of its own: the user presses one while the agent is stopped, the agent
//! comes back, does it and says how it ended, and the delivery is accepted afterwards.
//! `ACTIONS_KEEP_OPEN=1` stops before accepting, for the captures of the card.
use anyhow::{Context, bail};
use serde_json::{Value, json};

use super::{Report, User, steps::*};
use crate::{
    fake::{
        Checks, Fakes,
        native::{self, Order, Session},
        script::Step,
    },
    sandbox::{Sandbox, card_language},
};

const TASK: &str = "t-actions";
const CARD: &str = "result-actions";

struct Words {
    title: &'static str,
    headline: &'static str,
    why: &'static str,
    changed: &'static str,
    buttons: [(&'static str, &'static str, &'static str, bool); 3],
    installed: &'static str,
    unreachable: &'static str,
}

fn words() -> Words {
    match card_language().as_str() {
        "es" => Words {
            title: "Modo oscuro",
            headline: "La lista de recetas ya tiene modo oscuro",
            why: "De noche la lista deslumbraba",
            changed: "La apariencia sigue la del sistema hasta que elijas otra.",
            buttons: [
                ("install", "Instalar en mi iPhone", "Compila este commit y lo instala en tu iPhone", false),
                ("web", "Abrir la web", "Arranca la web de este commit en este Mac y la abre", false),
                ("beta", "Publicar una beta", "Sube este commit a TestFlight para tus probadores", true),
            ],
            installed: "Instalada en tu iPhone",
            unreachable: "El puerto 3000 está ocupado por otro programa",
        },
        _ => Words {
            title: "Dark mode",
            headline: "The recipe list has a dark mode",
            why: "The list was too bright at night",
            changed: "The appearance follows the system until you choose one.",
            buttons: [
                ("install", "Install on my iPhone", "Builds this commit and installs it on your iPhone", false),
                ("web", "Open the web", "Starts the web of this commit on this Mac and opens it", false),
                ("beta", "Publish a beta", "Uploads this commit to TestFlight for your testers", true),
            ],
            installed: "Installed on your iPhone",
            unreachable: "Port 3000 is taken by another program",
        },
    }
}

pub fn run(report: &mut Report, sandbox: &Sandbox, fakes: &Fakes) {
    let Ok(user) = report.step("a phone pairs with Mac 1 with the account", || User::paired(sandbox, "journey", 1, false)) else {
        return;
    };
    report.case("AC1", "A button pressed with the agent stopped brings it back, and the delivery is accepted afterwards", |report| {
        let words = words();
        request(report, fakes, &user, &task_script("req-actions", TASK, words.title), words.title)?;
        let node = launched(report, fakes, TASK)?;
        state(report, &user, TASK, WORKING)?;
        act(report, fakes, &node, "the node opens and registers PR #12", &[
            Step::Commit { file: "Theme.swift".into(), text: "enum Appearance { case system, light, dark }\n".into() },
            Step::Push,
            Step::OpenPr { number: 12, draft: false, checks: Checks::Success },
            Step::RegisterPr { number: 12 },
        ])?;
        let delivered = head(&node)?;
        let buttons: Vec<Value> = words.buttons.iter()
            .map(|(id, label, does, reaches_others)| json!({"id": id, "label": label, "does": does, "reaches_others": reaches_others}))
            .collect();
        act(report, fakes, &node, "the node delivers PR #12 with three buttons", &[Step::Call { tool: "present_result".into(), arguments: json!({
            "task_id": TASK, "interaction_id": CARD, "language": card_language(), "title": words.title, "need": words.headline,
            "body": words.changed, "targets": [{"kind": "pull_request", "head": delivered}], "is_final": true,
            "summary": {"headline": words.headline, "why": words.why, "language": card_language(), "blocks": [{"kind": "text", "text": words.changed}]}, "own_decisions": [], "actions": buttons,
            "content": {"kind": "report", "body": words.changed},
        }) }])?;
        report.step("the agent's program dies with the delivery open", || {
            native::order(fakes, &node, &Order { steps: vec![Step::Die], end_turn: false }).map(drop)
        })?;

        press_button(report, &user, words.buttons[0].1)?;
        let node = told_of_press(report, fakes, words.buttons[0].1)?;
        reports(report, fakes, &node, 1, "done", words.installed)?;
        shows(report, &user, words.installed)?;

        press_button(report, &user, words.buttons[1].1)?;
        let node = told_of_press(report, fakes, words.buttons[1].1)?;
        reports(report, fakes, &node, 2, "failed", words.unreachable)?;
        shows(report, &user, words.unreachable)?;

        if std::env::var_os("ACTIONS_KEEP_OPEN").is_some() {
            return Ok(());
        }

        let view = user.view(&format!("card:{CARD}"))?;
        report.snapshot("card-actions", &view)?;
        press(report, &user, &view, "merge:", None, None, "the user accepts: merges PR #12 from the same card")?;
        merged(report, fakes, 12, &delivered)?;
        closed(report, fakes, &user, &node, TASK, CARD)
    });
}

fn press_button(report: &mut Report, user: &User, label: &str) -> anyhow::Result<()> {
    wait(report, &format!("the card offers “{label}”"), || {
        let view = user.view(&format!("card:{CARD}"))?;
        Ok((user.action_labeled(&view, label), "not offered yet".into()))
    })
    .and_then(|action| {
        report.step(&format!("the user presses “{label}”"), || {
            user.press(action["id"].as_str().context("action id")?, action["option_id"].as_str(), None).map(drop)
        })
    })
}

fn told_of_press(report: &mut Report, fakes: &Fakes, label: &str) -> anyhow::Result<Session> {
    wait(report, &format!("the agent runs again and is told “{label}” was pressed"), || {
        let Some(session) = fakes.session_of(TASK)?.filter(Session::running) else { return Ok((None, "no running session".into())) };
        let (heard, seen) = told(fakes, &session, &format!("pressed the button «{label}»"))?;
        Ok((heard.map(|()| session), seen))
    })
}

fn reports(report: &mut Report, fakes: &Fakes, session: &Session, number: usize, outcome: &str, text: &str) -> anyhow::Result<()> {
    report.step(&format!("the agent reports “{outcome}”"), || {
        let call = Step::Call { tool: "report_action".into(), arguments: json!({"task_id": TASK, "run": format!("{CARD}-a{number}"), "outcome": outcome, "text": text}) };
        let reply = native::order(fakes, session, &Order { steps: vec![call], end_turn: true })?.pop().context("no outcome")?;
        if !reply.ok {
            bail!("report_action was refused: {}", reply.text);
        }
        Ok(())
    })
}

fn shows(report: &mut Report, user: &User, text: &str) -> anyhow::Result<()> {
    wait(report, &format!("the card says “{text}”"), || {
        let view = user.view(&format!("card:{CARD}"))?.to_string();
        Ok((view.contains(text).then_some(()), view))
    })
}
