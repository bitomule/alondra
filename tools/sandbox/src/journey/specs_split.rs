// implements: task-specs-screen
//! A change of the size of a split of large components (`SANDBOX` opt-in `specs-split`): 158 files
//! and about a thousand scenarios, each file changed by one line, and the 12 decisions they rest
//! on, which move with them, proposed from the worktree by their sources. The specs open for the
//! three clients, and what Alondra writes once the plan is approved is what was proposed.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

use super::{Report, User, steps::*, validation::{git, turn}};
use crate::{fake::{Fakes, native::{self, Order}, script::Step}, sandbox::{Sandbox, card_language}};

const TASK: &str = "t-split";
const SETTINGS: &str = "format = 2\n\n[specs]\nenabled = true\nengine = 'probata'\nignore = [\"README.md\"]\n";
const METHODS: &str = "[method.unit]\n\n[runner.unit]\npath = \"tools/unit.sh\"\n";
/// What each smaller component is called, after the one it comes from.
const PARTS: [&str; 4] = ["sent", "read", "kept", "paid"];
const COMPONENTS: [(&str, usize); 3] = [("deliveries", 90), ("engine", 40), ("providers", 28)];
/// The most a screen of specs weighs: what the Mac sends to any client.
const BUDGET: usize = 744 * 1024;

fn path(component: &str, number: usize) -> String {
    format!("specs/{component}/subject-{number}.feature")
}

/// A spec of `component` as Alondra writes them: the line a split changes names its component.
fn feature(component: &str, number: usize, moved_to: &str) -> String {
    let mut text = format!("@spec:{moved_to}.{component}-{number}\n@decision:{component}-{}\nFeature: Subject {number} of {component}\n  What subject {number} promises to the people who use {component}.\n", PARTS[number % PARTS.len()]);
    for scenario in 0..6 + usize::from(number % 5 < 2) {
        text.push_str(&format!("\n  @unit @id:case-{scenario}\n  Scenario: Case {scenario} of subject {number} as the person reads it\n    Given a task of {component} that waits for the checks of its pull request\n    When the person opens subject {number} from the card of that same task\n    Then the screen says what happened and what Alondra will do about it\n    And nothing else of the task changes until the person answers the card\n"));
    }
    text
}

/// A decision of 5 KB, as long as the ones of a real project, in the component `moved_to`.
fn decision(component: &str, part: &str, moved_to: &str) -> String {
    let reason = format!("The people who use {component} asked for it, and nothing else kept what they had {part}. ").repeat(60);
    format!("+++\ntitle = \"What is {part} in {component} stays with its task\"\ncomponent = \"{moved_to}\"\n+++\n\n## Context\n\n{reason}\n\n## Decision\n\nIt stays with its task.\n\n## Consequences\n\nIt is read there.\n\n## Confirmation\n\nThe rules that rest on it.\n")
}

/// Each file of the split with its committed text and its new one, which moves it to a smaller
/// component.
fn files() -> Vec<(String, String, String)> {
    COMPONENTS
        .iter()
        .flat_map(|(component, count)| (0..*count).map(move |number| {
            let smaller = format!("{component}-{}", PARTS[number % PARTS.len()]);
            (path(component, number), feature(component, number, component), feature(component, number, &smaller))
        }))
        .chain(COMPONENTS.iter().flat_map(|(component, _)| PARTS.map(|part| {
            let id = format!("{component}-{part}");
            (format!("specs/{component}/adr/{id}.md"), decision(component, part, component), decision(component, part, &id))
        })))
        .collect()
}

fn write(root: &std::path::Path, file: &str, text: &str) -> Result<()> {
    let file = root.join(file);
    std::fs::create_dir_all(file.parent().context("a file has a folder")?)?;
    std::fs::write(file, text).map_err(Into::into)
}

fn project(fakes: &Fakes) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let repo = fakes.repo();
    write(&repo, "alondra.toml", SETTINGS)?;
    write(&repo, "specs/probata.toml", METHODS)?;
    write(&repo, ".gitignore", ".scratch/\n")?;
    write(&repo, "tools/unit.sh", "#!/bin/sh\nexit 0\n")?;
    std::fs::set_permissions(repo.join("tools/unit.sh"), std::fs::Permissions::from_mode(0o755))?;
    for (file, committed, _) in files() {
        write(&repo, &file, &committed)?;
    }
    git(&repo, &["add", "-A"])?;
    git(&repo, &["commit", "-q", "-m", "Specs of three large components"])?;
    git(&repo, &["push", "-q", "origin", "HEAD"])
}

fn specs_of(user: &User, client: &str, lang: &str) -> Result<Value> {
    let (status, body) = user.send("GET", &format!("/views/task_specs:{TASK}?protocol=1&client={client}&lang={lang}&capabilities=probata_map"), None)?;
    ensure!(status == 200, "the specs of {client} answered {status}: {body}");
    Ok(body)
}

pub fn run(report: &mut Report, sandbox: &Sandbox, fakes: &Fakes) {
    let Ok(phone) = report.step("a phone pairs with Mac 1 with the account", || User::paired(sandbox, "specs-split", 1, false)) else {
        return;
    };
    let Ok(local) = report.step("a Mac and a terminal read Mac 1 directly", || User::paired(sandbox, "specs-split-local", 1, true)) else {
        return;
    };
    report.case("SPLIT1", "A change of 158 files and 12 decisions proposed from the worktree opens for the three clients and is written as proposed", |report| {
        report.step("the repository holds 158 files of specs and 12 decisions", || project(fakes))?;
        let mut script = task_script("req-split", TASK, "Split the large components");
        script.tasks[0].staged = true;
        request(report, fakes, &phone, &script, "Split the three large components")?;
        let author = launched(report, fakes, TASK)?;
        let files = files();
        report.step("the author writes the new texts in its worktree", || {
            files.iter().try_for_each(|(file, _, new)| write(&author.cwd, &format!(".scratch/draft/{file}"), new))
        })?;
        let specs: Vec<Value> = files.iter().map(|(file, _, _)| json!({"path": file, "source": format!(".scratch/draft/{file}")})).collect();
        let headline = match card_language().as_str() {
            "es" => "Los componentes grandes se parten",
            _ => "The large components are split",
        };
        let summary = json!({"headline": headline, "why": headline, "language": card_language(), "blocks": [{"kind": "text", "text": headline}]});
        turn(report, fakes, &author, "the author proposes the files by their sources", vec![Step::Call { tool: "propose_specs".into(), arguments: json!({"task_id": TASK, "level": "full", "files": specs, "summary": summary}) }])?;
        let (theirs, session) = (fakes.clone(), author.clone());
        let plan = std::thread::spawn(move || native::order(&theirs, &session, &Order { steps: vec![Step::OwnTurn { said: "Plan".into() }, Step::LeavePlanMode { points: 1, plan: None }], end_turn: false }));
        let card = wait(report, "the author's plan waits in Inbox", || card_in_inbox(&phone, &format!("decision-{TASK}-")))?;
        for (client, user) in [("ios", &phone), ("mac", &local), ("tui", &local)] {
            for lang in ["es", "en"] {
                let view = report.step(&format!("the specs open for {client} in {lang} within the budget"), || {
                    let asked = std::time::Instant::now();
                    let view = specs_of(user, client, lang)?;
                    let answered = asked.elapsed();
                    let bytes = serde_json::to_vec(&view)?.len();
                    eprintln!("specs of {client} in {lang}: {bytes} bytes, {:?} to answer", answered);
                    ensure!(bytes <= BUDGET, "{bytes} bytes");
                    let moved = if lang == "es" { "Decisiones: 12 movidas" } else { "Decisions: 12 moved" };
                    ensure!(super::user::mentions(&view, moved), "the summary does not say «{moved}»");
                    ensure!(files.iter().all(|(file, _, _)| super::user::mentions(&view, file)), "a file is missing from the screen");
                    Ok(view)
                })?;
                report.snapshot(&format!("specs-split-{client}-{lang}"), &view)?;
            }
        }
        for (client, lang) in [("ios", "es"), ("ios", "en"), ("mac", "es"), ("mac", "en")] {
            let view = report.step(&format!("the specs open in {lang} for a {client} app that does not draw the map"), || {
                let (status, view) = phone.send("GET", &format!("/views/task_specs:{TASK}?protocol=1&client={client}&lang={lang}"), None)?;
                let bytes = serde_json::to_vec(&view)?.len();
                eprintln!("specs of an older {client}: status {status}, {bytes} bytes");
                ensure!(status == 200 && bytes <= BUDGET, "status {status}, {bytes} bytes");
                Ok(view)
            })?;
            report.snapshot(&format!("specs-split-older-{client}-{lang}"), &view)?;
        }
        let view = phone.view(&format!("card:{card}"))?;
        let approve = phone.action(&view, "accept:").with_context(|| format!("the card offers no «Approve»: {view}"))?;
        report.step("the user approves the plan and its specs", || phone.press(approve["id"].as_str().unwrap_or_default(), None, None))?;
        report.step("the approval reaches the author", || plan.join().map_err(|_| anyhow::anyhow!("the order panicked"))?.map(drop))?;
        act(report, fakes, &author, "the author's turn ends", &[Step::EndOwnTurn])?;
        wait(report, "Alondra writes the files as they were proposed", || {
            let different = files.iter().filter(|(file, _, new)| std::fs::read_to_string(author.cwd.join(file)).ok().as_ref() != Some(new)).count();
            Ok(((different == 0).then_some(()), format!("{different} files differ")))
        })
    });
}
