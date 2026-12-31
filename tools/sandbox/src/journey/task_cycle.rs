// implements: task-flow
//! A task's life over iroh: request, task, node, delivery, card, merge and close, and the
//! refusals Alondra owes on the way.
use anyhow::{Context, bail};
use serde_json::json;

use super::{Report, User, steps::*};
use crate::{
    fake::{Checks, Fakes, native::Session, script::Step},
    sandbox::Sandbox,
};

pub fn run(report: &mut Report, sandbox: &Sandbox, fakes: &Fakes) {
    let Ok(user) = report.step("a phone pairs with Mac 1 with the account", || User::paired(sandbox, "journey", 1, false)) else {
        return;
    };
    report.case("TC1", "A request becomes a task whose node delivers a PR; merging it closes the task", |report| {
        request(report, fakes, &user, &task_script("req-t1", "t-t1", "Add a greeting file"), "Add a greeting file")?;
        let node = launched(report, fakes, "t-t1")?;
        deliver_merge_close(report, fakes, &user, &node, "t-t1", 1)
    });
    report.case("TC2", "The node asks; the user answers on the card and the answer reaches the node", |report| {
        request(report, fakes, &user, &task_script("req-t2", "t-t2", "Name the greeting file"), "Name the greeting file")?;
        let node = launched(report, fakes, "t-t2")?;
        state(report, &user, "t-t2", WORKING)?;
        let ask = Step::Ask { id: "q-t2".into(), need: "Pick how to name the file".into(), options: vec!["Short name".into(), "Long name".into()] };
        act(report, fakes, &node, "the node asks with two options", &[ask])?;
        wait(report, "the question waits in Inbox", || {
            let inbox = user.inbox()?;
            Ok((inbox.iter().any(|id| id == "q-t2").then_some(()), format!("{inbox:?}")))
        })?;
        state(report, &user, "t-t2", "Needs you")?;
        wait(report, "the node's turn ends after it asked", || Ok((turn_ended(sandbox, "t-t2")?.then_some(()), "no turn end recorded".into())))?;
        report.step("no card says the node stopped without asking", || {
            if let Some(unheard) = user.inbox()?.into_iter().find(|id| id.starts_with("turn-ended-t-t2-")) {
                bail!("{unheard} says the node stopped without asking, though it asked");
            }
            Ok(())
        })?;
        let card = user.view("card:q-t2")?;
        report.snapshot("card-q-t2", &card)?;
        let option = user.action_labeled(&card, "Short name").context("the card offers no “Short name”")?;
        report.step("the user picks “Short name”", || {
            user.press(option["id"].as_str().unwrap_or_default(), option["option_id"].as_str(), None)
        })?;
        wait(report, "the answer reaches the node", || told(fakes, &node, "Short name"))?;
        state(report, &user, "t-t2", WORKING)?;
        report.step("the question leaves Inbox", || {
            let inbox = user.inbox()?;
            if inbox.iter().any(|id| id == "q-t2") {
                bail!("q-t2 is still in Inbox");
            }
            Ok(())
        })
    });
    report.case("TC3", "The user asks for changes; the node reworks, delivers again and the new head is merged", |report| {
        request(report, fakes, &user, &task_script("req-t3", "t-t3", "Add a farewell file"), "Add a farewell file")?;
        let node = launched(report, fakes, "t-t3")?;
        state(report, &user, "t-t3", WORKING)?;
        act(report, fakes, &node, "the node delivers PR #3", &Step::work(3, "farewell.txt"))?;
        let (first, view) = review_card(report, &user, &node)?;
        press(report, &user, &view, "changes:", None, Some("Say goodbye in Spanish too"), "the user asks for changes with a comment")?;
        let node = next_round(report, fakes, &node, "t-t3", "Say goodbye in Spanish too")?;
        state(report, &user, "t-t3", "Working")?;
        report.step("the first card leaves Inbox", || {
            if user.inbox()?.iter().any(|id| *id == first) {
                bail!("{first} is still in Inbox");
            }
            Ok(())
        })?;
        let rework = [
            Step::Commit { file: "farewell.txt".into(), text: "Goodbye. Adiós.\n".into() },
            Step::Push,
            Step::Deliver { need: "Review the farewell in two languages".into(), pr: Some(3), is_final: true, decided: vec![] },
        ];
        act(report, fakes, &node, "the node commits the change, pushes and delivers again", &rework)?;
        let (card, view) = review_card(report, &user, &node)?;
        if card == first {
            bail!("the second delivery reused the first card {first}");
        }
        let head = head(&node)?;
        press(report, &user, &view, "merge:", None, None, "the user merges the reworked PR")?;
        merged(report, fakes, 3, &head)?;
        closed(report, fakes, &user, &node, "t-t3", &card)
    });
    report.case("TC4", "The user cancels a working task; its node ends and the task is no longer in progress", |report| {
        request(report, fakes, &user, &task_script("req-t4", "t-t4", "Add a draft note"), "Add a draft note")?;
        let node = launched(report, fakes, "t-t4")?;
        state(report, &user, "t-t4", WORKING)?;
        let opened = [
            Step::Commit { file: "note.txt".into(), text: "note\n".into() },
            Step::Push,
            Step::OpenPr { number: 4, draft: false, checks: Checks::Success },
            Step::RegisterPr { number: 4 },
        ];
        act(report, fakes, &node, "the node opens and registers PR #4", &opened)?;
        report.snapshot("task-t-t4", &user.view("task:t-t4")?)?;
        cancel(report, &user, "t-t4")?;
        state(report, &user, "t-t4", CANCELLED)?;
        ended(report, fakes, &user, &node)
    });
    report.case("TC5", "Closing a delivered PR without merging closes it on GitHub", |report| {
        request(report, fakes, &user, &task_script("req-t5", "t-t5", "Add an unwanted file"), "Add an unwanted file")?;
        let node = launched(report, fakes, "t-t5")?;
        state(report, &user, "t-t5", WORKING)?;
        act(report, fakes, &node, "the node delivers PR #5", &Step::work(5, "unwanted.txt"))?;
        let (card, view) = review_card(report, &user, &node)?;
        press(report, &user, &view, "close_unmerged:", None, None, "the user closes PR #5 without merging")?;
        wait(report, "Alondra closes PR #5 on GitHub", || {
            let pr = fakes.pr(5)?.context("no PR 5")?;
            Ok(((pr.state == "CLOSED").then_some(()), pr.state))
        })?;
        wait(report, "the card leaves Inbox", || {
            let inbox = user.inbox()?;
            Ok((inbox.iter().all(|id| *id != card).then_some(()), format!("{inbox:?}")))
        })
    });
    report.case("TC6", "A node that stops is Alondra's to fix: three stops in a row wake it, the next goes to the orchestrator, which cannot close the task and tells the node what to do; no card ever asks the user", |report| {
        request(report, fakes, &user, &task_script("req-t6", "t-t6", "Tidy the greeting file"), "Tidy the greeting file")?;
        let node = launched(report, fakes, "t-t6")?;
        state(report, &user, "t-t6", WORKING)?;
        let speak = |said: &str| [Step::Speak { said: said.into(), behind: None, listed: None }];
        let no_card = |report: &mut Report, when: &str| report.step(&format!("no card asks the user {when}"), || {
            if let Some(card) = user.inbox()?.into_iter().find(|id| id.starts_with("turn-ended-t-t6-") || id.starts_with("stalled-t-t6-")) {
                bail!("{card} asks the user {when}");
            }
            Ok(())
        });
        let woken = [("first", "Your turn ended without a result"), ("second", "This is reminder 2 of 3"), ("third", "This is reminder 3 of 3")];
        for (which, told_text) in woken {
            act(report, fakes, &node, &format!("the node ends its turn without delivering or asking, the {which} time"), &speak("I looked at the file."))?;
            wait(report, &format!("Alondra wakes the node after the {which} stop"), || told(fakes, &node, told_text))?;
            no_card(report, &format!("after the {which} stop"))?;
            state(report, &user, "t-t6", WORKING)?;
        }
        let orchestrator = fakes.dir.join("orchestrator");
        report.step("the orchestrator will try to close the task, then tell the node what to do", || {
            std::fs::create_dir_all(&orchestrator)?;
            std::fs::write(orchestrator.join("stall.json"), json!([
                {"kind": "close", "text": "The greeting file was read; nothing was renamed."},
                {"kind": "instruct", "text": "Rename greeting.txt to hello.txt and present it with present_result"},
            ]).to_string())?;
            Ok(())
        })?;
        act(report, fakes, &node, "the node stops a fourth time", &speak("Still looking."))?;
        wait(report, "the orchestrator's instruction reaches the node", || told(fakes, &node, "Rename greeting.txt to hello.txt"))?;
        report.step("closing the stopped node's task was refused", || {
            let actions = fakes.orchestrator_actions()?;
            let close = actions.iter().find(|action| action["arguments"]["outcome"]["kind"] == "close").context("no close was tried")?;
            anyhow::ensure!(close["refused"] == true && close.to_string().contains("must be one of instruct"), "{close}");
            Ok(())
        })?;
        no_card(report, "after the fourth stop")?;
        state(report, &user, "t-t6", WORKING)?;
        cancel(report, &user, "t-t6")?;
        ended(report, fakes, &user, &node)
    });
    report.case("TC7", "A node's suggestion the orchestrator leaves unsettled comes back to it once, at once, and when that batch ends unsettled too Alondra discards it and tells the node; no clock waits and no card asks the user", |report| {
        request(report, fakes, &user, &task_script("req-t7", "t-t7", "Sort the greeting file"), "Sort the greeting file")?;
        let node = launched(report, fakes, "t-t7")?;
        state(report, &user, "t-t7", WORKING)?;
        let suggest = Step::Call { tool: "suggest".into(), arguments: json!({
            "interaction_id": "s-t7", "scope": {"kind": "task", "task_id": "t-t7"},
            "what": "The README names the old greeting file", "where": "README.md:1", "why_not_mine": "This task only sorts the greeting file",
        }) };
        act(report, fakes, &node, "the node suggests something outside its task and goes on", &[suggest])?;
        let batches = fakes.dir.join("orchestrator").join("batches.jsonl");
        let reminders = || -> usize {
            let text = std::fs::read_to_string(&batches).unwrap_or_default();
            text.lines().filter(|line| line.contains("Reminder: suggestion s-t7")).count()
        };
        wait(report, "the batch that left the suggestion unsettled is followed at once by one that reminds of it", || {
            let seen = reminders();
            Ok(((seen > 0).then_some(()), format!("{seen} reminders")))
        })?;
        wait(report, "when that batch ends unsettled too, Alondra discards it and the node hears why", || told(fakes, &node, "so Alondra discarded it"))?;
        report.step("the orchestrator was reminded once", || {
            anyhow::ensure!(reminders() == 1, "{} reminders", reminders());
            Ok(())
        })?;
        report.step("no card asks the user about the suggestion", || {
            if let Some(card) = user.inbox()?.into_iter().find(|id| id.contains("s-t7")) {
                bail!("{card} asks the user");
            }
            Ok(())
        })?;
        cancel(report, &user, "t-t7")?;
        state(report, &user, "t-t7", CANCELLED)?;
        ended(report, fakes, &user, &node)
    });
    report.case("TC8", "The orchestrator's batches resume one conversation, and a new one starts, told why, once the old one reached its size limit", |report| {
        let orchestrator = fakes.dir.join("orchestrator");
        let batch_of = |request: &str| -> anyhow::Result<Option<serde_json::Value>> {
            let text = std::fs::read_to_string(orchestrator.join("batches.jsonl")).unwrap_or_default();
            Ok(text.lines().filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                .filter(|batch| batch["prompt"].as_str().is_some_and(|prompt| prompt.contains(&format!("Request {request}")))).last())
        };
        let answered = |report: &mut Report, request: &str| -> anyhow::Result<serde_json::Value> {
            let script = crate::fake::script::RequestScript { request_id: request.into(), tasks: vec![], answer: Some(format!("{request} needs no task")),
                headline: None, title: None, summary: None };
            super::steps::request(report, fakes, &user, &script, &format!("Answer {request}"))?;
            wait(report, &format!("a batch of the orchestrator reads {request}"), || {
                let batch = batch_of(request)?;
                let seen = format!("{batch:?}");
                Ok((batch, seen))
            })
        };
        let first = answered(report, "req-t8a")?;
        let second = answered(report, "req-t8b")?;
        report.step("the second batch resumes the conversation of the first", || {
            anyhow::ensure!(second["session"] == first["session"] && second["resumed"] == true, "{first} / {second}");
            Ok(())
        })?;
        report.step("the orchestrator's conversation reaches its size limit", || {
            std::fs::write(orchestrator.join("tokens"), "150000").map_err(Into::into)
        })?;
        answered(report, "req-t8c")?;
        report.step("the new conversation is small again", || std::fs::write(orchestrator.join("tokens"), "25").map_err(Into::into))?;
        let fresh = answered(report, "req-t8d")?;
        report.step("the batch after the limit starts a new conversation and is told why", || {
            let text = std::fs::read_to_string(orchestrator.join("batches.jsonl"))?;
            let batches: Vec<serde_json::Value> = text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
            let after = batches.iter().position(|batch| batch["at"] == second["at"]).context("the second batch is not recorded")?;
            let new = after + batches[after..].iter().position(|batch| batch["resumed"] == false).context("no new conversation started")?;
            let prompt = batches[new]["prompt"].as_str().unwrap_or_default();
            anyhow::ensure!(batches[new - 1]["session"] == first["session"], "the batch that reached the limit still resumes the old one: {}", batches[new - 1]);
            anyhow::ensure!(prompt.contains("THIS IS A NEW CONVERSATION") && prompt.contains("reached its size limit"), "{prompt}");
            anyhow::ensure!(fresh["session"] != first["session"], "{fresh}");
            Ok(())
        })
    });
    report.case("F1", "A final delivery with an uncommitted file is refused, naming the file", |report| {
        request(report, fakes, &user, &task_script("req-f1", "t-f1", "Add a scratch-free file"), "Add a scratch-free file")?;
        let node = launched(report, fakes, "t-f1")?;
        state(report, &user, "t-f1", WORKING)?;
        let mut work = Step::work(11, "clean.txt");
        let deliver = work.pop().expect("work ends with a delivery");
        act(report, fakes, &node, "the node opens and registers PR #11", &work)?;
        act(report, fakes, &node, "the node leaves scratch.txt uncommitted", &[Step::Dirty { file: "scratch.txt".into() }])?;
        refused(report, fakes, &node, "Alondra refuses the final delivery and names scratch.txt", &deliver, "scratch.txt")?;
        report.step("no review card appears", || {
            let prefix = format!("result-{}-", node.short);
            if user.inbox()?.iter().any(|id| id.starts_with(&prefix)) {
                bail!("a review card appeared for the refused delivery");
            }
            Ok(())
        })?;
        let fix = [Step::Commit { file: "scratch.txt".into(), text: "kept on purpose\n".into() }, Step::Push, deliver];
        act(report, fakes, &node, "the node commits the file, pushes and delivers again", &fix)?;
        review_card(report, &user, &node).map(drop)
    });
    report.case("F2", "A final delivery of a draft PR is refused", |report| {
        request(report, fakes, &user, &task_script("req-f2", "t-f2", "Add a draft file"), "Add a draft file")?;
        let node = launched(report, fakes, "t-f2")?;
        state(report, &user, "t-f2", WORKING)?;
        let opened = [
            Step::Commit { file: "draft.txt".into(), text: "draft\n".into() },
            Step::Push,
            Step::OpenPr { number: 12, draft: true, checks: Checks::Success },
            Step::RegisterPr { number: 12 },
        ];
        act(report, fakes, &node, "the node opens PR #12 as a draft and registers it", &opened)?;
        let deliver = Step::Deliver { need: "Review the draft".into(), pr: Some(12), is_final: true, decided: vec![] };
        refused(report, fakes, &node, "Alondra refuses the final delivery of the draft", &deliver, "draft").map(drop)
    });
    report.case("F3", "A required check in red refuses the delivery; one that turns red before the merge sends the PR back to the node, and the fixed head is merged", |report| {
        request(report, fakes, &user, &task_script("req-f3", "t-f3", "Add a checked file"), "Add a checked file")?;
        let node = launched(report, fakes, "t-f3")?;
        state(report, &user, "t-f3", WORKING)?;
        report.step("main requires the build check", || fakes.require_checks("main", &["build"]))?;
        let mut work = Step::work(13, "checked.txt");
        let deliver = work.pop().expect("work ends with a delivery");
        work[2] = Step::OpenPr { number: 13, draft: false, checks: Checks::Failure };
        act(report, fakes, &node, "the node opens and registers PR #13, whose build fails", &work)?;
        refused(report, fakes, &node, "Alondra refuses the delivery and names the failed check", &deliver, "required checks fail: build")?;
        let set = |checks: Checks| fakes.update_pr(13, |pr| {
            if let Some(pr) = pr {
                pr.checks = checks;
            }
        });
        report.step("the build passes", || set(Checks::Success))?;
        act(report, fakes, &node, "the node delivers PR #13", &[deliver])?;
        let (first, view) = review_card(report, &user, &node)?;
        report.step("the build fails again", || set(Checks::Failure))?;
        press(report, &user, &view, "merge:", None, None, "the user merges PR #13")?;
        let node = next_round(report, fakes, &node, "t-f3", "build")?;
        report.step("nothing was merged", || {
            let pr = fakes.pr(13)?.context("no PR 13")?;
            if pr.state != "OPEN" {
                bail!("PR #13 is {}", pr.state);
            }
            Ok(())
        })?;
        wait(report, "the task says it couldn't merge", || {
            let view = user.view("task:t-f3")?.to_string();
            Ok((view.contains("Couldn't merge").then_some(()), view))
        })?;
        report.step("the build passes", || set(Checks::Success))?;
        let fix = [
            Step::Commit { file: "checked.txt".into(), text: "fixed\n".into() },
            Step::Push,
            Step::Deliver { need: "Review the fixed file".into(), pr: Some(13), is_final: true, decided: vec![] },
        ];
        act(report, fakes, &node, "the node fixes it, pushes a new head and delivers again", &fix)?;
        let (card, view) = review_card(report, &user, &node)?;
        if card == first {
            bail!("the second delivery reused the first card {first}");
        }
        let head = head(&node)?;
        press(report, &user, &view, "merge:", None, None, "the user merges the fixed PR")?;
        merged(report, fakes, 13, &head)?;
        report.step("main requires no check again", || fakes.require_checks("main", &[]))
    });
    report.case("F6", "A required check that fails on a PR the node has not presented reaches the node", |report| {
        request(report, fakes, &user, &task_script("req-f6", "t-f6", "Add a red file"), "Add a red file")?;
        let node = launched(report, fakes, "t-f6")?;
        state(report, &user, "t-f6", WORKING)?;
        report.step("main requires the build check", || fakes.require_checks("main", &["build"]))?;
        let opened = [
            Step::Commit { file: "red.txt".into(), text: "red\n".into() },
            Step::Push,
            Step::OpenPr { number: 17, draft: false, checks: Checks::Failure },
            Step::RegisterPr { number: 17 },
        ];
        act(report, fakes, &node, "the node opens PR #17, whose build fails, and registers it", &opened)?;
        let pushed = head(&node)?;
        wait(report, "Alondra records that the checks of PR #17 ended", || {
            let seen = count(sandbox, &format!("pr_checks WHERE head='{pushed}' AND checks LIKE '%\"finished\"%'"))?;
            Ok(((seen > 0).then_some(()), format!("{seen} records")))
        })?;
        act(report, fakes, &node, "the node ends its turn to wait for CI", &[Step::Speak { said: "CI is running.".into(), behind: None, listed: None }])?;
        wait(report, "the node hears that the required check failed", || told(fakes, &node, "failed on"))?;
        report.step("the news names the PR and the check", || {
            let inputs = fakes.received(&node.short)?;
            anyhow::ensure!(inputs.iter().any(|input| input.text.contains("sandbox/repo#17 failed on") && input.text.contains(": build. Fix them and push.")),
                "{:?}", inputs.last().map(|input| &input.text));
            Ok(())
        })?;
        report.step("main requires no check again", || fakes.require_checks("main", &[]))?;
        cancel(report, &user, "t-f6")?;
        ended(report, fakes, &user, &node)
    });
    report.case("F4", "A task owns every PR its node opens, and its delivery carries both", |report| {
        request(report, fakes, &user, &task_script("req-f4", "t-f4", "Add two PRs"), "Add two PRs")?;
        let node = launched(report, fakes, "t-f4")?;
        state(report, &user, "t-f4", WORKING)?;
        let mut work = Step::work(14, "one.txt");
        let deliver = work.pop().expect("work ends with a delivery");
        act(report, fakes, &node, "the node opens and registers PR #14", &work)?;
        act(report, fakes, &node, "the node opens and registers PR #15 for the same task", &[
            Step::OpenPr { number: 15, draft: false, checks: Checks::Success },
            Step::RegisterPr { number: 15 },
        ])?;
        act(report, fakes, &node, "the node delivers its PRs", &[deliver])?;
        wait(report, "the delivery reaches Inbox as one card for PR #14 and one for PR #15", || {
            let inbox = user.inbox()?;
            let both = ["#14", "#15"].iter().all(|number| inbox.iter().any(|id| id.ends_with(number)));
            Ok((both.then_some(()), format!("{inbox:?}")))
        })
    });
    report.case("F5", "A final delivery whose git is slower than Alondra answers within is told to send it again, and the same id brings the card", |report| {
        request(report, fakes, &user, &task_script("req-f5", "t-f5", "Add a slow file"), "Add a slow file")?;
        let node = launched(report, fakes, "t-f5")?;
        state(report, &user, "t-f5", WORKING)?;
        let mut work = Step::work(16, "slow.txt");
        let deliver = work.pop().expect("work ends with a delivery");
        act(report, fakes, &node, "the node opens and registers PR #16", &work)?;
        report.step("git status in the node's worktree takes 5 s, longer than Alondra answers within", || slow_status(sandbox, &node.cwd, 5))?;
        act(report, fakes, &node, "the node delivers, hears that Alondra is still checking, and sends the same delivery again", &[deliver])?;
        review_card(report, &user, &node)?;
        report.step("Alondra's log shows each step of the delivery and the answer that it was still checking", || {
            let log = std::fs::read_to_string(sandbox.dir.join("mac-1/alondrad.log"))?;
            for said in ["of t-f5: checking the worktree with git took", "answered delivery_review_pending after", "of t-f5: stored,"] {
                anyhow::ensure!(log.contains(said), "the log does not say “{said}”");
            }
            Ok(())
        })
    });
}

/// Cancels `task` from its screen, pressing again when it changed under the user, as a person does.
fn cancel(report: &mut Report, user: &User, task: &str) -> anyhow::Result<()> {
    wait(report, "the user cancels the task", || {
        let view = user.view(&format!("task:{task}"))?;
        let action = user.action(&view, "cancel:").context("the task offers no cancel")?;
        let pressed = user.press(action["id"].as_str().context("action id")?, action["option_id"].as_str(), None);
        match pressed {
            Ok(_) => Ok((Some(()), String::new())),
            Err(error) if error.to_string().contains("no_longer_available") => Ok((None, error.to_string())),
            Err(error) => Err(error),
        }
    })
}

/// The session Alondra starts for the next round of `task`, once it was told `text`.
fn next_round(report: &mut Report, fakes: &Fakes, before: &Session, task: &str, text: &str) -> anyhow::Result<Session> {
    wait(report, &format!("a new session of {task} hears “{text}”"), || {
        let session = fakes.session_of(task)?.filter(|session| session.short != before.short && session.running() && session.capability().is_some());
        let (heard, seen) = match &session {
            Some(session) => told(fakes, session, text)?,
            None => (None, format!("no new session; the first {:?}", told(fakes, before, text)?.1)),
        };
        Ok((session.filter(|_| heard.is_some()), seen))
    })
}

/// Makes `git status` in `worktree` take `seconds`: git asks a file-system monitor hook, kept in
/// the sandbox outside the worktree, that sleeps before it answers.
fn slow_status(sandbox: &Sandbox, worktree: &std::path::Path, seconds: u32) -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let hook = sandbox.dir.join("slow-fsmonitor");
    std::fs::write(&hook, format!("#!/bin/sh\nsleep {seconds}\nexit 1\n"))?;
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755))?;
    let config = |args: &[&std::ffi::OsStr]| -> anyhow::Result<()> {
        let out = std::process::Command::new("git").arg("-C").arg(worktree).arg("config").args(args).output().context("git")?;
        anyhow::ensure!(out.status.success(), "git config: {}", String::from_utf8_lossy(&out.stderr));
        Ok(())
    };
    config(&["extensions.worktreeConfig".as_ref(), "true".as_ref()])?;
    config(&["--worktree".as_ref(), "core.fsmonitor".as_ref(), hook.as_os_str()])
}

/// Whether the lifecycle of `task` on Mac 1 recorded the end of a turn.
fn turn_ended(sandbox: &Sandbox, task: &str) -> anyhow::Result<bool> {
    Ok(count(sandbox, &format!("lifecycle_events WHERE task_id='{task}' AND event LIKE '%\"turn_ended\"%'"))? > 0)
}

/// How many rows of Mac 1's store `from` matches, a table with its condition.
fn count(sandbox: &Sandbox, from: &str) -> anyhow::Result<u64> {
    let output = std::process::Command::new("sqlite3")
        .arg("-readonly")
        .arg(sandbox.dir.join("mac-1/domain.db"))
        .arg(format!("SELECT count(*) FROM {from}"))
        .output()
        .context("sqlite3")?;
    anyhow::ensure!(output.status.success(), "sqlite3: {}", String::from_utf8_lossy(&output.stderr));
    Ok(String::from_utf8_lossy(&output.stdout).trim().parse()?)
}
