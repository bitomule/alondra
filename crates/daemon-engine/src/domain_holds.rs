//! A permission prompt, plan waiting for approval, AskUserQuestion or MCP elicitation of a node
//! becomes a held card the user answers from any device. The SDK host persists each as a decision
//! (`sdk_decision`), and the card it becomes is the one `hold_card` makes.
use alondra_engine_ports::Runtime;
use crate::hook_text::{card_subject, elicitation_card, elicitation_content, permission_detail, permission_title, str_field, tool_summary};
use alondra_domain_model::{
    clip, without_recommended_suffix, Actor, AgentId, Answer, CardKind, CardSpec, Command, CommandEnvelope,
    ContentKind, DecisionPrompt, DomainState, GroupQuestion, Hold, InputValue, InteractionId, InteractionPayload,
    McpServerOrigin, QuestionGroup, QuestionOption, PROTOCOL_VERSION, plan_checklist_problem, include_linked_files,
};
use alondra_provider_contract::DecisionKind;
use alondra_core::allow_always::AllowAlways;
use anyhow::Result;
use serde::Deserialize;
use serde_json::{Value, json};
use alondra_domain_model::cited_file::read_cited_file;
use std::path::{Path, PathBuf};

/// A label marked "(Recommended)" is the recommendation: the label loses the mark and its option
/// is the one recommended.
fn recommending(options: Vec<QuestionOption>) -> (Vec<QuestionOption>, Option<String>) {
    let mut recommended = None;
    let options = options.into_iter().map(|mut option| {
        if let Some(bare) = without_recommended_suffix(&option.label) {
            option.label = bare;
            recommended.get_or_insert_with(|| option.id.clone());
        }
        option
    }).collect();
    (options, recommended)
}

/// Claude's questions as the cards ask them. Option ids are `o` and the option's place in the
/// question Claude asked, which is how an answer finds its label again.
fn questions_of(input: &Value) -> Vec<GroupQuestion> {
    input.get("questions").and_then(Value::as_array).into_iter().flatten().map(|question| {
        let asked = str_field(question, "question").map(|text| text.trim().to_owned()).filter(|text| !text.is_empty())
            .unwrap_or_else(|| "?".into());
        let need = clip(asked.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("?"), CardSpec::NEED_MAX);
        let options = question.get("options").and_then(Value::as_array).into_iter().flatten().enumerate()
            .filter_map(|(index, option)| Some(QuestionOption {
                id: format!("o{index}"),
                label: str_field(option, "label").filter(|label| !label.trim().is_empty())?,
                description: str_field(option, "description").filter(|text| !text.trim().is_empty()),
            }))
            .collect();
        let (options, recommended) = recommending(options);
        GroupQuestion {
            title: Some(card_subject(&str_field(question, "header").filter(|title| !title.trim().is_empty()).unwrap_or_else(|| "Decision".into()))),
            why: if asked == need { String::new() } else { clip(&asked, CardSpec::WHY_MAX) },
            need, options, recommended,
        }
    }).collect()
}

/// A command card's content without the fence the prompt's text wraps the command in: every
/// client already shows a content of kind command as code.
fn unfenced(command: &str) -> String {
    let lines: Vec<&str> = command.lines().collect();
    match (lines.iter().position(|line| line.trim_end() == "```"), lines.last()) {
        (Some(open), Some(close)) if lines.len() > open + 1 && close.trim_end() == "```" => {
            lines[..open].iter().chain(&lines[open + 1..lines.len() - 1]).copied().collect::<Vec<_>>().join("\n")
        }
        _ => command.to_owned(),
    }
}

/// The card a held prompt stands for: a permission is authorized, a plan reviewed, Claude's
/// question decided.
fn hold_card(hold: Hold, body: &str, options: &[QuestionOption], recommended: Option<String>, title: Option<&str>) -> CardSpec {
    match hold {
        Hold::Permission => {
            let need = clip(title.unwrap_or("Permission requested"), CardSpec::NEED_MAX);
            let card = CardSpec::new(CardKind::Authorize, need);
            match body.split_once("\n\n") {
                Some((_, command)) => card.content(ContentKind::Command, unfenced(command)),
                None => card,
            }
        }
        Hold::Plan => {
            CardSpec::new(CardKind::Review, card_subject(title.unwrap_or("Plan"))).needing("Review the plan").content(ContentKind::Plan, body)
        }
        Hold::Question => {
            let kind = if options.len() >= 2 { CardKind::Decide } else { CardKind::Provide };
            let mut card = CardSpec::new(kind, title.unwrap_or("Decision")).content(ContentKind::Options, body);
            card.recommended = recommended;
            card
        }
        Hold::Elicitation => CardSpec::new(CardKind::Provide, title.unwrap_or("Information requested")).content(ContentKind::Report, body),
    }
}

pub(crate) use crate::domain_store::wording::SdkDecision;

pub struct HeldCards;

impl crate::domain_store::wording::SdkDecisions for HeldCards {
    fn decide(&self, task_title: &str, kind: DecisionKind, payload: &Value, worktree: Option<&str>, worktrees: &[String], exclusive: &[String], home: &Path) -> SdkDecision {
        sdk_decision(task_title, kind, payload, worktree, worktrees, exclusive, home)
    }
}

/// The decision the host persisted with `payload`, for a task that works in `worktree` and whose
/// open worktrees are `worktrees`, `exclusive` those no other task holds: a tool call is `{tool, input, request, cwd}` with the SDK's
/// options in `request` and the folder Claude Code runs it from in `cwd`; an MCP server's request
/// for input is its form. «Allow always» is offered as for a held permission prompt, and «allow in
/// this task» for a command that stays in the task's folders.
pub(crate) fn sdk_decision(task_title: &str, kind: DecisionKind, payload: &Value, worktree: Option<&str>, worktrees: &[String], exclusive: &[String], home: &Path) -> SdkDecision {
    let hold = match kind {
        DecisionKind::Permission => Hold::Permission,
        DecisionKind::Question => Hold::Question,
        DecisionKind::Plan => Hold::Plan,
        DecisionKind::Elicitation => Hold::Elicitation,
    };
    let tool = (hold != Hold::Elicitation).then(|| str_field(payload, "tool")).flatten();
    let input = if hold == Hold::Elicitation { Value::Null } else { payload.get("input").cloned().unwrap_or(Value::Null) };
    let request = payload.get("request").unwrap_or(&Value::Null);
    let mcp_server = request.get("mcpServer").and_then(|server| Some(McpServerOrigin {
        name: str_field(server, "name")?,
        source: str_field(server, "source")?,
    }));
    let titled = |title: String, detail: Option<String>| match detail {
        Some(detail) => format!("{title}\n\n{detail}"),
        None => title,
    };
    let card = |body: String, options: Vec<QuestionOption>, recommended: Option<String>, title: Option<&str>, allow: Option<AllowAlways>| {
        let mut card = hold_card(hold, &body, &options, recommended, title);
        card.allow_always = allow;
        DecisionPrompt::Card { body, options, card }
    };
    let prompt = match hold {
        Hold::Permission => {
            let allow = crate::allow_always::assess(tool.as_deref(), &input, worktree, None, request.get("suggestions").unwrap_or(&Value::Null), home);
            let for_task = alondra_core::allow_for_task::assess(&alondra_core::allow_for_task::Prompt {
                tool: tool.as_deref(),
                input: &input,
                cwd: payload.get("cwd").and_then(Value::as_str),
                persistent_refused: request.get("suppressAlwaysAllowRule").and_then(Value::as_bool).unwrap_or(false),
                ask_rule: request.get("matchedAskRule").is_some_and(|rule| !rule.is_null()),
            }, &task_folders(worktree.into_iter().chain(worktrees.iter().map(String::as_str)), home));
            let summary = tool_summary(tool.as_deref(), Some(&input));
            let need = permission_title(tool.as_deref(), &input, summary.as_deref());
            let body = titled(need.clone(), permission_detail(tool.as_deref(), &input, summary.as_deref()));
            let options = hold.permission_offering(allow.as_ref().is_some_and(|allow| allow.rules().is_some()), for_task.offered());
            let mut prompt = card(body, options, None, Some(&need), allow);
            if let DecisionPrompt::Card { card, .. } = &mut prompt {
                card.allow_for_task = Some(for_task);
                card.own_worktree = own_worktree(tool.as_deref(), &input, payload.get("cwd").and_then(Value::as_str), request, exclusive);
            }
            prompt
        }
        Hold::Plan => {
            let plan = str_field(&input, "plan").unwrap_or_default();
            let whole = include_linked_files(&plan, |path| read_cited_file(worktree.map(Path::new), path)).unwrap_or(plan);
            card(whole, hold.options_offering(false), None, Some(task_title), None)
        }
        Hold::Question => {
            let mut questions = questions_of(&input);
            match questions.len() {
                0 => card("?".into(), vec![], None, None, None),
                1 => {
                    let only = questions.pop().expect("one question");
                    let body = input.pointer("/questions/0/question").and_then(Value::as_str).unwrap_or("?").to_owned();
                    card(body, only.options, only.recommended, only.title.as_deref(), None)
                }
                _ => DecisionPrompt::Questions { questions },
            }
        }
        Hold::Elicitation => {
            let form = json!({
                "mcp_server_name": payload.get("serverName"), "message": payload.get("message"),
                "requested_schema": payload.get("requestedSchema"), "url": payload.get("url"),
            });
            let (title, detail, card_options) = elicitation_card(&form);
            let mut options = hold.options_offering(false);
            options[0].description = card_options.into_iter().next().and_then(|option| option.description);
            let mut prompt = card(detail.unwrap_or_else(|| "Provide the requested information".into()), options, None, Some(&title), None);
            if let DecisionPrompt::Card { card, .. } = &mut prompt {
                card.form = alondra_core::requested_form::RequestedForm::from_schema(payload.get("requestedSchema").unwrap_or(&Value::Null));
            }
            prompt
        }
    };
    SdkDecision { hold, tool, input, mcp_server, prompt }
}

/// The folders a task's commands may stay in for «allow in this task»: its worktrees and Alondra's
/// files folder, each as written and as the disk resolves it.
/// Whether every part of the command only changes files inside the task's own worktrees, as the
/// disk reads now; never when one of the user's «ask» rules matched it.
fn own_worktree(tool: Option<&str>, input: &Value, cwd: Option<&str>, request: &Value, worktrees: &[String]) -> bool {
    if tool != Some(alondra_core::allow_always::TOOL) || request.get("matchedAskRule").is_some_and(|rule| !rule.is_null()) {
        return false;
    }
    let (Some(command), Some(cwd)) = (input.get("command").and_then(Value::as_str), cwd) else { return false };
    let roots = alondra_core::own_worktree::roots(worktrees.iter().map(String::as_str));
    alondra_core::own_worktree::judge(command, cwd, &roots).is_ok()
}

fn task_folders<'a>(worktrees: impl Iterator<Item = &'a str>, home: &Path) -> Vec<PathBuf> {
    let mut folders = vec![];
    for folder in worktrees.map(PathBuf::from).chain([home.join("files")]) {
        if let Ok(real) = std::fs::canonicalize(&folder) {
            folders.push(real);
        }
        folders.push(folder);
    }
    folders.sort();
    folders.dedup();
    folders
}

/// A card Alondra itself puts to the user about the session's open task, with the options it
/// gives; `None` when the session has no open task.
pub(crate) fn ask(domain: &dyn Runtime, session_id: &str, body: String, options: Vec<QuestionOption>) -> Result<Option<InteractionId>> {
    let agent_id = AgentId(session_id.to_owned());
    let state = domain.state();
    let Some(task) = state.tasks.values().find(|task| task.agent_id.as_ref() == Some(&agent_id) && !task.over()) else {
        return Ok(None);
    };
    let id = InteractionId(format!("hold-{}", alondra_foundation::random_hex(16)));
    let (options, recommended) = recommending(options);
    let card = hold_card(Hold::Question, &body, &options, recommended, None);
    execute(domain, &state, Command::HoldHook {
        interaction_id: id.clone(), task_id: task.id.clone(), agent_id, hold: Hold::Question, body, options, card,
    })?;
    Ok(Some(id))
}

/// The card stops waiting for an answer; so do the questions asked together with it, answered
/// or not, since the node will not be given any of the answers.
pub(crate) fn withdraw(domain: &dyn Runtime, id: &InteractionId) -> Result<()> {
    let state = domain.state();
    let Some(interaction) = state.interactions.get(id) else { return Ok(()) };
    let open = state.group_members(interaction).into_iter().find(|member| !member.withdrawn
        && matches!(member.payload, InteractionPayload::Question { answer: None, .. }));
    if let Some(open) = open {
        execute(domain, &state, Command::Withdraw { interaction_id: open.id.clone() })?;
    }
    Ok(())
}

/// Nothing that waited on an elicitation survives a daemon restart, so every one still held is
/// withdrawn at start.
pub fn release_orphans(domain: &dyn Runtime) -> Result<()> {
    for (id, hold) in &domain.state().holds {
        if *hold == Hold::Elicitation {
            withdraw(domain, id)?;
        }
    }
    Ok(())
}


pub use alondra_engine_ports::admission::waits_on_user;

fn execute(domain: &dyn Runtime, state: &DomainState, command: Command) -> Result<()> {
    let envelope = CommandEnvelope {
        protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(),
        command_id: format!("hold-{}", alondra_foundation::random_hex(16)).into(),
        expected_revision: state.revision, command,
    };
    domain.execute_as_system(envelope).map(|_| ()).map_err(|error| anyhow::anyhow!("{error:?}"))
}

#[cfg(test)]
mod card_title_tests {
    use super::*;

    #[test]
    fn card_title_contract_native_plan_uses_task_metadata() {
        for body in ["- [ ] Implement the design", "# A different heading\n\n- [ ] Implement", "# Task subject\n\n- [ ] Implement"] {
            let card = hold_card(Hold::Plan, body, &[], None, Some("Task subject"));
            assert_eq!(card.title.as_deref(), Some("Task subject"));
            assert_eq!(card.need, "Review the plan");
            assert_eq!(card.content.unwrap().body, body);
        }
    }

    #[test]
    fn card_title_contract_native_questions_use_headers() {
        let questions = questions_of(&json!({"questions":[{
            "header":"Release design", "question":"Which design should ship?",
            "options":[{"label":"Atlas"},{"label":"Borealis"}]
        }]}));
        assert_eq!(questions[0].title.as_deref(), Some("Release design"));
        assert_eq!(questions[0].need, "Which design should ship?");
    }

    #[test]
    fn card_title_contract_native_plan_accepts_multiline_task_metadata() {
        let body = "- [ ] Preserve the plan literally";
        let card = hold_card(Hold::Plan, body, &[], None, Some("Fix parser\nwith tests"));
        assert_eq!(card.title.as_deref(), Some("Fix parser with tests"));
        assert_eq!(card.content.unwrap().body, body);
    }
}

#[cfg(test)]
mod own_worktree_tests {
    use super::*;
    use crate::test_support::Directory;

    fn git(dir: &Path, args: &[&str]) {
        let output = std::process::Command::new("git").current_dir(dir).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1")
            .args(["-c", "user.name=Ana", "-c", "user.email=ana@example.com"]).args(args).output().unwrap();
        assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    }

    /// The user's own checkout `main` and `wt`, a linked worktree of it in its `.claude/worktrees`
    /// that is the task's, each with a `.scratch` file; the repository's hooks folder is empty.
    fn folders() -> (Directory, String, String) {
        let dir = Directory::new();
        let (main, hooks) = (dir.join("main"), dir.join("hooks"));
        let wt = main.join(".claude/worktrees/wt");
        std::fs::create_dir_all(&main).unwrap();
        std::fs::create_dir_all(&hooks).unwrap();
        git(&main, &["init", "-q", "-b", "main"]);
        git(&main, &["commit", "-q", "--allow-empty", "-m", "Start"]);
        git(&main, &["config", "core.hooksPath", &hooks.display().to_string()]);
        git(&main, &["worktree", "add", "-q", "-b", "worktree-wt", &wt.display().to_string()]);
        for folder in [&main, &wt] {
            std::fs::create_dir_all(folder.join(".scratch")).unwrap();
            std::fs::write(folder.join(".scratch/start"), "a\n").unwrap();
            std::fs::create_dir_all(folder.join("src")).unwrap();
            std::fs::write(folder.join("src/a.rs"), "a\n").unwrap();
        }
        (dir, wt.display().to_string(), main.display().to_string())
    }

    fn carded(command: &str, cwd: &str, request: Value, worktrees: &[String], home: &Path) -> bool {
        let payload = json!({"tool": "Bash", "input": {"command": command}, "request": request, "cwd": cwd});
        let decision = sdk_decision("Task", DecisionKind::Permission, &payload, worktrees.first().map(String::as_str), worktrees, worktrees, home);
        let DecisionPrompt::Card { card, .. } = decision.prompt else { panic!("a permission is a card") };
        card.own_worktree
    }

    #[test]
    fn a_command_that_only_changes_files_of_the_tasks_own_worktree_is_marked_for_alondra_to_allow() {
        let (dir, wt, main) = folders();
        let home = dir.join("home");
        let own = [wt.clone()];
        assert!(carded("sed -i '' 's/a/b/' .scratch/start", &wt, json!({}), &own, &home));
        assert!(carded("git checkout --theirs -- src/a.rs", &wt, json!({}), &own, &home));
        assert!(!carded("rm ../main/src/a.rs", &wt, json!({}), &own, &home), "a path outside the worktree");
        assert!(!carded("sed -i '' 's/a/b/' .scratch/start", &wt, json!({"matchedAskRule": {"ruleContent": "sed:*"}}), &own, &home),
            "one of the user's rules says to ask");
        assert!(!carded("sed -i '' 's/a/b/' .scratch/start", &main, json!({}), &[main.clone()], &home), "the user's own checkout");
        assert!(!carded("sed -i '' 's/a/b/' .scratch/start", &wt, json!({}), &[], &home), "a task without open worktrees");
    }
}

#[cfg(test)]
mod antigravity_card_tests {
    use super::*;
    use crate::test_support::Directory;

    fn card_of(payload: &Value, worktrees: &[String], home: &Path) -> (String, String, Vec<String>) {
        let decision = sdk_decision("Task", DecisionKind::Permission, payload, worktrees.first().map(String::as_str), worktrees, worktrees, home);
        let DecisionPrompt::Card { options, card, .. } = decision.prompt else { panic!("a permission is a card") };
        (card.title.unwrap_or_default(), card.content.map(|content| content.body).unwrap_or_default(), options.into_iter().map(|option| option.id).collect())
    }

    /// The request a real agy sent for an edit (synthetic paths), as the host reports it.
    fn recorded_edit(worktree: &str) -> Value {
        let path = format!("{worktree}/.scratch/.gitignore");
        let tool_call = json!({"sessionUpdate": "tool_call_update", "toolCallId": "call_1", "name": "write_file", "args": {"Content": "*", "Overwrite": true, "Path": path},
            "status": "pending", "kind": "edit", "title": "File .scratch/.gitignore", "locations": [{"path": path}], "rawInput": {"Content": "*", "Overwrite": true, "Path": path},
            "content": [{"type": "diff", "path": path, "newText": "*"}]});
        let options = json!([{"optionId": "allow", "name": "Allow", "kind": "allow_once"}, {"optionId": "deny", "name": "Deny", "kind": "reject_once"}]);
        json!({"provider": "antigravity", "method": "session/request_permission", "native": {"sessionId": "40000000-0000-4000-8000-000000000001", "toolCall": tool_call, "options": options},
            "tool": "write_file", "cwd": worktree, "input": {"file_path": path, "content": "*", "options": options, "toolCall": tool_call}})
    }

    // spec: antigravity/permissions/recorded-edit-request-reads-as-a-file [unit]
    #[test]
    fn the_edit_a_real_agy_asked_for_reads_as_its_file_and_content() {
        let dir = Directory::new();
        let (need, body, options) = card_of(&recorded_edit("/Users/ana/Projects/lumo-wt"), &[], &dir.join("home"));
        assert_eq!(need, "write_file: /Users/ana/Projects/lumo-wt/.scratch/.gitignore");
        assert_eq!(body, "/Users/ana/Projects/lumo-wt/.scratch/.gitignore\n\n*");
        for json in ["toolCall", "rawInput", "options", "sessionUpdate", "{"] {
            assert!(!body.contains(json), "the card shows none of the request's JSON: {body}");
        }
        assert_eq!(options, [Hold::ALLOW, Hold::DENY]);
    }

    // spec: antigravity/sandbox/leaving-the-sandbox-asks-the-user [unit]
    // spec: antigravity/sandbox/card-offers-what-alondra-can-keep [unit]
    #[test]
    fn a_command_that_leaves_the_sandbox_offers_allowing_it_in_the_task_and_never_always() {
        let dir = Directory::new();
        let worktree = dir.join("lumo-wt");
        std::fs::create_dir_all(&worktree).unwrap();
        let worktree = worktree.display().to_string();
        let command = |line: &str, summary: &str| json!({"provider": "antigravity", "method": "session/request_permission", "tool": "run_command", "cwd": worktree,
            "input": {"command": line, "description": summary, "options": [], "toolCall": {"name": "run_command", "args": {"BypassSandbox": true, "CommandLine": line, "toolSummary": summary}}}});
        let (need, body, options) = card_of(&command("gh pr create --fill", "Open the pull request"), std::slice::from_ref(&worktree), &dir.join("home"));
        assert_eq!(need, "run_command: Open the pull request");
        assert_eq!(body, "gh pr create --fill", "a command card holds the command, which every client shows as code, without its fence");
        assert_eq!(options, [Hold::ALLOW, Hold::FOR_TASK, Hold::DENY]);
        let (_, _, options) = card_of(&command("git commit -m wip", "Commit"), std::slice::from_ref(&worktree), &dir.join("home"));
        assert_eq!(options, [Hold::ALLOW, Hold::FOR_TASK, Hold::DENY], "no «allow always», which would write a rule into agy's settings");
        let (need, _, options) = card_of(&recorded_edit("/Users/ana/notes"), std::slice::from_ref(&worktree), &dir.join("home"));
        assert_eq!(need, "write_file: /Users/ana/notes/.scratch/.gitignore");
        assert_eq!(options, [Hold::ALLOW, Hold::DENY], "a file outside the worktree offers allowing once and denying only");
    }

    #[test]
    fn a_claude_command_card_holds_the_command_and_its_risks_without_the_fence() {
        let dir = Directory::new();
        let worktree = dir.join("lumo-wt");
        std::fs::create_dir_all(&worktree).unwrap();
        let worktree = worktree.display().to_string();
        let bash = |line: &str| json!({"tool": "Bash", "cwd": worktree, "input": {"command": line}});
        let (_, body, _) = card_of(&bash("cargo fmt --check"), std::slice::from_ref(&worktree), &dir.join("home"));
        assert_eq!(body, "cargo fmt --check");
        let (_, body, _) = card_of(&bash("rm -rf /tmp/build"), std::slice::from_ref(&worktree), &dir.join("home"));
        assert!(body.ends_with("\nrm -rf /tmp/build") && !body.contains("```"), "{body}");
        assert_eq!(unfenced("ls\n```"), "ls\n```", "a lone closing fence is the command's own text");
    }
}
