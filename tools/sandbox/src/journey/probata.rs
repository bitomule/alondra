// implements: command-runs/run-and-wake
//! A task of a project whose specs Probata reads (`SANDBOX` opt-in `probata`): the author's plan
//! carries its specs, the implementer runs the tests, the validator records them, is refused its
//! delivery while a rule waits for a person, asks the user, and delivers. `JOURNEY_CASES` leaves
//! its cards waiting on purpose: `PRO1` the plan's, `PRO1,PRO2` the one that asks for the judgment,
//! and `PRO1,CHG` a change to the approved specs, a case that runs only when it is named. `DEC`,
//! which also runs only when named, has the author propose a lasting decision that replaces one.
use std::thread::JoinHandle;

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

use super::{Report, User, steps::*, validation::{git, next_node, turn}};
use crate::{fake::{Fakes, native::{self, Order, Outcome, Session}, script::Step}, sandbox::{Sandbox, card_language}};

const TASK: &str = "t-probata";
const SETTINGS: &str = "format = 2\n\n[specs]\nenabled = true\nengine = 'probata'\nignore = [\"README.md\"]\n";
const METHODS: &str = "[method.unit]\n\n[runner.unit]\npath = \"tools/unit.sh\"\n\n[method.look]\njudged = \"capture\"\nby = \"person\"\n";
const BOUNDARY: &str = "specs/billing/refunds.toml";
const BILLING: &str = "depends = [\"ledger\"]\n\n[machine.Order]\nverify = [\"unit\"]\nstates = [\"placed*\", \"paid\", \"refunded!\", \"cancelled!\"]\ntransitions = [\n  { event = \"pay\", from = \"placed\", to = \"paid\" },\n  { event = \"cancel\", from = \"placed\", to = \"cancelled\" },\n  { event = \"refund\", from = \"paid\", to = \"refunded\" },\n]\n";
const LEDGER: &str = "[boundary.posting]\ntitle = \"Entries\"\nconsumers = [\"billing\"]\noperations = [\"post\"]\nevents = [\"posted\"]\ndata = [\"entries\"]\ncompatibility = \"Fields are only added\"\n";
const POST: &str = "@spec:ledger.entries\nFeature: Entries\n  What moved, in order.\n\n  @unit @id:post\n  Scenario: Post an entry\n    When a refund is posted\n    Then the ledger holds one more entry\n";
const SHIP: &str = "@spec:shipping.parcels\nFeature: Parcels\n  What leaves the shop.\n\n  @unit @id:send\n  Scenario: Send a parcel\n    Given a paid order\n    When its parcel is sent\n    Then the customer receives its number\n";
const REFUNDS: &str = "specs/billing/refunds.feature";
const PARTIAL: &str = "specs/billing/partial-refunds.feature";
const DECISION: &str = "specs/billing/adr/never-exceeds.md";
const REPLACED: &str = "specs/billing/adr/refunds-by-hand.md";
const RECORD: &str = "specs/billing/adr/refunds-are-checked.md";
const BY_HAND: &str = "+++\ntitle = \"Support refunds by hand\"\ncomponent = \"billing\"\n+++\n\n## Context\n\nOrders are few.\n\n## Decision\n\nSupport sends every refund itself.\n";
const FLOW: &str = "specs/billing/refund-flow.mmd";
const MORE_THAN_LEFT: &str = "\n  @unit @id:more-than-left\n  Scenario: More than what is left\n    Given a paid order of 30 EUR with 18 EUR refunded\n    When 20 EUR are refunded\n    Then the refund is refused with \"Only 12.00 EUR is left to refund\"\n";
const IN_FULL: &str = "\n  @unit @id:in-full\n  Scenario: Refund in full\n    Given a paid order of 30 EUR\n    When the order is refunded\n    Then the customer receives 30 EUR\n";
const IN_PART: &str = "\n  @unit @id:in-part\n  Scenario: Refund in part\n    Given a paid order of 30 EUR\n    When 10 EUR are asked back\n    Then the refund is refused\n";
const REFUNDS_HEAD: &str = "@spec:billing.refunds\nFeature: Refunds\n  What a customer gets back.\n";
const PARTIAL_HEAD: &str = "@spec:billing.partial-refunds\n@decision:never-exceeds\nFeature: Partial refunds\n  Any amount up to what is left of the order comes back.\n\n  Background:\n    Given the shop is open\n";
const PART: &str = "\n  @unit @id:part\n  Scenario: Refund part of an order\n    Assets: specs/billing/refund-flow.mmd\n\n    Given a paid order of 30 EUR\n      | item | price |\n      | Lamp | 20    |\n      | Bulb | 10    |\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n    And 20 EUR are left to refund\n";
const SHEET: &str = "\n  @look @id:sheet\n  Scenario: The refund sheet shows what is left\n    Criteria: What is left is the first thing one reads\n    Evidence: captures/refund-sheet.png\n\n    Given a paid order of 30 EUR with 10 EUR refunded\n    When the refund sheet opens\n    Then it shows \"20.00 EUR left\"\n";
const AT_ONCE: &str = "\n  @unit @id:at-once\n  Scenario: Two refunds at the same time\n    Given a paid order of 30 EUR\n    When two refunds of 20 EUR arrive together\n    Then only one is paid\n";
const ADR: &str = "+++\ntitle = \"A refund never exceeds what is left\"\ncomponent = \"billing\"\n+++\n\n## Context\n\nSupport refunded an order twice by hand and paid more than it took.\n\n## Decision\n\nEvery refund is checked against what is left of its order, and refused when it asks for more.\n";
const DIAGRAM: &str = "flowchart LR\n  Order --> Refund\n  Refund --> Receipt\n";
const CAPTURE: &str = "captures/refund-sheet.png";
const TESTS: &str = "// spec: billing/Order/pay [unit]\nfn a_placed_order_is_paid() {}\n\n// spec: billing/Order/cancel [unit]\nfn a_placed_order_is_cancelled() {}\n\n// spec: billing/Order/refund [unit]\nfn a_paid_order_is_refunded() {}\n\n// spec: billing/Order/refund-part [unit]\nfn a_paid_order_is_refunded_in_part() {}\n\n// spec: billing/refunds/more-than-left [unit]\nfn refuses_more_than_what_is_left() {}\n\n// spec: billing/refunds/in-full [unit]\nfn refunds_in_full_with_a_receipt() {}\n\n// spec: billing/partial-refunds/part [unit]\nfn refunds_part_of_an_order() {}\n";
const BEFORE_TESTS: &str = "// spec: billing/Order/pay [unit]\nfn a_placed_order_is_paid() {}\n\n// spec: billing/Order/cancel [unit]\nfn a_placed_order_is_cancelled() {}\n\n// spec: billing/Order/refund [unit]\nfn a_paid_order_is_refunded() {}\n\n// spec: billing/refunds/more-than-left [unit]\nfn refuses_more_than_what_is_left() {}\n\n// spec: billing/refunds/in-full [unit]\nfn refunds_in_full() {}\n";
const OTHER_TESTS: &str = "// spec: ledger/entries/post [unit]\nfn posts_an_entry() {}\n\n// spec: shipping/parcels/send [unit]\nfn sends_a_parcel() {}\n";
const BEFORE: &str = "// implements: billing\npub struct Order { paid: u32 }\n";
const AFTER: &str = "// implements: billing\npub struct Order { paid: u32, refunded: u32 }\n\nimpl Order {\n    pub fn left(&self) -> u32 {\n        self.paid - self.refunded\n    }\n}\n";
/// A runner of Probata's methods protocol that passes every unit check.
const RUNNER: &str = r#"#!/bin/sh
read -r request
checks=
for rule in billing/refunds/more-than-left billing/refunds/in-full billing/partial-refunds/part billing/Order/pay billing/Order/cancel billing/Order/refund billing/Order/refund-part ledger/entries/post shipping/parcels/send; do
	case "$request" in *"$rule["* | *"$rule\""*) checks="$checks $rule[unit]" ;; esac
done
case "$request" in
*'"request":"run"'*)
	for check in $checks; do results="${results:+$results,}{\"id\":\"$check\",\"passed\":true,\"detail\":\"passed\"}"; done
	echo "{\"protocol\":\"probata.methods/1\",\"results\":[$results]}" ;;
*)
	for check in $checks; do ids="${ids:+$ids,}\"$check\""; done
	echo "{\"protocol\":\"probata.methods/1\",\"tasks\":[{\"id\":\"all\",\"satisfies\":[$ids],\"payload\":{}}]}" ;;
esac
"#;

fn project(fakes: &Fakes) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let repo = fakes.repo();
    let refunds = format!("{REFUNDS_HEAD}{MORE_THAN_LEFT}{IN_FULL}{IN_PART}");
    let files = [
        ("alondra.toml", SETTINGS), ("specs/probata.toml", METHODS), (BOUNDARY, BILLING),
        ("specs/ledger/entries.feature", POST), ("specs/ledger/entries.toml", LEDGER), ("specs/shipping/parcels.feature", SHIP), ("specs/shipping/parcels.toml", "depends = [\"billing\"]\n"),
        ("tests/shop.rs", OTHER_TESTS), (REFUNDS, &refunds), (REPLACED, BY_HAND),
        ("tests/billing.rs", BEFORE_TESTS), ("src/billing.rs", BEFORE), ("tools/unit.sh", RUNNER),
    ];
    for (path, text) in files {
        let file = repo.join(path);
        std::fs::create_dir_all(file.parent().context("a file has a folder")?)?;
        std::fs::write(file, text)?;
    }
    std::fs::set_permissions(repo.join("tools/unit.sh"), std::fs::Permissions::from_mode(0o755))?;
    git(&repo, &["add", "-A"])?;
    git(&repo, &["commit", "-q", "-m", "Let Probata read the specs of billing"])?;
    git(&repo, &["push", "-q", "origin", "HEAD"])
}

/// What Alondra answers the session's call of `tool`.
fn answered(fakes: &Fakes, session: &Session, tool: &str, arguments: Value) -> Result<String> {
    let outcome = native::order(fakes, session, &Order { steps: vec![call(tool, arguments)], end_turn: false })?.pop().context("no outcome")?;
    ensure!(outcome.ok, "{tool} was refused: {}", outcome.text);
    Ok(outcome.text)
}

/// What `origin` holds of the ledger, outside every branch.
fn ledger(fakes: &Fakes) -> Result<String> {
    crate::fake::git(&fakes.remote(), &["ls-tree", "-r", "--name-only", "refs/probata/ledger"])
}

fn call(tool: &str, arguments: Value) -> Step {
    Step::Call { tool: tool.into(), arguments }
}

/// What the user reads first of the delivery, with a table and a diagram.
fn result_summary() -> Value {
    let (headline, why, case, before, after, diagram) = match card_language().as_str() {
        "es" => ("Se puede devolver parte de un pedido", "Hoy solo se puede devolver entero, aunque el problema sea con un artículo",
            "Pedido de 30 € con un artículo de 10 € mal", "Se devuelven 30 €", "Se devuelven 10 €",
            "flowchart LR\n  A[Importe pedido] --> B{¿Queda bastante?}\n  B -->|sí| C[Se devuelve]\n  B -->|no| D[Dice cuánto queda]"),
        _ => ("Part of an order can be refunded", "Today only the whole order can, even when one item is the problem",
            "Order of 30 EUR with a wrong item of 10 EUR", "30 EUR go back", "10 EUR go back",
            "flowchart LR\n  A[Amount asked] --> B{Enough left?}\n  B -->|yes| C[It is refunded]\n  B -->|no| D[It says what is left]"),
    };
    json!({"headline": headline, "why": why, "language": card_language(), "blocks": [
        {"kind": "before_after", "rows": [{"case": case, "before": before, "after": after}]},
        {"kind": "mermaid", "mermaid": diagram},
    ]})
}

fn deliver(head: &str) -> Step {
    let (title, body) = match card_language().as_str() {
        "es" => ("Devolver parte de un pedido", "Un cliente recupera cualquier importe hasta lo que queda del pedido, y la hoja de devolución dice cuánto queda."),
        _ => ("Refund part of an order", "A customer gets back any amount up to what is left of the order, and the refund sheet says how much is left."),
    };
    call("present_result", json!({
        "task_id": TASK, "interaction_id": "result-probata", "is_final": true, "language": card_language(), "title": title,
        "summary": result_summary(),
        "content": {"kind": "report", "body": body},
        "targets": [{"kind": "pull_request", "head": head}],
        "checklist": [{"item": "1", "evidence": [{"kind": "scenario", "value": "billing/partial-refunds/sheet"}]}],
    }))
}

type Plan = JoinHandle<Result<Vec<Outcome>>>;

fn authored(report: &mut Report, fakes: &Fakes, user: &User) -> Result<Session> {
    report.step("the repository lets Probata read its specs", || project(fakes))?;
    let (title, wanted) = match card_language().as_str() {
        "es" => ("Devolver parte de un pedido", "Devolver solo parte del pedido"),
        _ => ("Refund part of an order", "Refund part of an order only"),
    };
    let mut script = task_script("req-probata", TASK, title);
    script.tasks[0].staged = true;
    request(report, fakes, user, &script, wanted)?;
    launched(report, fakes, TASK)
}

fn decided(report: &mut Report, fakes: &Fakes, user: &User) -> Result<()> {
    let author = authored(report, fakes, user)?;
    let (headline, why) = match card_language().as_str() {
        "es" => ("Cada devolución se comprueba antes de pagarla", "Soporte devolvió dos veces el mismo pedido."),
        _ => ("Every refund is checked before it is paid", "Support refunded the same order twice."),
    };
    let propose = |id: &str| call("propose_decision", json!({
        "task_id": TASK,
        "decision": {"id": id, "title": "Refunds are checked", "context": "Support refunded an order twice.", "decision": "A refund is checked against what is left.",
            "consequences": "Support no longer sends refunds by hand.", "confirmation": "A test refunds an order twice.", "supersedes": ["billing/refunds-by-hand"]},
        "summary": {"headline": headline, "why": why, "language": card_language(), "blocks": [{"kind": "text", "text": why}]},
    }));
    refused(report, fakes, &author, "a decision without a component is refused", &propose("refunds-are-checked"), "write its id as component/refunds-are-checked")?;
    turn(report, fakes, &author, "the author proposes a decision that replaces another", vec![propose("billing/refunds-are-checked")])?;
    let card = wait(report, "the decision waits in Inbox", || card_in_inbox(user, "spec-decision-"))?;
    let view = user.view(&format!("card:{card}"))?;
    report.snapshot("card-probata-decision", &view)?;
    let accept = ["Accept the decision", "Aceptar la decisión"].iter().find_map(|label| user.action_labeled(&view, label)).with_context(|| format!("the card offers no «Accept the decision»: {view}"))?;
    report.step("the user accepts the decision", || user.press(accept["id"].as_str().unwrap_or_default(), accept["option_id"].as_str(), None))?;
    let written = wait(report, "Alondra writes it beside the specs of its component", || {
        let written = std::fs::read_to_string(author.cwd.join(RECORD)).ok();
        Ok((written, crate::fake::git(&author.cwd, &["status", "--porcelain"])?))
    })?;
    report.step("it names its component and the decision it replaces, whose file did not change", || {
        for wanted in ["title = \"Refunds are checked\"", "component = \"billing\"", "supersedes = \"refunds-by-hand\"", "## Confirmation"] {
            ensure!(written.contains(wanted), "it lacks {wanted}: {written}");
        }
        ensure!(std::fs::read_to_string(author.cwd.join(REPLACED))? == BY_HAND, "the replaced decision changed");
        Ok(())
    })
}

fn planned(report: &mut Report, fakes: &Fakes, user: &User) -> Result<(Session, Plan, String)> {
    let author = authored(report, fakes, user)?;
    let changed = IN_FULL.replace("receives 30 EUR", "receives 30 EUR and a receipt by email");
    let order = BILLING
        .replace("to = \"refunded\" }", "to = \"refunded\", guard = \"nothing is left\" }")
        .replace("  { event = \"cancel\"", "  { event = \"refund-part\", from = \"paid\", to = \"paid\", guard = \"money is left\" },\n  { event = \"cancel\"");
    let mut summary = match card_language().as_str() {
        "es" => super::spec_summary("Se puede devolver parte de un pedido", "Hoy solo se puede devolver entero, aunque el problema sea con un artículo", "Pedido de 30 € con un artículo de 10 € mal", "Se devuelven 30 €", "Se devuelven 10 €"),
        _ => super::spec_summary("Part of an order can be refunded", "Today an order is refunded whole, even when one item is wrong", "An order of 30 € with one wrong item of 10 €", "30 € come back", "10 € come back"),
    };
    summary["language"] = json!(card_language());
    let specs = json!([
        {"path": REFUNDS, "text": format!("{REFUNDS_HEAD}{MORE_THAN_LEFT}{changed}")},
        {"path": PARTIAL, "text": format!("{PARTIAL_HEAD}{PART}{SHEET}")},
        {"path": DECISION, "text": ADR},
        {"path": FLOW, "text": DIAGRAM},
        {"path": BOUNDARY, "text": order},
    ]);
    turn(report, fakes, &author, "the author proposes the plan's specs and its first turn ends", vec![call("propose_specs", json!({"task_id": TASK, "level": "light", "files": specs, "summary": summary}))])?;
    let written = match card_language().as_str() {
        "es" => "# Plan de devoluciones\n\n- [ ] Devolver una parte del pedido",
        _ => "# Refund plan\n\n- [ ] Refund part of an order",
    };
    let (theirs, session) = (fakes.clone(), author.clone());
    let plan = std::thread::spawn(move || native::order(&theirs, &session, &Order { steps: vec![Step::OwnTurn { said: "Plan".into() }, Step::LeavePlanMode { points: 1, plan: Some(written.into()) }], end_turn: false }));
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
    report.step("it asks what is left to validate, which runs and records nothing", || {
        let left = answered(fakes, &implementer, "spec_validate", json!({"task_id": TASK}))?;
        ensure!(left.contains("refunds/in-full") && left.contains("total"), "{left}");
        ensure!(ledger(fakes).is_err(), "something was recorded: {:?}", ledger(fakes));
        Ok(())
    })?;
    turn(report, fakes, &implementer, "it has Alondra run the tests", vec![call("spec_run", json!({"task_id": TASK, "interaction_id": "probata-spec-run"}))])?;
    wait(report, "their results are in `origin`, outside every branch", || {
        let held = ledger(fakes).unwrap_or_default();
        Ok((held.contains("part/unit.json").then_some(()), held))
    })?;
    wait(report, "it is told they ended, by the name of the tool it called", || {
        let inputs = fakes.received(&implementer.short)?;
        let told = inputs.iter().any(|input| input.text.contains("`spec_run`: exit 0"));
        Ok((told.then_some(()), format!("{:?}", inputs.last().map(|input| &input.text))))
    })?;
    report.step("the worktree has nothing to commit", || {
        let status = crate::fake::git(&implementer.cwd, &["status", "--porcelain"])?;
        ensure!(status.is_empty(), "the worktree has something to commit: {status}");
        Ok(())
    })?;
    turn(report, fakes, &implementer, "it says the work is ready", vec![call("ready_for_validation", json!({"task_id": TASK}))])?;

    let validator = next_node(report, fakes, TASK, &implementer.short, "a new validator takes the task")?;
    let added_up = |subject: &str| json!({"subject": subject, "check": "composition", "verdict": "met", "reasoning": "Its scenarios cover what the rule says", "nearest_wrong": "A refund larger than what was paid"});
    let judged = ["billing/refunds", "billing/partial-refunds", "ledger/entries", "shipping/parcels"].map(added_up);
    act(report, fakes, &validator, "the validator records what its rules add up to in one call", &[call("record_validation", json!({"task_id": TASK, "results": judged}))])?;
    let head = head(&validator)?;
    wait(report, "its delivery is refused while a person has not judged the refund sheet", || {
        let outcome = native::order(fakes, &validator, &Order { steps: vec![deliver(&head)], end_turn: false })?.pop().context("no outcome")?;
        ensure!(!outcome.ok, "the delivery was taken: {}", outcome.text);
        let settled = outcome.text.contains("validation_pending") && outcome.text.contains("billing/partial-refunds/sheet [look]");
        ensure!(settled || ["delivery_review_pending", "github_unreachable", "pr_mismatch", "pr_description_unreadable"].iter().any(|code| outcome.text.contains(code)), "{}", outcome.text);
        Ok((settled.then_some(()), outcome.text))
    })?;
    let ask = json!({"interaction_id": "judge-sheet", "scope": {"kind": "task", "task_id": TASK}, "recipient": {"kind": "user"}, "language": card_language(), "blocking": true, "judges": "billing/partial-refunds/sheet [look]",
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
    let (remote, away) = (fakes.remote(), fakes.remote().with_extension("away"));
    report.step("`origin` cannot be reached", || Ok(std::fs::rename(&remote, &away)?))?;
    report.step("the user says the rule holds", || user.press(holds["id"].as_str().unwrap_or_default(), holds["option_id"].as_str(), None))?;
    wait(report, "the validator is told Alondra writes it to the ledger itself", || {
        let inputs = fakes.received(&validator.short)?;
        let told = inputs.iter().any(|input| input.text.contains("writes it to the ledger itself"));
        Ok((told.then_some(()), format!("{:?}", inputs.last().map(|input| &input.text))))
    })?;
    wait(report, "Alondra could not write it", || {
        let log = std::fs::read_to_string(sandbox.dir.join("mac-1/alondrad.log"))?;
        Ok((log.contains("did not reach the ledger").then_some(()), String::new()))
    })?;
    report.step("`origin` is back, without the judgment", || {
        std::fs::rename(&away, &remote)?;
        let held = ledger(fakes)?;
        ensure!(!held.contains("sheet/look.json"), "{held}");
        Ok(())
    })?;
    let head = head(&validator)?;
    wait(report, "the same commit is delivered", || {
        let outcome = native::order(fakes, &validator, &Order { steps: vec![deliver(&head)], end_turn: false })?.pop().context("no outcome")?;
        if !outcome.ok && !["delivery_review_pending", "github_unreachable", "pr_description_unreadable"].iter().any(|code| outcome.text.contains(code)) {
            bail!("the delivery was refused: {}", outcome.text);
        }
        Ok((outcome.ok.then_some(()), outcome.text))
    })?;
    report.step("the delivery wrote the judgment to the ledger, once", || {
        let held = ledger(fakes)?;
        let path = held.lines().find(|path| path.ends_with("sheet/look.json")).with_context(|| format!("origin holds {held:?}"))?;
        let writes = crate::fake::git(&fakes.remote(), &["log", "--format=%h", "refs/probata/ledger", "--", path])?;
        ensure!(writes.lines().count() == 1, "it was written {writes:?}");
        Ok(())
    })?;
    let view = user.view("card:result-probata")?;
    report.snapshot("card-probata-delivery", &view)?;
    report.step("the card shows the rules it validated and offers the merge", || {
        ensure!(["14 of 14 scenarios validated", "14 de 14 escenarios validados"].iter().any(|shown| super::user::mentions(&view, shown)), "{view}");
        ensure!(user.action(&view, "merge:").is_some(), "no merge in {view}");
        Ok(())
    })
}

fn changed(report: &mut Report, fakes: &Fakes, user: &User, (author, plan, card): (Session, Plan, String)) -> Result<()> {
    let view = user.view(&format!("card:{card}"))?;
    let approve = user.action(&view, "accept:").with_context(|| format!("the card offers no «Approve»: {view}"))?;
    report.step("the user approves the plan and its specs", || user.press(approve["id"].as_str().unwrap_or_default(), None, None))?;
    report.step("the approval reaches the author", || plan.join().map_err(|_| anyhow::anyhow!("the order panicked"))?.map(drop))?;
    act(report, fakes, &author, "the author's turn ends", &[Step::EndOwnTurn])?;
    let implementer = next_node(report, fakes, TASK, &author.short, "a new implementer takes the task")?;
    turn(report, fakes, &implementer, "the implementer asks for a change to the approved specs", vec![call("request_spec_change", json!({"task_id": TASK, "reason": "Two refunds sent at once can pay more than the order took"}))])?;
    let drafter = next_node(report, fakes, TASK, &implementer.short, "the author takes the task back to draft the change")?;
    let (headline, why) = match card_language().as_str() {
        "es" => ("Dos devoluciones a la vez pagan una sola", "Hoy dos devoluciones enviadas a la vez pueden pagar más de lo cobrado."),
        _ => ("Two refunds at once pay only one", "Two refunds sent at once can pay more than the order took."),
    };
    act(report, fakes, &drafter, "the author drafts the change with its summary", &[call("propose_amendment", json!({
        "task_id": TASK, "amendment_id": "a1", "files": [{"path": PARTIAL, "text": format!("{PARTIAL_HEAD}{PART}{AT_ONCE}{SHEET}")}],
        "summary": {"headline": headline, "why": why, "language": card_language(), "blocks": [{"kind": "text", "text": why}]},
    }))])?;
    let card = wait(report, "the change waits in Inbox", || card_in_inbox(user, "spec-amendment-"))?;
    report.snapshot("card-probata-change", &user.view(&format!("card:{card}"))?)
}

pub fn run(report: &mut Report, sandbox: &Sandbox, fakes: &Fakes) {
    let Ok(user) = report.step("a phone pairs with Mac 1 with the account", || User::paired(sandbox, "probata", 1, false)) else {
        return;
    };
    let (mut plan, mut question) = (None, None);
    let named = |wanted: &str| std::env::var("JOURNEY_CASES").is_ok_and(|only| only.split(',').any(|case| case.trim() == wanted));
    if named("DEC") {
        report.case("DEC", "A decision the user accepts is kept beside the specs of its component", |report| decided(report, fakes, &user));
        return;
    }
    report.case("PRO1", "The plan of a project Probata reads carries its specs", |report| {
        plan = Some(planned(report, fakes, &user)?);
        Ok(())
    });
    if named("CHG") {
        report.case("CHG", "A change to the approved specs waits for the user", |report| changed(report, fakes, &user, plan.take().context("no plan waits")?));
        return;
    }
    report.case("PRO2", "Its tests are validated, and the rule a person judges is asked to the user before it can be delivered", |report| {
        question = Some(asked(report, sandbox, fakes, &user, plan.take().context("no plan waits")?)?);
        Ok(())
    });
    report.case("PRO3", "The user's answer is recorded and the commit they judged is delivered", |report| delivered(report, sandbox, fakes, &user, question.take().context("no judgment was asked")?));
}
