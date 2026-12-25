// implements: spec-summaries
//! The world a change to approved specs is photographed in: a project with specs, a task whose
//! plan the user approved, and its implementer asking for a change that the author drafts with a
//! plain summary. The inbox then holds the card that asks the user to approve it.
use anyhow::{Context, Result, bail};
use serde_json::json;

use super::{Report, User, steps::*};
use crate::{fake::{Fakes, native::{self, Order}, script::Step}, sandbox::Sandbox};

const TASK: &str = "t-polling";
const SETTINGS: &str = "format = 1\n\n[specs]\nenabled = true\n";
const BOUNDARY: &str = "id = \"github-reads\"\nowns = [\"src/github/**\"]\n";
const POLLING: &str = "@spec:github-reads.polling\nFeature: Polling the pull requests\n  Alondra reads the pull requests of a repository on a rhythm that follows its activity.\n\n  @id:quiet-prs\n  Scenario: Quiet pull requests\n    Given 40 pull requests with no activity\n    When Alondra reads GitHub\n    Then it makes 4 calls an hour\n\n  @id:stands-alone @boundary:dependencies\n  Scenario: Reads use no other component\n    Given the github code\n    When its dependencies are listed\n    Then none is another component\n";
const CACHE: &str = "@spec:github-reads.cache\nFeature: Cached reads\n  A read that finds nothing new keeps what it already had.\n\n  @id:unchanged\n  Scenario: Nothing new\n    Given a pull request that did not change\n    When Alondra reads GitHub again\n    Then it keeps the answer it had\n";

fn git(dir: &std::path::Path, args: &[&str]) -> Result<()> {
    let output = std::process::Command::new("git").current_dir(dir).args(["-c", "user.name=Ana", "-c", "user.email=ana@example.com"]).args(args).output()?;
    if !output.status.success() {
        bail!("git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    }
    Ok(())
}

fn project(fakes: &Fakes) -> Result<()> {
    let repo = fakes.repo();
    for (path, text) in [("alondra.toml", SETTINGS), ("specs/github-reads/boundary.toml", BOUNDARY), ("specs/github-reads/polling.feature", POLLING)] {
        let file = repo.join(path);
        std::fs::create_dir_all(file.parent().context("a file has a folder")?)?;
        std::fs::write(file, text)?;
    }
    git(&repo, &["add", "-A"])?;
    git(&repo, &["commit", "-q", "-m", "Turn specs on for GitHub reads"])?;
    git(&repo, &["push", "-q", "origin", "HEAD"])
}

fn next_node(report: &mut Report, fakes: &Fakes, before: &str, what: &str) -> Result<native::Session> {
    wait(report, what, || {
        let session = fakes.session_of(TASK)?;
        let seen = format!("{:?}", session.as_ref().map(|session| session.short.clone()));
        let took = |session: &native::Session| fakes.received(&session.short).is_ok_and(|inputs| !inputs.is_empty());
        Ok((session.filter(|session| session.short != before && session.running() && session.capability().is_some() && took(session)), seen))
    })
}

fn turn(report: &mut Report, fakes: &Fakes, session: &native::Session, what: &str, steps: Vec<Step>) -> Result<()> {
    report.step(what, || {
        for outcome in native::order(fakes, session, &Order { steps: steps.clone(), end_turn: true })? {
            if !outcome.ok {
                bail!("{} was refused: {}", serde_json::to_string(&outcome.step)?, outcome.text);
            }
        }
        Ok(())
    })
}

/// What the author tells the user about the change, in the user's language.
fn summary(language: &str) -> serde_json::Value {
    if language == "es" {
        json!({
            "headline": "Alondra lee GitHub más a menudo cuando hay muchos pull requests abiertos",
            "why": "Con 4 lecturas por hora, un pull request fusionado seguía hasta 15 minutos en la bandeja",
            "technical": "Cambia el escenario «Pull requests sin actividad» de la spec de lecturas",
            "language": "es",
            "blocks": [
                {"kind": "before_after", "rows": [
                    {"case": "40 pull requests sin actividad", "before": "4 lecturas por hora", "after": "8 lecturas por hora"},
                    {"case": "Un pull request recién fusionado", "before": "Tarda hasta 15 minutos en salir de la bandeja", "after": "Tarda hasta 7 minutos"},
                ]},
                {"kind": "mermaid", "mermaid": "flowchart LR\n  A[Pull request abierto] --> B{¿Hay actividad?}\n  B -->|sí| C[Leer cada minuto]\n  B -->|no| D[Leer 8 veces por hora]"},
                {"kind": "text", "text": "Las lecturas siguen dentro del límite de GitHub: con 8 por hora se gasta una décima parte de lo permitido."},
            ],
        })
    } else {
        json!({
            "headline": "Alondra reads GitHub more often when many pull requests are open",
            "why": "With 4 calls an hour a merged pull request stayed up to 15 minutes in the inbox",
            "technical": "Changes the scenario “Quiet pull requests” of the reads spec",
            "language": "en",
            "blocks": [
                {"kind": "before_after", "rows": [
                    {"case": "40 quiet pull requests", "before": "4 calls an hour", "after": "8 calls an hour"},
                    {"case": "A pull request just merged", "before": "Takes up to 15 minutes to leave the inbox", "after": "Takes up to 7 minutes"},
                ]},
                {"kind": "mermaid", "mermaid": "flowchart LR\n  A[Open pull request] --> B{Any activity?}\n  B -->|yes| C[Read every minute]\n  B -->|no| D[Read 8 times an hour]"},
                {"kind": "text", "text": "Reads stay within GitHub's limit: 8 an hour spend a tenth of what is allowed."},
            ],
        })
    }
}

pub fn run(sandbox: &Sandbox) -> Result<()> {
    let fakes = Fakes::open(&sandbox.dir)?;
    let mut report = Report::new(sandbox.dir.join("spec-change"))?;
    let user = User::paired(sandbox, "spec-change", 1, false)?;
    report.case("spec-change", "A change to approved specs waits for the user", |report| {
        report.step("the repository turns specs on", || project(&fakes))?;
        let mut script = task_script("req-polling", TASK, "GitHub reads");
        script.tasks[0].staged = true;
        request(report, &fakes, &user, &script, "Read GitHub pull requests on a rhythm that follows their activity")?;
        let author = launched(report, &fakes, TASK)?;
        let specs = json!([{"path": "specs/github-reads/cache.feature", "text": CACHE}]);
        turn(report, &fakes, &author, "the author proposes the plan's specs and its first turn ends", vec![Step::Call { tool: "propose_specs".into(), arguments: json!({"task_id": TASK, "level": "light", "files": specs, "summary": super::spec_summary("Las lecturas de GitHub se guardan un rato", "Cada pantalla pedía lo mismo otra vez", "Abrir dos veces la misma lista", "Dos llamadas", "Una llamada")}) }])?;
        std::thread::scope(|scope| {
            let plan = scope.spawn(|| native::order(&fakes, &author, &Order { steps: vec![Step::OwnTurn { said: "Plan".into() }, Step::LeavePlanMode { points: 1, plan: None }], end_turn: false }));
            let card = wait(report, "the author's plan waits in Inbox", || card_in_inbox(&user, &format!("decision-{TASK}-")))?;
            let view = user.view(&format!("card:{card}"))?;
            let approve = user.action(&view, "accept:").with_context(|| format!("the card offers no «Approve»: {view}"))?;
            report.step("the user approves the plan", || user.press(approve["id"].as_str().unwrap_or_default(), None, None))?;
            report.step("the approval reaches the author", || {
                plan.join().map_err(|_| anyhow::anyhow!("the order panicked"))??;
                Ok(())
            })
        })?;
        act(report, &fakes, &author, "the author's turn ends", &[Step::EndOwnTurn])?;
        let implementer = next_node(report, &fakes, &author.short, "an implementer takes the task")?;
        turn(report, &fakes, &implementer, "the implementer asks for a change of the specs", vec![Step::Call { tool: "request_spec_change".into(), arguments: json!({
            "task_id": TASK, "reason": "40 quiet pull requests with 4 calls an hour leave a merged pull request up to 15 minutes in the inbox",
        }) }])?;
        let drafter = next_node(report, &fakes, &implementer.short, "the author takes the task back to draft the change")?;
        let changed = POLLING.replace("Then it makes 4 calls an hour", "Then it makes 8 calls an hour");
        act(report, &fakes, &drafter, "the author drafts the change with its summary", &[Step::Call { tool: "propose_amendment".into(), arguments: json!({
            "task_id": TASK, "amendment_id": "a1", "files": [{"path": "specs/github-reads/polling.feature", "text": changed}],
            "summary": summary(&crate::sandbox::card_language()),
        }) }])?;
        wait(report, "the change waits in Inbox", || card_in_inbox(&user, "spec-amendment-"))?;
        Ok(())
    });
    let summary = std::fs::read_to_string(sandbox.dir.join("spec-change/journeys.md"))?;
    if summary.contains("❌") {
        bail!("seeding the change failed:\n{summary}");
    }
    println!("Seeded the change: a task whose plan was approved and a change to its specs waiting for the user.");
    Ok(())
}
