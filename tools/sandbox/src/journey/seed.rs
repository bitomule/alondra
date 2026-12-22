// implements: tui-images
//! A varied world for the tester agent to look at: tasks in every state a user meets, a node whose
//! session closed, a Mac 2 with work of its own, and a pairing request waiting on Mac 1.
use anyhow::{Result, bail};

use super::{Report, User, steps::*};
use crate::{
    fake::{
        Checks, Fakes,
        script::{RequestScript, Step, TaskScript},
    },
    phone::Phone,
    sandbox::Sandbox,
};

/// How many times Alondra hands a stopped node its turn back before the next stop is a case for the
/// orchestrator (`EMPTY_TURN_WAKES`).
const WAKES_BEFORE_THE_CASE: u32 = 3;

fn reworking(request: &str, task: &str, title: &str, pr: u64, file: &str) -> RequestScript {
    let mut script = task_script(request, task, title);
    script.tasks[0].on_feedback = vec![
        Step::Commit { file: file.into(), text: "reworked after the review\n".into() },
        Step::Push,
        Step::Deliver { need: format!("Review the reworked {file}"), pr: Some(pr), is_final: true },
    ];
    script
}

/// The files a card carries, copied into Mac 1's files folder the way a node registers them.
fn attachments(sandbox: &Sandbox) -> Result<serde_json::Value> {
    let files: [(&str, &[u8]); 2] = [
        ("onboarding.png", include_bytes!("../../fixtures/onboarding.png")),
        ("onboarding.mp4", include_bytes!("../../fixtures/onboarding.mp4")),
    ];
    let home = sandbox.mac(1)?.mac.home;
    std::fs::create_dir_all(home.join("files"))?;
    let mut registered = Vec::new();
    for (name, bytes) in files {
        std::fs::write(home.join("files").join(name), bytes)?;
        registered.push(serde_json::json!({
            "id": name, "name": name, "bytes": bytes.len(), "content_reference": format!("files/{name}"),
            "content_digest": crate::sandbox::hex(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref()),
        }));
    }
    Ok(registered.into())
}

/// The body of a delivery whose screenshots table the apps and the TUI draw: an invented recipe
/// app, light and dark in two languages, each image stored in Mac 1's files folder by its digest.
fn screenshots(sandbox: &Sandbox) -> Result<String> {
    let files: [(&str, &[u8]); 4] = [
        ("es-claro.png", include_bytes!("../../fixtures/screens/recipes-es-light.png")),
        ("es-oscuro.png", include_bytes!("../../fixtures/screens/recipes-es-dark.png")),
        ("en-claro.png", include_bytes!("../../fixtures/screens/recipes-en-light.png")),
        ("en-oscuro.png", include_bytes!("../../fixtures/screens/recipes-en-dark.png")),
    ];
    let images = sandbox.mac(1)?.mac.home.join("files/images");
    std::fs::create_dir_all(&images)?;
    let mut cells = Vec::new();
    for (name, bytes) in files {
        let digest = crate::sandbox::hex(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref());
        std::fs::write(images.join(format!("{digest}.png")), bytes)?;
        cells.push(format!("![{name}](/files?path=files/images/{digest}.png)"));
    }
    Ok(format!(
        "The recipe list now follows the system appearance.\n\n| Language | Light | Dark |\n|---|---|---|\n| es | {} | {} |\n| en | {} | {} |\n\nBoth languages fit without cut text.",
        cells[0], cells[1], cells[2], cells[3]
    ))
}

pub(super) fn outcome_card(report: &mut Report, user: &User, id: &str, what: &str) -> Result<()> {
    wait(report, what, || {
        let (card, seen) = card_in_inbox(user, id)?;
        Ok((card.filter(|card| card == id).map(drop), seen))
    })
}

/// A stack: a task with its own pull request and a task that waits for it.
pub fn stack(sandbox: &Sandbox) -> Result<()> {
    let fakes = Fakes::open(&sandbox.dir)?;
    let mut report = Report::new(sandbox.dir.join("seed"))?;
    let user = User::paired(sandbox, "seed", 1, false)?;
    report.case("stack", "A task with a pull request and a task stacked on it", |report| {
        request(report, &fakes, &user, &task_script("req-base", "t-stack-base", "Add the export screen"), "Add the export screen")?;
        let base = launched(report, &fakes, "t-stack-base")?;
        state(report, &user, "t-stack-base", WORKING)?;
        act(report, &fakes, &base, "the node opens and registers PR #54", &[
            Step::Commit { file: "export.txt".into(), text: "export screen\n".into() },
            Step::Push,
            Step::OpenPr { number: 54, draft: false, checks: Checks::Success },
            Step::RegisterPr { number: 54 },
        ])?;
        let mut top = task_script("req-top", "t-stack-top", "Add the export button to the toolbar");
        top.tasks[0].dependencies = vec!["t-stack-base".into()];
        request(report, &fakes, &user, &top, "Add the export button to the toolbar")?;
        wait(report, "the orchestrator creates t-stack-top, which waits for t-stack-base", || {
            let seen = user.task_state("t-stack-top").unwrap_or_default();
            Ok(((seen == "Waiting").then_some(()), seen))
        })
    });
    let summary = std::fs::read_to_string(sandbox.dir.join("seed/journeys.md"))?;
    if summary.contains("❌") {
        bail!("seeding failed:\n{summary}");
    }
    println!("Seeded: a working task with PR #54 and a task waiting for it.");
    Ok(())
}

pub fn run(sandbox: &Sandbox) -> Result<()> {
    let fakes = Fakes::open(&sandbox.dir)?;
    let mut report = Report::new(sandbox.dir.join("seed"))?;
    let user = User::paired(sandbox, "seed", 1, false)?;
    report.case("seed", "A world to explore", |report| {
        let mut working = task_script("req-working", "t-working", "Write the release notes");
        working.tasks[0].on_start = vec![Step::Speak {
            said: "Drafting the release notes while the checks run".into(), behind: Some("make test".into()), listed: Some("working".into()),
        }];
        request(report, &fakes, &user, &working, "Write the release notes")?;
        launched(report, &fakes, "t-working")?;
        state(report, &user, "t-working", "Working")?;

        let mut follow_up = task_script("req-follow-up", "t-follow-up", "Announce the release on the blog");
        follow_up.tasks[0].dependencies = vec!["t-working".into()];
        request(report, &fakes, &user, &follow_up, "Announce the release on the blog")?;
        wait(report, "the orchestrator creates t-follow-up, which waits for t-working", || {
            let seen = user.task_state("t-follow-up").unwrap_or_default();
            Ok(((seen == "Waiting").then_some(()), seen))
        })?;

        request(report, &fakes, &user, &task_script("req-question", "t-question", "Choose a name for the CLI flag"), "Choose a name for the CLI flag")?;
        let asking = launched(report, &fakes, "t-question")?;
        state(report, &user, "t-question", WORKING)?;
        let ask = Step::Ask { id: "q-flag".into(), need: "Pick the name of the new flag".into(), options: vec!["--quiet".into(), "--silent".into()] };
        act(report, &fakes, &asking, "the node asks", &[ask])?;

        request(report, &fakes, &user, &task_script("req-attachments", "t-attachments", "Redesign the onboarding screen"), "Redesign the onboarding screen")?;
        let designing = launched(report, &fakes, "t-attachments")?;
        state(report, &user, "t-attachments", WORKING)?;
        let ask_with_files = Step::Call { tool: "ask".into(), arguments: serde_json::json!({
            "interaction_id": "q-onboarding", "language": crate::sandbox::card_language(), "scope": {"kind": "task", "task_id": "t-attachments"}, "recipient": {"kind": "user"}, "blocking": true,
            "title": "Onboarding screen", "need": "Choose the onboarding screen to ship",
            "why": "The screenshot and the recording show the new screen; the old one stays until you pick.",
            "options": [
                {"id": "new", "label": "Ship the new screen", "description": "The new onboarding replaces the old one in the next release"},
                {"id": "old", "label": "Keep the current one", "description": "Nothing changes; the new design is archived"},
            ],
            "recommended": "new",
            "attachments": attachments(sandbox)?,
        }) };
        act(report, &fakes, &designing, "the node asks with a screenshot and a recording", &[ask_with_files])?;

        request(report, &fakes, &user, &task_script("req-documents", "t-documents", "Research how other apps index a library"), "Research how other apps index a library")?;
        let researching = launched(report, &fakes, "t-documents")?;
        state(report, &user, "t-documents", WORKING)?;
        let documents = [
            Step::Commit { file: "research-competitors.md".into(), text: "# How other apps index a library\n\n## Photos\n\nIndexes overnight while charging.\n\n## Lightroom\n\nIndexes on import.\n".into() },
            Step::Commit { file: "research-measurements.md".into(), text: "# Measurements\n\n| Library | Time |\n|---|---|\n| 10 000 photos | 4 min |\n".into() },
            Step::Call { tool: "ask".into(), arguments: serde_json::json!({
                "interaction_id": "q-documents", "language": crate::sandbox::card_language(), "scope": {"kind": "task", "task_id": "t-documents"}, "recipient": {"kind": "user"}, "blocking": true,
                "title": "Whole-library indexing",
                "need": "Choose how Redraft indexes the whole library",
                "why": "The research found two ways other apps do it; the index starts once you pick one.",
                "options": [
                    {"id": "overnight", "label": "Overnight while charging", "description": "Like Photos: no cost while you use the iPhone, done in a night"},
                    {"id": "import", "label": "On import", "description": "Like Lightroom: each new photo is indexed at once"},
                ],
                "recommended": "overnight",
                "content": {"kind": "report", "body": "## Summary\n\n- **Viable.** Every photo keeps a 360 px copy on the iPhone.\n- How other apps do it: research-competitors.md\n- Measurements: research-measurements.md"},
            }) },
        ];
        act(report, &fakes, &researching, "the node asks with the two documents it cites", &documents)?;

        request(report, &fakes, &user, &task_script("req-plan", "t-plan", "Create two design skills"), "Create two design skills")?;
        let planning = launched(report, &fakes, "t-plan")?;
        state(report, &user, "t-plan", WORKING)?;
        let plan = Step::Call { tool: "present_result".into(), arguments: serde_json::json!({
            "task_id": "t-plan", "interaction_id": "result-design-skills", "language": crate::sandbox::card_language(),
            "title": "Plan: two design skills", "need": "Review the plan",
            "targets": [{"kind": "text", "text": "Design skills proposal"}], "is_final": true,
            "content": {"kind": "report", "body": "Web and native design guidance will live in separate skills."},
            "plan": "Separate web and native design guidance.\n\n- [ ] Write the web design skill\n- [ ] Write the native design skill",
        }) };
        act(report, &fakes, &planning, "the node proposes a plan with a separate title and content", &[plan])?;
        outcome_card(report, &user, "result-design-skills", "the design plan is ready to review")?;

        request(report, &fakes, &user, &task_script("req-secret", "t-secret", "Run the payments test against Stripe"), "Run the payments test against Stripe")?;
        let secret = launched(report, &fakes, "t-secret")?;
        state(report, &user, "t-secret", WORKING)?;
        let ask_secret = Step::Call { tool: "request_input".into(), arguments: serde_json::json!({
            "scope": {"kind": "task", "task_id": "t-secret"}, "interaction_id": "q-stripe-key", "language": crate::sandbox::card_language(), "title": "Stripe test key", "need": "Send the Stripe test key", "why": "The payments test calls Stripe with it",
            "recipient": {"kind": "user"}, "kind": "secret", "blocking": false, "destination": {"file": ".env", "variable": "STRIPE_KEY"},
        }) };
        act(report, &fakes, &secret, "the node asks for a secret that goes to .env", &[ask_secret])?;

        request(report, &fakes, &user, &task_script("req-two-prs", "t-two-prs", "Fix the phone menu on the site"), "Fix the phone menu on the site")?;
        let fixing = launched(report, &fakes, "t-two-prs")?;
        state(report, &user, "t-two-prs", WORKING)?;
        act(report, &fakes, &fixing, "the node opens two PRs, registers the one it delivers and delivers it", &[
            Step::Commit { file: "menu.css".into(), text: "nav { background: #111; }\n".into() },
            Step::Push,
            Step::OpenPr { number: 51, draft: false, checks: Checks::Success },
            Step::Branch { name: "site-menu".into() },
            Step::Commit { file: "site-menu.css".into(), text: "nav a { color: #fff; }\n".into() },
            Step::Push,
            Step::OpenPr { number: 52, draft: false, checks: Checks::Success },
            Step::RegisterPr { number: 52 },
            Step::Deliver { need: "Review the phone menu fix".into(), pr: Some(52), is_final: true },
        ])?;

        request(report, &fakes, &user, &reworking("req-review", "t-review", "Add a greeting file", 41, "greeting.txt"), "Add a greeting file")?;
        let reviewing = launched(report, &fakes, "t-review")?;
        state(report, &user, "t-review", WORKING)?;
        act(report, &fakes, &reviewing, "the node delivers PR #41", &Step::work(41, "greeting.txt"))?;
        review_card(report, &user, &reviewing)?;

        let reviews = [
            ("failing", "Add the onboarding screen", 45, "onboarding.txt", Checks::Mixed),
            ("running", "Cache the avatars", 46, "avatars.txt", Checks::Running),
            ("no-ci", "Document the config file", 47, "config.txt", Checks::None),
            ("conflicts", "Rename the settings keys", 48, "settings.txt", Checks::Success),
        ];
        for (slug, title, number, file, checks) in reviews {
            let task = format!("t-pr-{slug}");
            request(report, &fakes, &user, &reworking(&format!("req-pr-{slug}"), &task, title, number, file), title)?;
            let node = launched(report, &fakes, &task)?;
            state(report, &user, &task, WORKING)?;
            act(report, &fakes, &node, &format!("the node delivers PR #{number}"), &Step::work_checked(number, file, checks))?;
            review_card(report, &user, &node)?;
        }
        fakes.update_pr(48, |pr| {
            if let Some(pr) = pr {
                pr.conflicts = true;
            }
        })?;

        let unpresented = [
            ("unpresented", "Validate the ignored parent folder", 49, "ignored-parent.txt", Checks::Mixed, false),
            ("unpresented-green", "Trim the release notes", 50, "release-notes.txt", Checks::Success, false),
            ("unpresented-conflicts", "Rename the cache folder", 53, "cache.txt", Checks::Success, true),
        ];
        for (slug, title, number, file, checks, conflicts) in unpresented {
            let task = format!("t-pr-{slug}");
            request(report, &fakes, &user, &task_script(&format!("req-pr-{slug}"), &task, title), title)?;
            let node = launched(report, &fakes, &task)?;
            state(report, &user, &task, WORKING)?;
            report.step(&format!("the orchestrator will close {task} once its node keeps stopping"), || {
                let orchestrator = fakes.dir.join("orchestrator");
                std::fs::create_dir_all(&orchestrator)?;
                let result = format!("The fix and its test are in PR #{number}.");
                std::fs::write(orchestrator.join("stall.json"), serde_json::json!({"kind": "close", "result": result}).to_string())?;
                Ok(())
            })?;
            let mut opens = Step::work_checked(number, file, checks);
            opens.pop();
            opens.push(Step::Speak { said: format!("The fix is in PR #{number}."), behind: None, listed: None });
            act(report, &fakes, &node, &format!("the node opens PR #{number} and stops without presenting it"), &opens)?;
            if conflicts {
                fakes.update_pr(number, |pr| {
                    if let Some(pr) = pr {
                        pr.conflicts = true;
                    }
                })?;
            }
            wait(report, &format!("Alondra wakes the node to present PR #{number}"), || told(&fakes, &node, &format!("#{number}")))?;
            for stop in 2..=WAKES_BEFORE_THE_CASE + 1 {
                let before = fakes.received(&node.short)?.len();
                act(report, &fakes, &node, &format!("the woken node stops again (stop {stop})"), &[Step::Speak { said: "Done.".into(), behind: None, listed: None }])?;
                if stop <= WAKES_BEFORE_THE_CASE {
                    wait(report, "Alondra wakes the node again", || {
                        let inputs = fakes.received(&node.short)?.len();
                        Ok(((inputs > before).then_some(()), format!("{inputs} inputs")))
                    })?;
                }
            }
            if conflicts {
                wait(report, &format!("the orchestrator closes {task}, Alondra delivers PR #{number} and hands it back to its node to resolve the conflicts"), || {
                    told(&fakes, &node, &format!("/pull/{number} with main"))
                })?;
            } else {
                wait(report, &format!("the orchestrator closes {task} and Alondra delivers its open PR #{number} instead of cancelling it"), || {
                    card_in_inbox(&user, &format!("open-pr-{task}-")).map(|(card, seen)| (card.map(drop), seen))
                })?;
            }
            report.step(&format!("PR #{number} stays open on GitHub"), || {
                let state = fakes.pr(number)?.map(|pr| pr.state);
                anyhow::ensure!(state.as_deref() == Some("OPEN"), "PR #{number} is {state:?}");
                Ok(())
            })?;
        }

        request(report, &fakes, &user, &task_script("req-screenshots", "t-screenshots", "Dark mode for the recipe list"), "Dark mode for the recipe list")?;
        let styling = launched(report, &fakes, "t-screenshots")?;
        state(report, &user, "t-screenshots", WORKING)?;
        let delivery = Step::Call { tool: "present_result".into(), arguments: serde_json::json!({
            "task_id": "t-screenshots", "interaction_id": "result-screenshots", "language": crate::sandbox::card_language(),
            "title": "Dark mode for the recipe list", "need": "Review the result",
            "targets": [{"kind": "text", "text": "Dark mode screenshots"}], "is_final": true,
            "content": {"kind": "report", "body": screenshots(sandbox)?},
        }) };
        act(report, &fakes, &styling, "the node delivers a table of screenshots", &[delivery])?;
        outcome_card(report, &user, "result-screenshots", "the delivery with screenshots is ready to review")?;

        let mut done = task_script("req-done", "t-done", "Fix the typo in the README");
        done.summary = Some("The README spells the install command right again: PR #42 merged.".into());
        request(report, &fakes, &user, &done, "Fix the typo in the README")?;
        let finished = launched(report, &fakes, "t-done")?;
        deliver_merge_close(report, &fakes, &user, &finished, "t-done", 42)?;
        outcome_card(report, &user, "request-done-req-done", "the orchestrator closes the finished request and Alondra tells the user it is done")?;

        let answered = RequestScript {
            request_id: "req-answered".into(), tasks: vec![],
            answer: Some("Yes. Every image is encrypted on the iPhone before it is uploaded, and R2 only keeps the encrypted bytes.".into()),
            headline: Some("Yes: images are already encrypted before they leave the iPhone".into()),
            summary: None,
            title: None,
        };
        request(report, &fakes, &user, &answered, "Are images encrypted before they reach R2?")?;
        outcome_card(report, &user, "req-answered-answer", "the orchestrator answers without tasks and Alondra writes the answer's card")?;

        let task = |id: &str, title: &str, dependencies: &[&str], priority: Option<&str>| TaskScript {
            task_id: id.into(), title: title.into(), on_start: vec![], on_feedback: vec![], cleans_up: true,
            dependencies: dependencies.iter().map(|d| (*d).into()).collect(), priority: priority.map(Into::into), model: None, staged: false,
        };
        let planned = RequestScript {
            request_id: "req-sync".into(),
            tasks: vec![
                task("t-sync-model", "Store notes with their version", &[], Some("high")),
                task("t-sync-ios", "Sync from the iPhone", &["t-sync-model"], None),
                task("t-sync-mac", "Sync from the Mac", &["t-sync-model"], Some("low")),
            ],
            answer: None, headline: None, summary: None, title: Some("Sync notes".into()),
        };
        request(report, &fakes, &user, &planned, "Sync my notes between the iPhone and the Mac")?;
        outcome_card(report, &user, "request-tasks-req-sync-1", "the orchestrator plans three tasks and Alondra tells the user which, in order")?;

        let mut after_merge = task_script("req-after-merge", "t-after-merge", "Publish the release once it is merged");
        after_merge.tasks[0].cleans_up = false;
        request(report, &fakes, &user, &after_merge, "Publish the release once it is merged")?;
        let publishing = launched(report, &fakes, "t-after-merge")?;
        state(report, &user, "t-after-merge", WORKING)?;
        let declare = Step::PostMergeWork { reason: Some("release.sh publishes 0.3.0".into()) };
        act(report, &fakes, &publishing, "the node says it publishes the release after the merge", &[declare])?;
        act(report, &fakes, &publishing, "the node delivers PR #44", &Step::work(44, "release.txt"))?;
        let (_, view) = review_card(report, &user, &publishing)?;
        let head = head(&publishing)?;
        press(report, &user, &view, "merge:", None, None, "the user merges PR #44 from the card")?;
        merged(report, &fakes, 44, &head)?;

        request(report, &fakes, &user, &task_script("req-stopped", "t-stopped", "Migrate the settings file"), "Migrate the settings file")?;
        let stopped = launched(report, &fakes, "t-stopped")?;
        state(report, &user, "t-stopped", WORKING)?;
        act(report, &fakes, &stopped, "that node's native Claude crashes, and its task goes on by itself in a resumed session", &[Step::Die])?;

        if sandbox.mac_count() >= 2 {
            let other = User::paired(sandbox, "seed", 2, false)?;
            request(report, &fakes, &other, &reworking("req-mac2", "t-mac2", "Profile the start-up time", 43, "profile.txt"), "Profile the start-up time")?;
            let mac2 = launched(report, &fakes, "t-mac2")?;
            state(report, &other, "t-mac2", WORKING)?;
            act(report, &fakes, &mac2, "Mac 2's node delivers PR #43", &Step::work(43, "profile.txt"))?;
        }

        report.step("a phone asks to pair with Mac 1 and waits for approval", || {
            let phone = Phone::open(sandbox, "visitor")?;
            phone.start_direct(&sandbox.mac(1)?).map(drop)
        })
    });
    let summary = std::fs::read_to_string(sandbox.dir.join("seed/journeys.md"))?;
    if summary.contains("❌") {
        bail!("seeding failed:\n{summary}");
    }
    println!("Seeded: working, one waiting for it, question, a card with an image and a video, research with documents, a delivery with a table of screenshots, secret, reviews (checks passed, failing, running, no CI, conflicts), open PRs Alondra delivered when their tasks were closed (failing checks, green, and one handed back to resolve its conflicts), finished, after-merge and interrupted tasks on Mac 1, an answered request, a review on Mac 2, a pairing request on Mac 1.");
    Ok(())
}
