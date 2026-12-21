//! A task of a project whose specs Probata reads (`SANDBOX` opt-in `probata`): the author's plan
//! carries its specs, the implementer runs the tests, the validator records them, is refused its
//! delivery while a rule waits for a person, asks the user, and delivers. `JOURNEY_CASES` leaves
//! its cards waiting on purpose: `PRO1` the plan's, `PRO1,PRO2` the one that asks for the judgment.
use std::{path::Path, process::Command, thread::JoinHandle};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

use super::{Report, User, steps::*, validation::{git, next_node, turn}};
use crate::{fake::{Fakes, native::{self, Order, Session}, node::Outcome, script::Step}, sandbox::{Sandbox, card_language}};

const TASK: &str = "t-probata";
const SETTINGS: &str = "format = 2\n\n[specs]\nenabled = true\nengine = 'probata'\nignore = [\"README.md\"]\n";
const METHODS: &str = "[method.unit]\n\n[runner.unit]\npath = \"tools/unit.sh\"\n\n[method.look]\njudged = \"capture\"\nby = \"person\"\n";
const SPEC: &str = "specs/billing.feature";
const BEFORE_SPEC: &str = "Feature: Billing\n  What a customer pays and gets back.\n\n  @unit @id:more-than-left\n  Scenario: More than what is left\n    Given a paid order of 30 EUR with 18 EUR refunded\n    When 20 EUR are refunded\n    Then the refund is refused with \"Only 12.00 EUR is left to refund\"\n";
const PART: &str = "\n  @unit @id:part\n  Scenario: Refund part of an order\n    Given a paid order of 30 EUR\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n    And 20 EUR are left to refund\n";
const SHEET: &str = "\n  @look @id:sheet\n  Scenario: The refund sheet shows what is left\n    Criteria: What is left is the first thing one reads\n    Evidence: captures/refund-sheet.png\n    Given a paid order of 30 EUR with 10 EUR refunded\n    When the refund sheet opens\n    Then it shows \"20.00 EUR left\"\n";
const CAPTURE: &str = "captures/refund-sheet.png";
const TESTS: &str = "// spec: billing/more-than-left [unit]\nfn refuses_more_than_what_is_left() {}\n\n// spec: billing/part [unit]\nfn refunds_part_of_an_order() {}\n";
const BEFORE_TESTS: &str = "// spec: billing/more-than-left [unit]\nfn refuses_more_than_what_is_left() {}\n";
const BEFORE: &str = "// implements: billing\npub struct Order { paid: u32 }\n";
const AFTER: &str = "// implements: billing\npub struct Order { paid: u32, refunded: u32 }\n\nimpl Order {\n    pub fn left(&self) -> u32 {\n        self.paid - self.refunded\n    }\n}\n";
/// A runner of Probata's methods protocol that passes every unit check.
const RUNNER: &str = r#"#!/bin/sh
read -r request
checks=
for rule in more-than-left part; do
	case "$request" in *"billing/$rule"*) checks="$checks billing/$rule[unit]" ;; esac
done
case "$request" in
*'"request":"run"'*)
	for check in $checks; do results="${results:+$results,}{\"id\":\"$check\",\"passed\":true,\"detail\":\"passed\"}"; done
	echo "{\"protocol\":\"probata.methods/1\",\"results\":[$results]}" ;;
*)
	for check in $checks; do ids="${ids:+$ids,}\"$check\""; done
	echo "{\"protocol\":\"probata.methods/1\",\"tasks\":[{\"id\":\"all\",\"satisfies\":[$ids],\"inputs\":[\"src/billing.rs\",\"tests/billing.rs\"],\"payload\":{}}]}" ;;
esac
"#;

fn project(fakes: &Fakes) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let repo = fakes.repo();
    for (path, text) in [("alondra.toml", SETTINGS), ("specs/probata.toml", METHODS), (SPEC, BEFORE_SPEC), ("tests/billing.rs", BEFORE_TESTS), ("src/billing.rs", BEFORE), ("tools/unit.sh", RUNNER)] {
        let file = repo.join(path);
        std::fs::create_dir_all(file.parent().context("a file has a folder")?)?;
        std::fs::write(file, text)?;
    }
    std::fs::set_permissions(repo.join("tools/unit.sh"), std::fs::Permissions::from_mode(0o755))?;
    git(&repo, &["add", "-A"])?;
    git(&repo, &["commit", "-q", "-m", "Let Probata read the specs of billing"])?;
    git(&repo, &["push", "-q", "origin", "HEAD"])
}

/// `command` in the session's worktree, with `alondra` the sandbox's own.
fn shell(sandbox: &Sandbox, fakes: &Fakes, dir: &Path, command: &str) -> Result<String> {
    let path = format!("{}:/usr/bin:/bin", fakes.alondra().parent().context("the CLI has a folder")?.display());
    let output = Command::new("/bin/sh").arg("-c").arg(command).current_dir(dir).env("PATH", path)
        .env("ALONDRA_HOME", sandbox.dir.join("mac-1")).env("ALONDRA_SANDBOX", "1").output()?;
    let said = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    ensure!(output.status.success(), "{command} ended with {}: {said}", output.status);
    Ok(said)
}

fn call(tool: &str, arguments: Value) -> Step {
    Step::Call { tool: tool.into(), arguments }
}

fn deliver(head: &str) -> Step {
    let (title, body) = match card_language().as_str() {
        "es" => ("Devolver parte de un pedido", "Un cliente recupera cualquier importe hasta lo que queda del pedido, y la hoja de devolución dice cuánto queda."),
        _ => ("Refund part of an order", "A customer gets back any amount up to what is left of the order, and the refund sheet says how much is left."),
    };
    call("present_result", json!({
        "task_id": TASK, "interaction_id": "result-probata", "is_final": true, "language": card_language(), "title": title,
        "content": {"kind": "report", "body": body},
        "targets": [{"kind": "pull_request", "head": head}],
        "checklist": [{"item": "1", "evidence": [{"kind": "scenario", "value": "billing/part"}, {"kind": "scenario", "value": "billing/sheet"}]}],
    }))
}

type Plan = JoinHandle<Result<Vec<Outcome>>>;

fn planned(report: &mut Report, fakes: &Fakes, user: &User) -> Result<(Session, Plan, String)> {
    report.step("the repository lets Probata read its specs", || project(fakes))?;
    let mut script = task_script("req-probata", TASK, "Refund part of an order");
    script.tasks[0].staged = true;
    request(report, fakes, user, &script, "Let customers get part of an order refunded")?;
    let author = launched(report, fakes, TASK)?;
    let specs = json!([{"path": SPEC, "text": format!("{BEFORE_SPEC}{PART}{SHEET}")}]);
    turn(report, fakes, &author, "the author proposes the plan's specs and its first turn ends", vec![call("propose_specs", json!({"task_id": TASK, "level": "light", "files": specs}))])?;
    let (theirs, session) = (fakes.clone(), author.clone());
    let plan = std::thread::spawn(move || native::order(&theirs, &session, &Order { steps: vec![Step::OwnTurn { said: "Plan".into() }, Step::LeavePlanMode { points: 1, plan: None }], end_turn: false }));
    let card = wait(report, "the author's plan waits in Inbox", || card_in_inbox(user, &format!("decision-{TASK}-")))?;
    report.snapshot("card-probata-plan", &user.view(&format!("card:{card}"))?)?;
    Ok((author, plan, card))
}

fn asked(report: &mut Report, sandbox: &Sandbox, fakes: &Fakes, user: &User, (author, plan, card): (Session, Plan, String)) -> Result<(Session, String)> {
    let view = user.view(&format!("card:{card}"))?;
    let approve = user.action(&view, "accept:").with_context(|| format!("the card offers no «Approve»: {view}"))?;
    report.step("the user approves the plan and its specs", || user.press(approve["id"].as_str().unwrap_or_default(), None, None))?;
    report.step("the approval reaches the author", || plan.join().map_err(|_| anyhow::anyhow!("the order panicked"))?.map(drop))?;
    act(report, fakes, &author, "the author's turn ends", &[Step::EndOwnTurn])?;

    let implementer = next_node(report, fakes, TASK, &author.short, "a new implementer takes the task")?;
    act(report, fakes, &implementer, "the implementer changes the code and its tests, and opens its pull request", &[
        Step::Commit { file: "src/billing.rs".into(), text: AFTER.into() },
        Step::Commit { file: "tests/billing.rs".into(), text: TESTS.into() },
        Step::Capture { file: CAPTURE.into(), width: 1170, height: 2400 },
        Step::Push, Step::OpenPr { number: 62, draft: false, checks: Default::default() }, Step::RegisterPr { number: 62 },
    ])?;
    refused(report, fakes, &implementer, "it is not ready while its tests hold no pass", &call("ready_for_validation", json!({"task_id": TASK})), "suites_not_passed")?;
    report.step("it runs the tests, whose results `origin` then holds outside every branch", || {
        shell(sandbox, fakes, &implementer.cwd, "alondra spec run")?;
        let held = crate::fake::git(&fakes.remote(), &["ls-tree", "-r", "--name-only", "refs/probata/ledger"])?;
        ensure!(held.contains("part/unit.json"), "origin holds {held:?}");
        let status = crate::fake::git(&implementer.cwd, &["status", "--porcelain"])?;
        ensure!(status.is_empty(), "the worktree has something to commit: {status}");
        Ok(())
    })?;
    turn(report, fakes, &implementer, "it says the work is ready", vec![call("ready_for_validation", json!({"task_id": TASK}))])?;

    let validator = next_node(report, fakes, TASK, &implementer.short, "a new validator takes the task")?;
    let passed = |subject: &str| json!({"subject": subject, "check": "check", "verdict": "met", "output": "passed"});
    act(report, fakes, &validator, "the validator records the tests in one call", &[call("record_validation", json!({"task_id": TASK, "results": [passed("billing/more-than-left [unit]"), passed("billing/part [unit]")]}))])?;
    let head = head(&validator)?;
    wait(report, "its delivery is refused while a person has not judged the refund sheet", || {
        let outcome = native::order(fakes, &validator, &Order { steps: vec![deliver(&head)], end_turn: false })?.pop().context("no outcome")?;
        ensure!(!outcome.ok, "the delivery was taken: {}", outcome.text);
        let settled = outcome.text.contains("validation_pending") && outcome.text.contains("billing/sheet [look]");
        ensure!(settled || ["delivery_review_pending", "github_unreachable", "pr_mismatch"].iter().any(|code| outcome.text.contains(code)), "{}", outcome.text);
        Ok((settled.then_some(()), outcome.text))
    })?;
    let ask = json!({"interaction_id": "judge-sheet", "scope": {"kind": "task", "task_id": TASK}, "recipient": {"kind": "user"}, "language": card_language(), "blocking": true, "judges": "billing/sheet [look]",
        "why": if card_language() == "es" { "La hoja de devolución es nueva y solo una persona puede decir si se lee bien." } else { "The refund sheet is new, and only a person can say whether it reads well." }});
    turn(report, fakes, &validator, "the validator asks the user to judge it", vec![call("ask", ask)])?;
    let card = wait(report, "the card that asks for the judgment waits in Inbox", || card_in_inbox(user, "judge-sheet"))?;
    let view = user.view(&format!("card:{card}"))?;
    report.snapshot("card-probata-judgment", &view)?;
    report.step("the card shows the rule, what to look at and its evidence", || {
        for shown in ["20.00 EUR left", "What is left is the first thing one reads", CAPTURE] {
            ensure!(super::user::mentions(&view, shown), "{shown} is not in {view}");
        }
        Ok(())
    })?;
    Ok((validator, card))
}

fn delivered(report: &mut Report, sandbox: &Sandbox, fakes: &Fakes, user: &User, (validator, card): (Session, String)) -> Result<()> {
    let view = user.view(&format!("card:{card}"))?;
    let holds = ["It holds", "Se cumple"].iter().find_map(|label| user.action_labeled(&view, label)).with_context(|| format!("the card offers no «It holds»: {view}"))?;
    report.step("the user says the rule holds", || user.press(holds["id"].as_str().unwrap_or_default(), holds["option_id"].as_str(), None))?;
    let command = wait(report, "the validator is told it was recorded, with the command for the ledger", || {
        let inputs = fakes.received(&validator.short)?;
        let command = inputs.iter().find_map(|input| input.text.lines().find_map(|line| line.find("alondra spec record billing/sheet").map(|at| line[at..].to_owned())));
        Ok((command, format!("{:?}", inputs.last().map(|input| &input.text))))
    })?;
    report.step("it writes the judgment to the ledger with that command", || shell(sandbox, fakes, &validator.cwd, &command).map(drop))?;
    let head = head(&validator)?;
    wait(report, "the same commit is delivered", || {
        let outcome = native::order(fakes, &validator, &Order { steps: vec![deliver(&head)], end_turn: false })?.pop().context("no outcome")?;
        if !outcome.ok && !["delivery_review_pending", "github_unreachable"].iter().any(|code| outcome.text.contains(code)) {
            bail!("the delivery was refused: {}", outcome.text);
        }
        Ok((outcome.ok.then_some(()), outcome.text))
    })?;
    let view = user.view("card:result-probata")?;
    report.snapshot("card-probata-delivery", &view)?;
    report.step("the card shows the rules it validated and offers the merge", || {
        ensure!(["3 of 3 scenarios validated", "3 de 3 escenarios validados"].iter().any(|shown| super::user::mentions(&view, shown)), "{view}");
        ensure!(user.action(&view, "merge:").is_some(), "no merge in {view}");
        Ok(())
    })
}

pub fn run(report: &mut Report, sandbox: &Sandbox, fakes: &Fakes) {
    let Ok(user) = report.step("a phone pairs with Mac 1 with the account", || User::paired(sandbox, "probata", 1, false)) else {
        return;
    };
    let (mut plan, mut question) = (None, None);
    report.case("PRO1", "The plan of a project Probata reads carries its specs", |report| {
        plan = Some(planned(report, fakes, &user)?);
        Ok(())
    });
    report.case("PRO2", "Its tests are validated, and the rule a person judges is asked to the user before it can be delivered", |report| {
        question = Some(asked(report, sandbox, fakes, &user, plan.take().context("no plan waits")?)?);
        Ok(())
    });
    report.case("PRO3", "The user's answer is recorded and the commit they judged is delivered", |report| delivered(report, sandbox, fakes, &user, question.take().context("no judgment was asked")?));
}
