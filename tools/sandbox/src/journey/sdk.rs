// implements: task-flow
//! A task through the Agent SDK backend (`SDK=1`): the orchestrator, itself one turn of the pinned
//! native Claude through the SDK host, creates it with Alondra's MCP tools; Alondra admits it and
//! the SDK host runs the task's native Claude against the local model double. Its turns end with
//! nothing that explains the next step: Alondra hands them back, then opens cases for the
//! orchestrator, which this one never settles, and past the limit one card asks the user. «Let it
//! go on» with a note from the phone commits and reaches Claude, which stops again on a new card.
mod decisions;
mod live;
mod relay;
mod workers;

use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::Value;

use super::{PATIENCE, Report, User, steps::*};
use crate::{fake::{Fakes, script::RequestScript}, sandbox::Sandbox};

/// How long Alondra waits before it tries again by itself a task the API failed; its card appears
/// only once that retry fails too (`OUTAGE_PROBE` of the domain).
const OUTAGE_PROBE: Duration = Duration::from_secs(2 * 60);
const NOTE: &str = "Add the tests first";
const WRITTEN: &str = "Write the changelog too";

pub fn run(report: &mut Report, sandbox: &Sandbox, fakes: &Fakes) {
    let Ok(user) = report.step("a phone pairs with Mac 1 with the account", || User::paired(sandbox, "journey", 1, false)) else {
        return;
    };
    report.case("S1", "A task runs through the Agent SDK; once it stops past the limit one card asks, and «Let it go on» from the phone reaches Claude", |report| {
        request(report, fakes, &user, &task_script("req-s1", "t-s1", "Write the release notes"), "Write the release notes")?;
        let first = wait(report, "the native Claude keeps stopping and one card of its task waits in Inbox", || stopped_card(&user, "t-s1", None))?;
        let batches = orchestrator_requests(sandbox)?;
        report.step("the orchestrator's batch ran through the SDK host, not claude -p", || {
            anyhow::ensure!(batches.iter().any(|request| request["user"].as_str().is_some_and(|text| text.contains("The user created Request req-s1"))), "{batches:?}");
            let fallback = fakes.dir.join("orchestrator");
            let prompts = std::fs::read_dir(&fallback).map(|entries| entries.filter_map(|entry| entry.ok()).filter(|entry| entry.file_name().to_string_lossy().starts_with("prompt-")).count()).unwrap_or(0);
            anyhow::ensure!(prompts == 0, "{prompts} batches went to claude -p in {}", fallback.display());
            Ok(())
        })?;
        let requests = model_requests(sandbox)?;
        report.step("the model got the task's mission once", || {
            let missions = requests.iter().filter(|request| request["user"].as_str().is_some_and(|text| text.contains("Write the release notes"))).count();
            anyhow::ensure!(missions == 1, "{missions} of {} requests carry the mission", requests.len());
            Ok(())
        })?;
        report.step("Alondra handed the node back its turn before it asked the user", || {
            let reminders = requests.iter().filter(|request| request["user"].as_str().is_some_and(|text| text.contains("Your turn ended without a result"))).count();
            anyhow::ensure!(reminders > 0, "none of the {} requests reminds the node of what it lacks", requests.len());
            Ok(())
        })?;
        let card = user.view(&format!("card:{first}"))?;
        report.snapshot("card-stopped", &card)?;
        report.snapshot("tasks-before-restart", &user.view("tasks")?)?;
        report.step("the Mac's daemon restarts while the task waits for the user", || super::session::restart(sandbox, 1))?;
        report.snapshot("tasks-after-restart", &user.view("tasks")?)?;
        let go_on = user.action_labeled(&card, "Let it go on").context("the card offers no «Let it go on»")?;
        report.step("the user presses «Let it go on» with a note after the restart", || {
            user.press(go_on["id"].as_str().unwrap_or_default(), go_on["option_id"].as_str(), Some(NOTE))
        })?;
        wait(report, "what the user wrote reaches the node's native Claude after the restart", || {
            let requests = model_requests(sandbox)?;
            let told = requests.iter().skip(1).find(|request| request["user"].as_str().is_some_and(|text| text.contains(NOTE)));
            Ok((told.map(drop), format!("{} requests", requests.len())))
        })?;
        report.step("its answer continued the same conversation, not a fresh one", || {
            let requests = model_requests(sandbox)?;
            let first_messages = requests.first().and_then(|request| request["messages"].as_u64()).unwrap_or(0);
            let note_messages = requests.iter().find(|request| request["user"].as_str().is_some_and(|text| text.contains(NOTE)))
                .and_then(|request| request["messages"].as_u64()).unwrap_or(0);
            anyhow::ensure!(note_messages > first_messages, "the request with the note carried {note_messages} messages, the first {first_messages}: the conversation did not grow");
            Ok(())
        })?;
        let second = wait(report, "it keeps stopping and a card of its own asks again", || stopped_card(&user, "t-s1", Some(&first)))?;
        let card = user.view(&format!("card:{second}"))?;
        report.snapshot("card-stopped-again", &card)?;
        report.snapshot("tasks-before-power-cycle", &user.view("tasks")?)?;
        report.step("the Mac shuts down: every SDK host left, its native Claude and the daemon all end", || super::session::power_cycle(sandbox, 1).map(drop))?;
        report.step("no native Claude runs until the user answers", || {
            let running = super::session::native_claudes(sandbox)?;
            anyhow::ensure!(running.is_empty(), "{running:?}");
            Ok(())
        })?;
        report.snapshot("tasks-after-power-cycle", &user.view("tasks")?)?;
        let card = user.view(&format!("card:{second}"))?;
        let reply = user.action(&card, "reply:").context("the card offers no «Reply» after the Mac came back")?;
        report.step("the user writes on the card what to do", || {
            user.press(reply["id"].as_str().unwrap_or_default(), None, Some(WRITTEN))
        })?;
        wait(report, "what the user wrote on the card reaches the resumed native Claude", || {
            let requests = model_requests(sandbox)?;
            let told = requests.iter().skip(2).find(|request| request["user"].as_str().is_some_and(|text| text.contains(WRITTEN)));
            Ok((told.map(drop), format!("{} requests", requests.len())))
        })?;
        report.step("the new native Claude resumed the stored session", || {
            let init = native_init(sandbox, "t-s1")?.context("the native Claude's init was not kept")?;
            let session = init["session_id"].as_str().context("the init names no session")?;
            let running = super::session::native_claudes(sandbox)?;
            anyhow::ensure!(running.iter().any(|command| command.contains("--resume") && command.contains(session)), "session {session}: {running:?}");
            Ok(())
        })?;
        report.step("the resumed session carries the whole conversation, not a fresh one", || {
            let requests = model_requests(sandbox)?;
            let messages = |text: &str| requests.iter().find(|request| request["user"].as_str().is_some_and(|user| user.contains(text)))
                .and_then(|request| request["messages"].as_u64()).unwrap_or(0);
            let (before, after) = (messages(NOTE), messages(WRITTEN));
            anyhow::ensure!(after > before, "after the power cycle the request carried {after} messages, before it {before}: the context was lost");
            Ok(())
        })?;
        rests(report, &user, "t-s1", Some(&second))?;
        report.snapshot("tasks", &user.view("tasks")?)
    });
    report.case("S2", "Claude's sign-in is refused: the task waits on the sign-in card, and «I signed in» lets it go on", |report| {
        refuse(sandbox, Some(401))?;
        request(report, fakes, &user, &task_script("req-s2", "t-s2", "Write the upgrade guide"), "Write the upgrade guide")?;
        let card = wait(report, "the native Claude's 401 ends its turn and the sign-in card waits in Inbox", || hold_card(&user, "claude-signed-out-t-s2-"))?;
        report.step("a refused sign-in is no card of a stopped node", || {
            let inbox = user.inbox()?;
            anyhow::ensure!(!inbox.iter().any(|id| ["turn-ended-t-s2-", "stalled-t-s2-"].iter().any(|card| id.starts_with(card))), "{inbox:?}");
            Ok(())
        })?;
        let view = user.view(&format!("card:{card}"))?;
        report.snapshot("card-signed-out", &view)?;
        refuse(sandbox, None)?;
        let signed_in = user.action_labeled(&view, "★ I signed in").context("the card offers no «I signed in»")?;
        report.step("the user signs in outside Alondra and presses «I signed in»", || {
            user.press(signed_in["id"].as_str().unwrap_or_default(), signed_in["option_id"].as_str(), None)
        })?;
        wait(report, "the task goes on: Claude gets told to carry on", || {
            let requests = model_requests(sandbox)?;
            Ok(((told_to_go_on(&requests) == 1).then_some(()), format!("{} requests", requests.len())))
        })?;
        wait(report, "Claude answered: no sign-in card is left", || {
            let inbox = user.inbox()?;
            Ok((inbox.iter().all(|id| !id.starts_with("claude-signed-out-")).then_some(()), format!("{inbox:?}")))
        })?;
        rests(report, &user, "t-s2", None)
    });
    report.case("S3", "The API is overloaded past Claude Code's retries and Alondra's: the task waits, unannounced, and «Try now» lets it go on", |report| {
        refuse(sandbox, Some(529))?;
        request(report, fakes, &user, &task_script("req-s3", "t-s3", "Write the FAQ"), "Write the FAQ")?;
        let card = wait_within(report, "the native Claude's 529 ends its turn, Alondra's own retry fails too and the API card waits in Inbox", OUTAGE_PROBE + PATIENCE, || hold_card(&user, "claude-outage-t-s3-"))?;
        let view = user.view(&format!("card:{card}"))?;
        report.snapshot("card-outage", &view)?;
        refuse(sandbox, None)?;
        let try_now = user.action_labeled(&view, "★ Try now").context("the card offers no «Try now»")?;
        report.step("the user presses «Try now»", || user.press(try_now["id"].as_str().unwrap_or_default(), try_now["option_id"].as_str(), None))?;
        wait(report, "the task goes on: Claude gets told to carry on", || {
            let requests = model_requests(sandbox)?;
            Ok(((told_to_go_on(&requests) == 2).then_some(()), format!("{} requests", requests.len())))
        })?;
        wait(report, "Claude answered: no API card is left", || {
            let inbox = user.inbox()?;
            Ok((inbox.iter().all(|id| !id.starts_with("claude-outage-")).then_some(()), format!("{inbox:?}")))
        })?;
        rests(report, &user, "t-s3", None)
    });
    if report.step("the model answers every task again", || refuse(sandbox, None)).is_err() {
        return;
    }
    report.case("S4", "A task's native Claude loads the user's default profile, the project and Alondra's plugin", |report| {
        write_parity(sandbox)?;
        request(report, fakes, &user, &task_script("req-s4", "t-s4", "Write the parity notes"), "Write the parity notes")?;
        let first = wait(report, "the task's native Claude asks the model", || {
            let requests = model_requests(sandbox)?;
            let found = requests.into_iter().find(|request| request["request"].is_number() && request["user"].as_str().is_some_and(|text| text.contains("Write the parity notes")));
            Ok((found, "no request of the task yet".to_owned()))
        })?;
        let context = first["context"].as_str().unwrap_or_default().to_owned();
        for (what, marker) in MEMORIES {
            report.step(&format!("Claude loaded {what}"), || {
                anyhow::ensure!(context.contains(marker), "{marker} is not in what Claude Code put in front of the model");
                Ok(())
            })?;
        }
        let init = native_init(sandbox, "t-s4")?.context("the native Claude's init was not kept")?;
        report.step("init lists the user's skill, the user's plugin's skill and Alondra's", || {
            let skills: Vec<&str> = init["skills"].as_array().map(|skills| skills.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            let missing: Vec<&str> = SKILLS.into_iter().filter(|skill| !skills.contains(skill)).collect();
            anyhow::ensure!(missing.is_empty(), "missing {missing:?} from {skills:?}");
            Ok(())
        })?;
        report.step("Alondra's MCP server from the node plugin is connected", || {
            let servers = init["mcp_servers"].as_array().cloned().unwrap_or_default();
            anyhow::ensure!(servers.iter().any(|server| server["name"] == "plugin:alondra:alondra" && server["status"] == "connected"), "{servers:?}");
            Ok(())
        })
    });
    if report.step("the user's settings ask before the commands whose permission cards the journey answers", || ask_before(sandbox)).is_err() {
        return;
    }
    decisions::run(report, sandbox, fakes, &user);
    live::run(report, sandbox, fakes, &user);
    relay::run(report, sandbox, fakes);
    workers::run(report, sandbox, fakes, &user);
    report.case("S11", "The Mac shuts down while Claude works on its mission: each task goes on by itself in its resumed session, and nobody sends the mission again", |report| {
        hold(sandbox, true)?;
        for (request_id, task, title) in CUT_OFF {
            request(report, fakes, &user, &task_script(request_id, task, title), title)?;
            wait(report, &format!("{task}'s native Claude got its mission and the model has not answered"), || {
                let requests = model_requests(sandbox)?;
                Ok((requests.iter().any(|request| request["user"].as_str().is_some_and(|text| text.contains(title))).then_some(()), format!("{} requests", requests.len())))
            })?;
        }
        report.step("the Mac shuts down: every SDK host, its native Claude and the daemon end", || {
            let hosts = super::session::power_cycle(sandbox, 1)?;
            anyhow::ensure!(hosts >= CUT_OFF.len(), "{hosts} SDK hosts ran for {} held tasks", CUT_OFF.len());
            Ok(())
        })?;
        hold(sandbox, false)?;
        for (_, task, title) in CUT_OFF {
            wait(report, &format!("{task}'s resumed native Claude is told to go on, with its mission still in the conversation"), || {
                let requests = model_requests(sandbox)?;
                let of_task: Vec<&Value> = requests.iter().filter(|request| request["context"].as_str().is_some_and(|text| text.contains(title))).collect();
                let told = of_task.iter().any(|request| request["user"].as_str().is_some_and(|text| text.contains("Your session was cut off when its host stopped")));
                Ok((told.then_some(()), format!("{} requests with the mission in their conversation", of_task.len())))
            })?;
            rests(report, &user, task, None)?;
            report.step(&format!("{task}'s mission was not sent again, and nobody was asked about it"), || {
                let again = model_requests(sandbox)?.iter().filter_map(|request| request["context"].as_str())
                    .any(|text| text.contains(title) && text.contains("your conversation may already have it"));
                anyhow::ensure!(!again, "{task}'s mission went again, flagged as maybe received");
                anyhow::ensure!(hold_card(&user, &format!("handoff-doubt-{task}-"))?.0.is_none(), "{task} asks about its mission");
                anyhow::ensure!(hold_card(&user, &format!("session-ended-{task}-"))?.0.is_none(), "{task} asks how to go on");
                Ok(())
            })?;
        }
        report.snapshot("tasks", &user.view("tasks")?)
    });
    report.case("S12", "Five messages, five batches: each is a new turn of one conversation of the orchestrator's native Claude, which the model reads again from its cache", |report| {
        let mut batches = vec![];
        for n in 1..=CONTEXT_BATCHES {
            let request_id = format!("req-ctx-{n}");
            let script = RequestScript { request_id: request_id.clone(), tasks: vec![], answer: Some(format!("Noted: message {n} needs no task")), headline: None, summary: None, title: None };
            request(report, fakes, &user, &script, &format!("Message {n} for the orchestrator"))?;
            let batch = wait(report, &format!("the orchestrator closes {request_id} and its turn ends"), || {
                let requests = orchestrator_requests(sandbox)?;
                let ours: Vec<&Value> = requests.iter().filter(|request| request["user"].as_str().is_some_and(|text| text.contains(&format!("The user created Request {request_id}")))).collect();
                let closed = requests.iter().any(|request| request["results"].as_array().is_some_and(|results| results.iter().any(|result| result["tool_use_id"] == format!("toolu_close_{request_id}"))));
                let first = ours.first().map(|request| serde_json::json!({"request": request_id, "messages": request["messages"], "bytes": request["bytes"]}));
                Ok((first.filter(|_| closed), format!("{} requests of this batch, closed {closed}", ours.len())))
            })?;
            batches.push(batch);
        }
        report.snapshot("orchestrator-context", &serde_json::json!(batches))?;
        report.step("each batch goes on with the conversation before it: its first request carries more messages than the one before", || {
            let messages: Vec<u64> = batches.iter().map(|batch| batch["messages"].as_u64().unwrap_or(0)).collect();
            anyhow::ensure!(messages.windows(2).all(|pair| pair[1] > pair[0]), "messages the first request of each batch carried: {messages:?} ({batches:?})");
            Ok(())
        })
    });
    report.case("S15", "A node is still working when the journey ends: the daemon's shutdown has an SDK host to stop", |report| {
        const MISSION: &str = "Write the closing notes";
        hold(sandbox, true)?;
        request(report, fakes, &user, &task_script("req-s15", "t-s15", MISSION), MISSION)?;
        wait(report, "its native Claude got its mission and the model has not answered", || {
            let requests = model_requests(sandbox)?;
            Ok((requests.iter().any(|request| request["user"].as_str().is_some_and(|text| text.contains(MISSION))).then_some(()), format!("{} requests", requests.len())))
        })
    });
}

/// How many batches S12 measures.
const CONTEXT_BATCHES: usize = 5;

/// Three tasks whose Claude had read its mission and got no answer from the model when the Mac shut down.
const CUT_OFF: [(&str, &str, &str); 3] = [
    ("req-s11-a", "t-s11-a", "Write the migration notes"),
    ("req-s11-b", "t-s11-b", "Write the rollout plan"),
    ("req-s11-c", "t-s11-c", "Write the support guide"),
];

/// The model double takes the tasks' requests and holds them unanswered while it is set.
fn hold(sandbox: &Sandbox, on: bool) -> Result<()> {
    let marker = sandbox.dir.join("sdk/model-hold");
    if on {
        return std::fs::write(&marker, "").with_context(|| format!("writing {}", marker.display()));
    }
    match std::fs::remove_file(&marker) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error).context("removing the hold"),
        _ => Ok(()),
    }
}

/// How many requests the model answered that told a held task to go on.
fn told_to_go_on(requests: &[Value]) -> usize {
    requests.iter().filter(|request| request["request"].is_number() && request["user"].as_str().is_some_and(|text| text.contains("Claude answers again"))).count()
}

/// What Claude Code puts in front of the model from each settings source, by a marker in it: the
/// user's CLAUDE.md, the project's (committed, since the task works in a worktree of the repo) and
/// the local CLAUDE.local.md.
const MEMORIES: [(&str, &str); 3] = [
    ("the user's CLAUDE.md (user source)", "PARITY-USER-MEMORY"),
    ("the project's CLAUDE.md (project source)", "PARITY-PROJECT-MEMORY"),
    ("the local CLAUDE.local.md (local source)", "PARITY-LOCAL-MEMORY"),
];
/// What the native Claude's init lists: the user's skill, the skill of the plugin the user enabled
/// in their settings, and the skill of Alondra's node plugin.
const SKILLS: [&str; 3] = ["user-parity", "parity-plugin:plugin-parity", "alondra:alondra"];

fn write_parity(sandbox: &Sandbox) -> Result<()> {
    let home = sandbox.dir.join("sdk/home");
    let repo = sandbox.dir.join("repo");
    let marketplace = home.join("parity-marketplace");
    let skill = |name: &str| format!("---\nname: {name}\ndescription: A skill the parity check looks for.\n---\n\nParity.\n");
    let files = [
        (home.join(".claude/CLAUDE.md"), "PARITY-USER-MEMORY\n".to_owned()),
        (home.join(".claude/skills/user-parity/SKILL.md"), skill("user-parity")),
        (marketplace.join(".claude-plugin/marketplace.json"), serde_json::json!({
            "name": "parity", "owner": {"name": "Parity"},
            "plugins": [{"name": "parity-plugin", "source": "./parity-plugin", "description": "The parity check's plugin"}],
        }).to_string()),
        (marketplace.join("parity-plugin/.claude-plugin/plugin.json"), serde_json::json!({"name": "parity-plugin", "version": "1.0.0"}).to_string()),
        (marketplace.join("parity-plugin/skills/plugin-parity/SKILL.md"), skill("plugin-parity")),
        (repo.join("CLAUDE.md"), "PARITY-PROJECT-MEMORY\n".to_owned()),
        (repo.join("CLAUDE.local.md"), "PARITY-LOCAL-MEMORY\n".to_owned()),
    ];
    for (path, text) in files {
        std::fs::create_dir_all(path.parent().context("a parent folder")?)?;
        std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
    }
    user_settings(sandbox, serde_json::json!({
        "extraKnownMarketplaces": {"parity": {"source": {"source": "directory", "path": marketplace}}},
        "enabledPlugins": {"parity-plugin@parity": true},
    }))?;
    for args in [&["add", "CLAUDE.md"][..], &["commit", "-q", "-m", "Project memory for the parity check"]] {
        let status = std::process::Command::new("git").arg("-C").arg(&repo).args(args).status().context("git")?;
        anyhow::ensure!(status.success(), "git {args:?} failed in {}", repo.display());
    }
    Ok(())
}

/// Nodes run in auto mode, where the classifier (the model double allows every call) decides
/// without asking; an explicit ask rule still makes Claude Code ask the user. These are the
/// commands whose permission cards the journey answers.
fn ask_before(sandbox: &Sandbox) -> Result<()> {
    user_settings(sandbox, serde_json::json!({"permissions": {"ask": ["Bash(echo *)", "Bash(sleep *)", "Bash(git commit *)"]}}))
}

/// Adds `fields` to the settings of the user's default profile that the native Claude reads.
fn user_settings(sandbox: &Sandbox, fields: Value) -> Result<()> {
    let path = sandbox.dir.join("sdk/home/.claude/settings.json");
    let mut settings: Value = match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).with_context(|| format!("reading {}", path.display()))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
    };
    let (Some(settings), Value::Object(fields)) = (settings.as_object_mut(), fields) else {
        anyhow::bail!("{} and its new fields must be JSON objects", path.display());
    };
    settings.extend(fields);
    std::fs::create_dir_all(path.parent().context("a parent folder")?)?;
    std::fs::write(&path, Value::Object(settings.clone()).to_string()).with_context(|| format!("writing {}", path.display()))
}

/// The events the SDK hosts of `task` kept in their own outboxes, under the backend's state root,
/// in cursor order. The Mac keeps a
/// raw observation's bytes only until it is normalized, so the hosts' journals are what tells what
/// the native Claude said.
pub(super) fn host_events(sandbox: &Sandbox, task: &str) -> Result<Vec<Value>> {
    let mut events = std::collections::BTreeMap::new();
    let backend: Value = serde_json::from_slice(&std::fs::read(sandbox.dir.join("mac-1/sdk-backend.json")).context("the Mac's SDK backend")?)?;
    let root = backend["state_root"].as_str().context("the SDK backend's state root")?;
    let Ok(folders) = std::fs::read_dir(root) else { return Ok(vec![]) };
    for folder in folders {
        let Ok(raw) = std::fs::read(folder?.path().join("outbox")) else { continue };
        let mut offset = 0;
        while let Some(header) = raw.get(offset..offset + 4) {
            let length = u32::from_be_bytes(header.try_into()?) as usize;
            let Some(payload) = raw.get(offset + 4..offset + 4 + length) else { break };
            offset += 4 + length;
            let Ok(frame) = serde_json::from_slice::<Value>(payload) else { continue };
            let body = &frame["body"];
            if body["type"] == "event" && body["execution"]["task_id"] == task {
                if let Some(cursor) = body["cursor"].as_u64() {
                    events.insert(cursor, frame);
                }
            }
        }
    }
    Ok(events.into_values().collect())
}

/// The native Claude's init for `task`, as its host kept it.
fn native_init(sandbox: &Sandbox, task: &str) -> Result<Option<Value>> {
    fn init(value: &Value) -> Option<&Value> {
        match value {
            Value::Object(map) if map.get("type") == Some(&Value::from("system")) && map.get("subtype") == Some(&Value::from("init")) => Some(value),
            Value::Object(map) => map.values().find_map(init),
            Value::Array(items) => items.iter().find_map(init),
            _ => None,
        }
    }
    Ok(host_events(sandbox, task)?.iter().find_map(|event| init(event).cloned()))
}

fn hold_card(user: &User, prefix: &str) -> Result<(Option<String>, String)> {
    let inbox = user.inbox()?;
    Ok((inbox.iter().find(|id| id.starts_with(prefix)).cloned(), format!("{inbox:?}")))
}

/// The model double answers the tasks' requests with `status` while it is set.
fn refuse(sandbox: &Sandbox, status: Option<u16>) -> Result<()> {
    let marker = sandbox.dir.join("sdk/model-refuse");
    match status {
        Some(status) => std::fs::write(&marker, status.to_string()).with_context(|| format!("writing {}", marker.display())),
        None => match std::fs::remove_file(&marker) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error).context("removing the refusal"),
            _ => Ok(()),
        },
    }
}

/// The card a task waits for the user on once its node stopped with nothing that explains its next
/// step more times than Alondra hands it back its turn and the orchestrator's cases send it on.
fn stopped_card(user: &User, task: &str, not: Option<&str>) -> Result<(Option<String>, String)> {
    let inbox = user.inbox()?;
    let prefix = format!("stalled-{task}-");
    Ok((inbox.iter().find(|id| id.starts_with(&prefix) && Some(id.as_str()) != not).cloned(), format!("{inbox:?}")))
}

/// Waits until `task` rests on its card: what a case does next to the model reaches no turn of it.
fn rests(report: &mut Report, user: &User, task: &str, not: Option<&str>) -> Result<()> {
    wait(report, &format!("{task} rests on the card of its stopped node"), || stopped_card(user, task, not)).map(drop)
}

/// What the task's native Claude asked the model.
fn model_requests(sandbox: &Sandbox) -> Result<Vec<Value>> {
    Ok(requests_to_model(sandbox)?.into_iter().filter(|request| request["orchestrator"] != true).collect())
}

/// What the orchestrator's native Claude asked the model.
fn orchestrator_requests(sandbox: &Sandbox) -> Result<Vec<Value>> {
    Ok(requests_to_model(sandbox)?.into_iter().filter(|request| request["orchestrator"] == true).collect())
}

fn requests_to_model(sandbox: &Sandbox) -> Result<Vec<Value>> {
    let log = sandbox.dir.join("sdk/model-requests.jsonl");
    let text = match std::fs::read_to_string(&log) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error).with_context(|| format!("reading {}", log.display())),
    };
    text.lines().map(|line| serde_json::from_str(line).context("a model request line")).collect()
}
