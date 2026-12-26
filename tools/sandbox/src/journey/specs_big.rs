// implements: task-specs-screen
//! A project whose plan touches four components with twelve specs and sixty scenarios (`SANDBOX`
//! opt-in `specs-big`), the size at which a map of specs has to stay usable. Like `specs`, the
//! author's plan already waits in Inbox.
use anyhow::{Context, Result};
use serde_json::json;

use super::{Report, User, specs::git, steps::*, validation::turn};
use crate::{fake::{Fakes, native::{self, Order}, script::Step}, sandbox::Sandbox};

const SETTINGS: &str = "format = 1\n\n[specs]\nenabled = true\n\n[decisions]\nenabled = true\n";
const COMPONENTS: [(&str, &str, [&str; 3]); 4] = [
    ("billing", "Billing", ["Refunds", "Invoices", "Payment methods"]),
    ("payments", "Payments", ["Entries", "Balances", "Closing the month"]),
    ("notifications", "Notifications", ["Receipts", "Reminders", "Preferences"]),
    ("reporting", "Reporting", ["Revenue", "Exports", "Dashboards"]),
];
const SCENARIOS: [&str; 5] = ["Whole amount", "Part of the amount", "Nothing left", "Two at the same time", "A repeated request"];
const FLOW: &str = "flowchart LR\n  Request[Request] --> Check{Allowed?}\n  Check -->|yes| Apply[Apply]\n  Check -->|no| Refuse[Refusal]\n";

fn boundary(id: &str) -> String {
    format!("id = \"{id}\"\nowns = [\"src/{id}/**\"]\n")
}

fn feature(component: &str, spec: &str, number: usize) -> String {
    let slug = spec.to_lowercase().replace(' ', "-");
    let first = number % 3 == 0;
    let cited = if first { format!("@decision:{component}-one-answer\n@diagram:flow.mmd\n") } else { String::new() };
    let mut text = format!("@spec:{component}.{slug}\n{cited}Feature: {spec}\n  What {spec} promises to the people who use {component}.\n");
    for (index, scenario) in SCENARIOS.iter().enumerate() {
        let mockup = if first && component == "billing" && index == 0 { " @mockup:sheet.png" } else { "" };
        text.push_str(&format!("\n  @id:s{number}-{index}{mockup}\n  Scenario: {scenario} in {spec}\n    Given an order of {} EUR\n    When the customer asks for {}\n    Then the result is {}\n", 20 + index * 5, spec.to_lowercase(), scenario.to_lowercase()));
    }
    if first {
        text.push_str(&format!("\n  @id:stands-alone @boundary:dependencies\n  Scenario: {component} uses no other component\n    Given the {component} code\n    When its dependencies are listed\n    Then none is another component\n"));
    }
    text
}

fn decision(id: &str, title: &str) -> String {
    format!("+++\nid = \"{id}\"\ntitle = \"{title}\"\nstatus = \"proposed\"\ndate = \"2026-11-26\"\nsupersedes = []\nsuperseded_by = \"\"\n+++\n\n## Context\n\nEvery component answers its own way.\n\n## Decision\n\nEvery component reads the same answer.\n\n## Consequences\n\nA change is made once.\n\n## Confirmation\n\nThe scenarios of the component.\n")
}

fn project(fakes: &Fakes) -> Result<()> {
    let repo = fakes.repo();
    let mut files = vec![("alondra.toml".to_owned(), SETTINGS.as_bytes().to_vec())];
    files.extend(COMPONENTS.iter().map(|(id, _, _)| (format!("specs/{id}/boundary.toml"), boundary(id).into_bytes())));
    files.push(("shots/sheet.png".into(), super::png(1170, 2532)));
    for (path, bytes) in files {
        let file = repo.join(&path);
        std::fs::create_dir_all(file.parent().context("a file has a folder")?)?;
        std::fs::write(file, bytes)?;
    }
    git(&repo, &["add", "-A"])?;
    git(&repo, &["commit", "-q", "-m", "Turn specs on"])?;
    git(&repo, &["push", "-q", "origin", "HEAD"])
}

fn proposal() -> serde_json::Value {
    let mut files = vec![];
    for (number, (component, _, specs)) in COMPONENTS.iter().enumerate() {
        for (index, spec) in specs.iter().enumerate() {
            let slug = spec.to_lowercase().replace(' ', "-");
            files.push(json!({"path": format!("specs/{component}/{slug}.feature"), "text": feature(component, spec, number * 3 + index)}));
        }
        files.push(json!({"path": format!("specs/{component}/flow.mmd"), "text": FLOW}));
        files.push(json!({"path": format!("docs/decisions/{component}-one-answer.md"), "text": decision(&format!("{component}-one-answer"), &format!("{} answers the same way everywhere", COMPONENTS[number].1))}));
    }
    files.push(json!({"path": "specs/billing/sheet.png", "source": "shots/sheet.png"}));
    json!(files)
}

pub fn run(report: &mut Report, sandbox: &Sandbox, fakes: &Fakes) {
    let Ok(user) = report.step("a phone pairs with Mac 1 with the account", || User::paired(sandbox, "specs-big", 1, false)) else {
        return;
    };
    report.case("BIG1", "A plan whose proposal touches four components with twelve specs and sixty scenarios waits for the user", |report| {
        report.step("the repository turns specs on", || project(fakes))?;
        let mut script = task_script("req-big", "t-big", "Rework how every component answers");
        script.tasks[0].staged = true;
        request(report, fakes, &user, &script, "Make every component answer the same way")?;
        let author = launched(report, fakes, "t-big")?;
        let propose = Step::Call { tool: "propose_specs".into(), arguments: json!({"task_id": "t-big", "level": "light", "files": proposal(), "summary": super::spec_summary("Se puede devolver parte de un pedido", "Hoy solo se puede devolver entero, aunque el problema sea con un artículo", "Pedido de 30 € con un artículo de 10 € mal", "Se devuelven 30 €", "Se devuelven 10 €")}) };
        turn(report, fakes, &author, "the author proposes the plan's specs and its first turn ends", vec![propose])?;
        let plan = Order { steps: vec![Step::OwnTurn { said: "Plan".into() }, Step::LeavePlanMode { points: 1, plan: None }], end_turn: false };
        let (fakes, author) = (fakes.clone(), author.clone());
        std::thread::spawn(move || native::order(&fakes, &author, &plan));
        wait(report, "the author's plan waits in Inbox", || card_in_inbox(&user, "decision-t-big-")).map(drop)
    });
}
