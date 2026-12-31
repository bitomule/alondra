use super::*;

mod finished_work_tests;
mod merged_delivery_tests;
mod node_environment_tests;
mod spec_proposals_tests;

// spec: node-calls/spec-tools/the-tools-an-agent-loads-stay-within-their-size
#[test]
fn the_definitions_of_a_nodes_tools_stay_within_their_size() {
    let bytes = serde_json::to_string(&tools(Role::Node, "Ana")).unwrap().len();
    println!("tool definitions: {bytes} bytes");
    assert!(bytes <= 77_000, "{bytes} bytes");
}

#[test]
fn native_business_tools_require_the_private_root_mapping_and_reject_children() {
    use std::os::unix::fs::PermissionsExt;
    let directory=crate::test_support::Directory::new();std::fs::create_dir_all(&*directory).unwrap();
    let mapping=directory.join("root-thread");
    std::fs::write(&mapping,br#"{"threadId":"root-thread"}"#).unwrap();std::fs::set_permissions(&mapping,std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(require_native_root(&json!({"_meta":{"threadId":"root-thread"}}),&mapping).is_ok());
    assert!(require_native_root(&json!({"_meta":{"threadId":"child-thread"}}),&mapping).is_err());
    assert!(require_native_root(&json!({}),&mapping).is_err());
    let linked=directory.join("linked");std::os::unix::fs::symlink(&mapping,&linked).unwrap();assert!(require_native_root(&json!({"_meta":{"threadId":"root-thread"}}),&linked).is_err());
    std::fs::set_permissions(&mapping,std::fs::Permissions::from_mode(0o644)).unwrap();assert!(require_native_root(&json!({"_meta":{"threadId":"root-thread"}}),&mapping).is_err());
}

#[test]
fn native_mcp_operation_uses_native_ids_across_rpc_reconnection() {
    let metadata = json!({"_meta":{"threadId":"native-thread","sessionId":"native-session","callId":"native-call"}});
    let first = mcp_operation_identity(&metadata,&json!(1),"connection-one").unwrap();
    assert_eq!(first,mcp_operation_identity(&metadata,&json!(999),"connection-two").unwrap());
    let mut another = metadata.clone(); another["_meta"]["callId"] = json!("another-call");
    assert_ne!(first,mcp_operation_identity(&another,&json!(1),"connection-one").unwrap());
    let mut another_thread = metadata; another_thread["_meta"]["threadId"] = json!("another-thread");
    assert_ne!(first,mcp_operation_identity(&another_thread,&json!(1),"connection-one").unwrap());
}

#[test]
fn register_pr_normalizes_the_host_a_node_got_slightly_wrong() {
    for (given, expected) in [
        ("github", "github.com"),
        ("GitHub.com", "github.com"),
        ("https://github.com/", "github.com"),
        ("https://github.com/org/repo/pull/12", "github.com"),
        ("git.example.com", "git.example.com"),
    ] {
        let args = json!({"task_id":"task-a","host":given,"repository":"org/repo",
            "number":12,"head":"0123456789abcdef","base":"main","allowed_methods":["merge"]});
        let envelope = domain_envelope("register_pr", &args, "epoch", "register-one").unwrap();
        assert_eq!(envelope["command"]["host"], expected, "{given}");
        assert_eq!(envelope["command"]["pr_id"], format!("{expected}/org/repo#12"), "{given}");
    }
}

#[test]
fn register_pr_names_a_repository_with_capitals_by_its_lowercase_spelling() {
    for repository in ["acmecorp-private/Parcel", "acmecorp-private/parcel"] {
        let args = json!({"task_id":"task-a","host":"github.com","repository":repository,
            "number":65,"head":"0123456789abcdef","base":"main","allowed_methods":["merge"]});
        let envelope = domain_envelope("register_pr", &args, "epoch", "register-one").unwrap();
        assert_eq!(envelope["command"]["repository"], "acmecorp-private/parcel", "{repository}");
        assert_eq!(envelope["command"]["pr_id"], "github.com/acmecorp-private/parcel#65", "{repository}");
    }
}

#[test]
fn register_pr_tool_constructs_a_typed_command() {
    let args = json!({"data_epoch":"epoch","command_id":"register-one","expected_revision":4,
        "task_id":"task-a","pr_id":"pr-12","host":"github.com","repository":"org/repo",
        "number":12,"head":"0123456789abcdef","base":"main","allowed_methods":["merge"]});
    let envelope = domain_envelope("register_pr", &args, "epoch", "register-one").unwrap();
    assert_eq!(envelope["command"]["kind"], "register_pr");
    assert_eq!(envelope["command"]["pr_id"], "github.com/org/repo#12", "Alondra names the PR, not the node");
    assert_eq!(envelope["command"]["task_id"], "task-a");
    assert_eq!(envelope["protocol_version"], 2);
    assert!(domain_envelope("register_pr", &json!({"task_id":"task-a"}), "epoch", "register-one").is_err());
    let catalog = tools(Role::Node, "User");
    assert!(catalog.as_array().unwrap().iter().any(|tool| tool["name"] == "register_pr"));
    assert!(catalog.as_array().unwrap().iter().all(|tool| tool["name"] != "domain_command"));
    assert!(catalog.as_array().unwrap().iter().all(|tool| tool["name"] != "complete_task"));
    assert!(instructions(Role::Node, "User").contains("Alondra merges your PRs: never merge one yourself or ask User to authorize a merge"));
    assert!(instructions(Role::Node, "Ana").contains("Your terminal does not reach Ana: these tools do"));
    for role in [Role::Node, Role::Orchestrator] {
        assert!(instructions(role, "Ana").contains("and your replies in this terminal too: the apps show your last one"));
        assert!(instructions(role, "Ana").contains("Ana cannot open a file from the app"));
    }
    assert!(instructions(Role::Node, "Ana").contains("deliver with present_result and is_final true"));
    assert!(instructions(Role::Node, "Ana").contains("never install, restart or replace the Alondra daemon or CLI"));
    assert!(instructions(Role::Node, "Ana").contains("Use request_plan_mode"));
    assert!(tools(Role::Node,"Ana").as_array().unwrap().iter().any(|tool| tool["name"]=="request_plan_mode"));
    assert!(!tools(Role::Orchestrator,"Ana").as_array().unwrap().iter().any(|tool| tool["name"]=="request_plan_mode"));
    let skill = skill_text(Role::Node);
    assert!(skill.contains("A task owns every PR it opens, in any repository"));
    assert!(skill.contains("The user reviews each PR on its own card"));
    assert!(skill.contains("`ask` with the decision in `body` and the approval options, then at once `link_interaction_subject`"));
    assert!(skill.contains("The `label` of each option names what will be done, not a pronoun for it"));
    assert!(skill_text(Role::Orchestrator).contains("The `label` of each option names what will be done, not a pronoun for it"));
    let ask = tools(Role::Node, "Ana").as_array().unwrap().iter().find(|t| t["name"] == "ask").unwrap().clone();
    assert!(ask["inputSchema"].to_string().contains("Each label says what will be done"));
}

#[test]
fn the_node_validates_the_exact_tree_it_pushes_after_any_rebase_and_keeps_validation_records() {
    let skill = skill_text(Role::Node);
    assert!(skill.contains("Validate the exact tree you push before you deliver it"));
    assert!(skill.contains("A result validated before a rebase or a conflict fix is not validated"));
    assert!(skill.contains("Never delete, reset or skip a repository's validation records to get past a conflict"));
    assert!(skill.contains("resolve, validate the rebased tree as above"));
    assert!(skill.contains("resolve, validate the merged tree as above, push."));
}

#[test]
fn the_node_leaves_a_usage_limit_to_alondra_instead_of_waiting_it_out() {
    assert!(instructions(Role::Node, "Ana").contains("Never wait out a usage limit yourself: end your turn."));
    let catalog = tools(Role::Node, "Ana");
    let disk = alondra_core::machine_incident::MachineResource::Disk;
    assert_eq!(super::waiting_path(&json!({"path": "/Volumes/Build/out/server.pid"}), disk).unwrap().as_deref(), Some("/Volumes/Build/out/server.pid"));
    for (args, resource) in [(json!({"path": "out/server.pid"}), disk), (json!({"path": "/out"}), alondra_core::machine_incident::MachineResource::Memory)] {
        let refused = super::waiting_path(&args, resource).unwrap_err().to_string();
        assert!(refused.starts_with("invalid_input: path must be an absolute path"), "{refused}");
    }
    let wait = catalog.as_array().unwrap().iter().find(|t| t["name"] == "wait_for_machine").unwrap();
    assert!(wait["description"].as_str().unwrap().contains("never wait for it with sleep, cron or a background loop either: end your turn, and Alondra wakes you when Claude answers again"));
    assert_eq!(wait["inputSchema"]["required"], json!(["resource", "reason"]));
    assert_eq!(wait["inputSchema"]["properties"]["resource"]["enum"], json!(["memory", "disk", "cpu", "build_queue"]),
        "no resource names the subscription's usage");
    assert!(skill_text(Role::Node).contains("When a turn ends on a usage limit (\"You've hit your session limit\"), never wait for it yourself: no `sleep`, no cron (`CronCreate`), no loop in the background. End your turn; Alondra waits out the limit and wakes you when Claude answers again."), "the node skill says so too");
}

#[test]
fn partial_launch_plan_tools_are_orchestrator_only_and_keep_the_mission_out_of_changes() {
    let catalog = tools(Role::Orchestrator, "Ana");
    let node = tools(Role::Node, "Ana");
    for name in ["get_launch_plan", "update_launch_plan"] {
        assert!(!node.as_array().unwrap().iter().any(|tool| tool["name"] == name));
        assert!(catalog.as_array().unwrap().iter().any(|tool| tool["name"] == name));
    }
    let update = catalog.as_array().unwrap().iter().find(|tool| tool["name"] == "update_launch_plan").unwrap();
    let changes = &update["inputSchema"]["properties"]["changes"];
    assert_eq!(changes["additionalProperties"], false);
    assert_eq!(changes["required"], json!([]));
    for field in ["model", "effort", "reasoning_effort", "approach", "tags", "reason"] {
        assert!(changes["properties"][field].is_object(), "{field}");
    }
    for field in ["name", "mission", "cwd", "role", "project"] {
        assert!(changes["properties"][field].is_null(), "{field}");
    }
    assert!(skill_text(Role::Orchestrator).contains("update_launch_plan({task_id, changes: {model:"));
    assert!(skill_text(Role::Orchestrator).contains("get_launch_plan({task_id})"));
}

#[test]
fn the_node_has_cleanup_done_and_the_orchestrator_has_set_launch_plan_and_no_candidates() {
    fn names(role: Role) -> HashSet<String> { tools(role, "Ana").as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_owned()).collect() }
    let (node, orchestrator) = (names(Role::Node), names(Role::Orchestrator));
    assert!(node.contains("cleanup_done") && !orchestrator.contains("cleanup_done"));
    assert!(orchestrator.contains("set_launch_plan") && !node.contains("set_launch_plan"));
    assert!(!orchestrator.contains("candidates") && !node.contains("candidates"));
    let catalog = tools(Role::Node, "Ana");
    let cleanup = catalog.as_array().unwrap().iter().find(|tool| tool["name"] == "cleanup_done").unwrap();
    assert_eq!(cleanup["inputSchema"]["required"], json!(["task_id"]));
    let orchestrator_catalog = tools(Role::Orchestrator, "Ana");
    let plan = orchestrator_catalog.as_array().unwrap().iter().find(|tool| tool["name"] == "set_launch_plan").unwrap();
    assert_eq!(plan["inputSchema"]["required"], json!(["task_id", "launch"]));
    let send = orchestrator_catalog.as_array().unwrap().iter().find(|tool| tool["name"] == "send").unwrap();
    assert!(send["inputSchema"]["properties"].get("model").is_none(), "send takes no model");
    let create = orchestrator_catalog.as_array().unwrap().iter().find(|tool| tool["name"] == "create_task").unwrap();
    assert_eq!(create["inputSchema"]["properties"]["launch"]["required"], json!(["name", "cwd"]));
    assert!(create["inputSchema"]["required"].as_array().unwrap().contains(&json!("launch")), "a task is never created without its plan");
    let (method, path, body) = command_request("cleanup_done", &json!({"task_id": "t-1"}), "epoch").unwrap();
    assert_eq!((method, path.as_str()), ("POST", "/tasks/t-1/cleanup"));
    assert_eq!(body["data_epoch"], "epoch");
    let envelope = domain_envelope("cleanup_done", &json!({"task_id": "t-1"}), "epoch", "one").unwrap();
    assert_eq!(envelope["command"]["kind"], "confirm_cleanup");
}

// spec: task-close/undone-points/the-agent-names-the-undone-point-and-the-user-gets-one-card
#[test]
fn cleanup_done_carries_the_points_that_will_not_be_done() {
    let undone = json!([{"item": "8", "reason": "It is scheduled for 15 January"}]);
    let envelope = domain_envelope("cleanup_done", &json!({"task_id": "t-1", "not_done": undone}), "epoch", "one").unwrap();
    assert_eq!(envelope["command"]["not_done"], undone);
    for role in [Role::Node, Role::Orchestrator] {
        let catalog = tools(role, "Ana");
        let Some(tool) = catalog.as_array().unwrap().iter().find(|tool| tool["name"] == "cleanup_done").cloned() else { continue };
        assert_eq!(tool["inputSchema"]["properties"]["not_done"]["items"]["required"], json!(["item", "reason"]));
        assert!(tool["description"].as_str().unwrap().contains("never marked as done"));
    }
}

#[test]
fn the_node_declares_a_typed_task_wait_without_a_card() {
    let node = tools(Role::Node, "Ana");
    let tool = node.as_array().unwrap().iter().find(|t| t["name"] == "wait_for_tasks").unwrap();
    assert_eq!(tool["inputSchema"]["required"], json!(["task_id", "tasks"]));
    assert_eq!(tool["inputSchema"]["properties"]["tasks"]["minItems"], 1);
    assert!(!tools(Role::Orchestrator, "Ana").as_array().unwrap().iter().any(|t| t["name"] == "wait_for_tasks"));
    let args = json!({"task_id":"t-1", "tasks":["t-2", "t-3"]});
    let (method, path, body) = command_request("wait_for_tasks", &args, "epoch").unwrap();
    assert_eq!((method, path.as_str()), ("PUT", "/tasks/t-1/task-wait"));
    assert_eq!(body["tasks"], args["tasks"]);
    let envelope = domain_envelope("wait_for_tasks", &args, "epoch", "one").unwrap();
    assert_eq!(envelope["command"]["kind"], "wait_for_tasks");
    assert_eq!(envelope["command"]["tasks"], args["tasks"]);
    let command: alondra_domain_model::Command = serde_json::from_value(envelope["command"].clone()).unwrap();
    assert!(matches!(command, alondra_domain_model::Command::WaitForTasks { .. }));
    assert!(instructions(Role::Node, "Ana").contains("wait_for_tasks"));
    assert!(skill_text(Role::Node).contains("never open a question, action request or review card"));
}

#[test]
fn the_node_hands_alondra_its_commands_and_the_same_call_keeps_its_command_id() {
    let node = tools(Role::Node, "Ana");
    let tool = node.as_array().unwrap().iter().find(|t| t["name"] == "run_command").unwrap();
    assert_eq!(tool["inputSchema"]["required"], json!(["task_id", "interaction_id", "commands"]));
    assert_eq!((tool["inputSchema"]["properties"]["commands"]["minItems"].clone(), tool["inputSchema"]["properties"]["commands"]["maxItems"].clone()), (json!(1), json!(4)));
    assert!(!tools(Role::Orchestrator, "Ana").as_array().unwrap().iter().any(|t| t["name"] == "run_command"));
    let args = json!({"task_id":"t-1", "interaction_id":"t-1-run-1", "commands":[{"arguments":["make","test"], "time_limit_minutes":30}]});
    let (method, path, body) = command_request("run_command", &args, "epoch").unwrap();
    assert_eq!((method, path.as_str()), ("POST", "/tasks/t-1/command-runs"));
    assert_eq!(body["commands"], args["commands"]);
    assert_eq!(command_request("run_command", &args, "epoch").unwrap().2["command_id"], body["command_id"]);
    let envelope = domain_envelope("run_command", &args, "epoch", "one").unwrap();
    let command: alondra_domain_model::Command = serde_json::from_value(envelope["command"].clone()).unwrap();
    assert!(matches!(command, alondra_domain_model::Command::RunCommands { .. }));
    assert!(instructions(Role::Node, "Ana").contains("run_command"));
}

// spec: node-calls/agent-texts/every-guide-can-be-read
// spec: failure-review/guide/every-provider-s-agent-can-read-the-guide
#[test]
fn a_node_can_read_every_guide_its_texts_send_it_to() {
    let tools = tools(Role::Node, "Ana");
    let read_skill = tools.as_array().unwrap().iter().find(|tool| tool["name"] == "read_skill").unwrap();
    assert_eq!(read_skill["inputSchema"]["properties"]["name"]["enum"], json!(["alondra", "spec-design", "spec-validation", "failure-review"]));
}

// spec: node-calls/agent-texts/guides-name-no-orchestrator-tool
#[test]
fn the_guides_of_a_node_name_no_tool_only_the_orchestrator_has() {
    fn names(role: Role) -> HashSet<String> { tools(role, "Ana").as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap().to_owned()).collect() }
    let only_orchestrator: HashSet<String> = names(Role::Orchestrator).difference(&names(Role::Node)).cloned().collect();
    assert!(only_orchestrator.contains("publish_information"), "{only_orchestrator:?}");
    for (guide, text) in [
        ("alondra", include_str!("../../../../plugin/skills/alondra/SKILL.md")),
        ("failure-review", include_str!("../../../../plugin/skills/failure-review/SKILL.md")),
        ("spec-design", include_str!("../../../../plugin/skills/spec-design/SKILL.md")),
        ("spec-validation", include_str!("../../../../plugin/skills/spec-validation/SKILL.md")),
    ] {
        let words: HashSet<&str> = text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).collect();
        let mut named: Vec<&String> = only_orchestrator.iter().filter(|tool| if tool.contains('_') { words.contains(tool.as_str()) } else { text.contains(&format!("`{tool}`")) }).collect();
        named.sort();
        assert!(named.is_empty(), "{guide} names {named:?}");
    }
}

#[test]
fn the_section_the_effort_note_sends_the_orchestrator_to_exists() {
    assert!(skill_text(Role::Orchestrator).contains(" ## Choose the model and effort for each task "));
}

#[test]
fn only_the_node_waits_for_an_mcp_server_and_its_wait_is_a_typed_command() {
    fn names(role: Role) -> HashSet<String> { tools(role, "Ana").as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_owned()).collect() }
    assert!(names(Role::Node).contains("wait_for_mcp") && !names(Role::Orchestrator).contains("wait_for_mcp"));
    let (method, path, body) = command_request("wait_for_mcp", &json!({"task_id": "t-1", "server": "linear"}), "epoch").unwrap();
    assert_eq!((method, path.as_str(), body["server"].as_str()), ("PUT", "/tasks/t-1/mcp-wait", Some("linear")));
    let envelope = domain_envelope("wait_for_mcp", &json!({"task_id": "t-1", "server": "linear"}), "epoch", "one").unwrap();
    assert_eq!(envelope["command"]["kind"], "wait_for_mcp");
    assert!(instructions(Role::Node, "Ana").contains("A missing MCP server: wait_for_mcp."));
    assert!(skill_text(Role::Node).contains("Never call its `mcp__<server>__authenticate`"));
}

#[test]
fn only_the_node_declares_work_after_the_merge_and_a_call_without_reason_ends_it() {
    fn names(role: Role) -> HashSet<String> { tools(role, "Ana").as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_owned()).collect() }
    assert!(names(Role::Node).contains("post_merge_work") && !names(Role::Orchestrator).contains("post_merge_work"));
    let (method, path, body) = command_request("post_merge_work", &json!({"task_id": "t-1", "reason": "release.sh"}), "epoch").unwrap();
    assert_eq!((method, path.as_str(), body["reason"].as_str()), ("PUT", "/tasks/t-1/post-merge-work", Some("release.sh")));
    let envelope = domain_envelope("post_merge_work", &json!({"task_id": "t-1"}), "epoch", "one").unwrap();
    assert_eq!(envelope["command"], json!({"kind": "declare_post_merge_work", "task_id": "t-1"}));
}

#[test]
fn a_wait_after_the_merge_names_tasks_and_pull_requests_alondra_resolves() {
    let args = json!({"task_id": "t-1", "reason": "publish beta 59", "waits_for": ["t-fix", "Bitomule/Alondra#1142", "https://github.com/bitomule/alondra/pull/7"]});
    let (_, _, body) = command_request("post_merge_work", &args, "epoch").unwrap();
    assert_eq!(body["waits_for"], json!([
        {"kind": "task", "task_id": "t-fix"},
        {"kind": "pull_request", "repository": "bitomule/alondra", "number": 1142},
        {"kind": "pull_request", "repository": "bitomule/alondra", "number": 7},
    ]));
    let tool = tools(Role::Node, "Ana").as_array().unwrap().iter().find(|t| t["name"] == "post_merge_work").cloned().unwrap();
    assert!(tool["description"].as_str().unwrap().contains("waits_for"), "{tool}");
}

#[test]
fn create_task_carries_its_launch_plan_in_the_typed_command() {
    let args = json!({"task_id": "t-2", "request_id": "r-1", "title": "Next", "review_prs": false, "dependencies": ["t-1"], "stack": null,
        "launch": {"name": "app/next", "cwd": "/tmp", "model": "sonnet", "reason": "clear"}});
    let (method, path, body) = command_request("create_task", &args, "epoch").unwrap();
    assert_eq!((method, path.as_str()), ("POST", "/requests/r-1/tasks"));
    assert_eq!(body["launch"], json!({"name": "app/next", "cwd": "/tmp", "model": "sonnet", "reason": "clear"}));
    assert!(body.get("kind").is_none() && body["task_id"] == "t-2");
    let envelope = domain_envelope("create_task", &args, "epoch", "one").unwrap();
    assert_eq!(envelope["command"]["launch"]["name"], "app/next", "the domain sees the plan");
}

#[test]
fn a_request_an_open_task_covers_closes_folded_into_that_task() {
    let catalog = tools(Role::Orchestrator, "Ana");
    let close = catalog.as_array().unwrap().iter().find(|tool| tool["name"] == "close_request").unwrap();
    assert_eq!(close["inputSchema"]["properties"]["folded_into"]["type"], "string");
    let args = json!({"request_id": "r-waiting", "answer": "Task «Release an idle node» carries it.", "headline": "Added to an open task", "folded_into": "t-idle", "outcome": "folded"});
    let envelope = domain_envelope("close_request", &args, "epoch", "one").unwrap();
    let command: alondra_domain_model::Command = serde_json::from_value(envelope["command"].clone()).unwrap();
    assert!(matches!(command, alondra_domain_model::Command::CloseRequest { folded_into: Some(ref task), .. } if task.0 == "t-idle"), "{command:?}");
    assert!(skill_text(Role::Orchestrator).contains("close it with `close_request` and `folded_into`"));
}

#[test]
fn a_request_existing_tasks_cover_closes_naming_them() {
    let catalog = tools(Role::Orchestrator, "Ana");
    let close = catalog.as_array().unwrap().iter().find(|tool| tool["name"] == "close_request").unwrap();
    assert_eq!(close["inputSchema"]["properties"]["covered_by"]["type"], "array");
    assert_eq!(close["inputSchema"]["required"], json!(["request_id", "outcome"]), "every close says what came of the request");
    let args = json!({"request_id": "r-again", "answer": "Task «Release an idle node» already did it.", "headline": "Already done", "covered_by": ["t-idle"], "outcome": "covered"});
    let envelope = domain_envelope("close_request", &args, "epoch", "one").unwrap();
    let command: alondra_domain_model::Command = serde_json::from_value(envelope["command"].clone()).unwrap();
    assert!(matches!(command, alondra_domain_model::Command::CloseRequest { ref covered_by, outcome: Some(alondra_domain_model::CloseOutcome::Covered), .. }
        if covered_by == &[alondra_domain_model::TaskId::from("t-idle")]), "{command:?}");
    assert!(skill_text(Role::Orchestrator).contains("`covered_by`"));
}

#[test]
fn launch_and_every_launch_plan_take_the_tasks_tags() {
    let catalog = tools(Role::Orchestrator, "Ana");
    let tool = |name: &str| catalog.as_array().unwrap().iter().find(|tool| tool["name"] == name).cloned().unwrap();
    for tags in [tool("launch")["inputSchema"]["properties"]["tags"].clone(), tool("create_task")["inputSchema"]["properties"]["launch"]["properties"]["tags"].clone(),
        tool("set_launch_plan")["inputSchema"]["properties"]["launch"]["properties"]["tags"].clone()] {
        assert_eq!(tags["required"], json!(["kind"]));
        assert_eq!(tags["properties"]["kind"]["enum"], json!(["feature", "fix", "refactor", "tests", "docs", "migration", "design", "review", "release", "research"]));
        assert_eq!(tags["properties"]["areas"]["items"]["enum"], json!(["ui", "daemon", "data", "build"]));
        assert_eq!(tags["properties"]["risks"]["items"]["enum"], json!(["concurrency", "security", "data_migration", "unclear_spec", "user_visible"]));
    }
    let args = json!({"task_id": "t-1", "request_id": "r-1", "title": "Docs", "review_prs": false, "dependencies": [], "stack": null,
        "launch": {"name": "app/docs", "cwd": "/tmp", "tags": {"kind": "docs", "areas": ["ui"]}}});
    let envelope = domain_envelope("create_task", &args, "epoch", "one").unwrap();
    assert_eq!(envelope["command"]["launch"]["tags"], json!({"kind": "docs", "areas": ["ui"]}), "the domain keeps the plan's tags");
}

#[test]
fn the_machine_answer_shows_the_available_models_table_before_the_rest() {
    let text = machine_text(json!({"available_models": "Available models: model | efforts\nclaude/sonnet | medium\n", "machine": {"memory": "fine"}})).unwrap();
    assert!(text.starts_with("Available models: model | efforts\nclaude/sonnet | medium\n\n{"), "{text}");
    assert!(!text.contains("available_models") && text.contains("\"memory\": \"fine\""), "{text}");
    let without = machine_text(json!({"available_models": null, "machine": {}})).unwrap();
    assert!(without.starts_with('{') && !without.contains("available_models"), "{without}");
}

/// Claude Code passes the model at most 2 KB of a server's instructions and of each tool's
/// description, and cuts the rest with «[truncated]».
#[test]
fn instructions_and_every_tool_description_fit_what_claude_code_passes_on() {
    const LIMIT: usize = 2048;
    let user = "Alexandra Montgomery";
    for role in [Role::Node, Role::Orchestrator] {
        let text = instructions(role, user);
        assert!(text.len() <= LIMIT, "instructions: {} bytes", text.len());
        for tool in tools(role, user).as_array().unwrap() {
            let description = tool["description"].as_str().unwrap();
            assert!(description.len() <= LIMIT, "{}: {} bytes", tool["name"], description.len());
        }
    }
}

#[test]
fn the_orchestrator_instructions_say_one_node_per_task_and_never_mention_reuse() {
    let text = instructions(Role::Orchestrator, "Ana");
    for old in ["candidates", "model_mismatch", "fits", "free node"] {
        assert!(!text.contains(old), "{old}");
    }
    assert!(text.contains("A node works on one Task for its whole life and closes with it"));
    assert!(text.contains("each with its launch plan"));
    assert!(skill_text(Role::Orchestrator).contains("`create_task` refuses a task without `launch` (`name`, `cwd`"));
    let node = skill_text(Role::Node);
    assert!(node.contains("call `cleanup_done`") && node.contains("When Alondra tells you your task was cancelled, stop"));
}

#[test]
fn domain_producer_capability_has_the_existing_bearer_format() {
    assert!(validate_domain_bearer(&"a".repeat(64)).is_ok());
    for invalid in ["a".repeat(63), "A".repeat(64), "g".repeat(64), " ".repeat(64)] {
        assert!(validate_domain_bearer(&invalid).is_err());
    }
}

#[test]
fn catalogs_expose_typed_commands_by_actor_without_internal_or_user_operations() {
    fn names(role: Role) -> HashSet<String> { tools(role,"User").as_array().unwrap().iter().map(|t|t["name"].as_str().unwrap().to_owned()).collect() }
    let node=names(Role::Node); let orchestrator=names(Role::Orchestrator);
    for c in [&node,&orchestrator] { for hidden in ["domain_command","register_agent","observe_agent","authorize_merge","mark_read","submit_feedback","accept_delivery","observe_pr_state","create_schedule"] { assert!(!c.contains(hidden),"{hidden}"); } }
    for n in ["register_pr","present_result","create_document","record_verdict"] { assert!(node.contains(n),"{n}"); }
    assert!(orchestrator.contains("set_relations") && !node.contains("set_relations"), "only the orchestrator relates tasks");
    assert!(orchestrator.contains("absorb_task") && !node.contains("absorb_task"), "only the orchestrator moves work between tasks");
    assert!(!orchestrator.contains("record_verdict"), "only a node gives a verdict");
    for n in ["complete_task","claim_merge_authorization"] { assert!(!node.contains(n),"{n}: Alondra merges and completes"); }
    for n in ["create_request","close_request","create_task","assign_task","set_dependencies","link_task_document"] { assert!(orchestrator.contains(n),"{n}"); }
    for n in ["create_task","close_request","link_task_document"] { assert!(!node.contains(n),"{n}"); }
    for n in ["present_result","complete_task","register_pr","claim_merge_authorization"] { assert!(!orchestrator.contains(n),"{n}"); }
    for n in ["launch","send","interrupt","machine","daemon_log","schedule_create","tasks_in_progress","node"] { assert!(orchestrator.contains(n)); assert!(!node.contains(n)); }
    assert!(node.contains("wait_for_machine")); assert!(!orchestrator.contains("wait_for_machine"));
    let open_cards=|role| tools(role,"Ana").as_array().unwrap().iter().find(|t|t["name"]=="open_cards").cloned().expect("open_cards");
    assert_eq!(open_cards(Role::Node)["inputSchema"]["required"],json!(["task_id"]));
    assert_eq!(open_cards(Role::Orchestrator)["inputSchema"]["required"],json!([]));
    let orchestrator_catalog=tools(Role::Orchestrator,"Ana");
    let launch=orchestrator_catalog.as_array().unwrap().iter().find(|t|t["name"]=="launch").unwrap();
    assert_eq!(launch["inputSchema"]["required"],json!(["task"])); assert!(launch["inputSchema"]["properties"].get("request_id").is_none());
    assert_eq!(launch["inputSchema"]["properties"]["replace"]["type"],"boolean");
    assert!(launch["description"].as_str().unwrap().contains("replace: true"), "launch says how to move a live task to another model");
    for name in ["launch","send"] {
        let tool=orchestrator_catalog.as_array().unwrap().iter().find(|t|t["name"]==name).unwrap();
        assert_eq!(tool["inputSchema"]["properties"]["approach"]["enum"],json!(["solo","subagents","workflow"]),"{name}");
        assert_eq!(tool["inputSchema"]["properties"]["reason"]["type"],"string","{name}");
    }
    let node_catalog=tools(Role::Node,"Ana");
    let pr=node_catalog.as_array().unwrap().iter().find(|t|t["name"]=="register_pr").unwrap();
    assert_eq!(pr["inputSchema"]["properties"]["number"]["type"],"integer"); assert!(pr["inputSchema"]["properties"].get("command").is_none());
    let ask=node_catalog.as_array().unwrap().iter().find(|t|t["name"]=="ask").unwrap();
    assert_eq!(ask["inputSchema"]["properties"]["scope"]["properties"]["kind"]["const"],"task");
    assert_eq!(ask["inputSchema"]["properties"]["attachments"]["type"],"array");
    for tool in node_catalog.as_array().unwrap().iter().chain(orchestrator_catalog.as_array().unwrap()) {
        for internal in ["data_epoch", "command_id", "expected_revision"] {
            assert!(tool["inputSchema"]["properties"].get(internal).is_none(),
                "{internal} leaked through {}", tool["name"]);
        }
    }
    let answer=node_catalog.as_array().unwrap().iter().find(|t|t["name"]=="answer_question").unwrap();
    assert_eq!(answer["inputSchema"]["properties"]["inputs"]["additionalProperties"]["oneOf"][0]["properties"]["kind"]["const"],"text");
}

#[test]
fn overview_with_hundreds_of_tasks_fits_the_mcp_response_budget() {
    let tasks: Vec<Value> = (0..500).map(|i| json!({"id": format!("task-{i:04}"), "title": "A task with a reasonably descriptive title", "state": "working", "request": "request"})).collect();
    let raw = json!({"tasks": tasks, "requests": [{"id":"request", "state":"working", "text":"Build these tasks"}]});
    for all in [false, true] {
        let text = serde_json::to_string(&overview::overview(&raw, &json!({"all":all})).unwrap()).unwrap();
        let reply = json!({"content":[{"type":"text", "text":text}]});
        assert!(serde_json::to_vec(&reply).unwrap().len() <= 24 * 1024, "all={all}: {} bytes", serde_json::to_vec(&reply).unwrap().len());
    }
}

#[test]
fn the_tasks_in_progress_and_node_answers_read_through_the_8ccd131_summaries() {
    let answer = json!({
        "nodes": [{"session_id": "agent-a", "name": "Instance A", "short_id": "", "project": "App", "state": "working", "alive": true, "in_daemon": false}],
        "open_questions": [{"id": "q", "title": "Ship?", "node_name": "Instance A", "to_orchestrator": false, "action": false, "session_id": "agent-a"}],
        "reports": [{"id": "info", "title": "Found it", "kind": "notice", "read": false, "node_name": "Instance A", "session_id": "agent-a"}],
        "orchestrator_messages": [{"id": 3, "text": "New request", "handed_at": null}],
        "requests": [{"id": "r", "state": "working", "text": "Make the editor readable"}],
        "tasks": [{"id": "t1", "title": "Colours", "state": "running", "request": "r", "depends_on": [], "assignee": {"session_id": "agent-a"}}],
        "machine": {"cpus": 10}, "usage": null,
    });
    let summary = overview::overview(&answer, &json!({})).unwrap();
    assert_eq!(summary["nodes"]["items"][0]["name"], "Instance A");
    assert_eq!(summary["open_questions"]["items"][0]["id"], "q");
    assert_eq!(summary["unread_reports"]["items"][0]["id"], "info");
    assert_eq!(summary["orchestrator_messages"]["items"][0]["id"], "3");
    assert_eq!(summary["tasks"]["items"][0]["repo"], "App");
    assert_eq!(summary["tasks"]["items"][0]["request"], "r");
    let node = json!({"node": {"name": "Instance A", "state": "working", "alive": true},
        "questions": [{"id": "q", "title": "Ship?", "status": "open", "blocking": false}, {"id": "old", "title": "Before", "status": "answered"}],
        "reports": [{"id": "info", "title": "Found it", "kind": "notice", "read": false}],
        "messages": [{"id": 4, "from": "alondra", "text": "Answer", "handed_at": null}], "timeline": []});
    let view = node_view(&node, Page::Recent);
    assert_eq!(view["node"]["name"], "Instance A");
    assert_eq!(view["open_questions"].as_array().unwrap().len(), 1);
    assert_eq!(view["messages"][0]["id"], 4);
}

#[test]
fn catalogs_and_instructions_leave_merging_to_alondra() {
    for role in [Role::Node, Role::Orchestrator] {
        let catalog = tools(role, "User");
        assert!(catalog.as_array().unwrap().iter().all(|tool|
            tool["name"] != "domain_cursor" && tool["name"] != "merge_authorization"));
        let instructions = instructions(role, "User");
        assert!(!instructions.contains("domain_cursor"));
        assert!(!instructions.contains("data_epoch") && !instructions.contains("expected_revision"));
        assert!(!instructions.contains("claim_merge_authorization") && !instructions.contains("complete_task"));
        assert!(instructions.contains("never process jargon, steps Alondra takes itself"));
    }
}

#[test]
fn the_domain_catalog_is_selected_before_a_bearer_handoff() {
    let catalog = tools(Role::Orchestrator, "User");
    let tools = catalog.as_array().unwrap();
    let ask = tools.iter().find(|tool| tool["name"] == "ask").unwrap();
    assert!(ask["inputSchema"]["properties"].get("interaction_id").is_some());
    assert!(ask["inputSchema"]["properties"].get("command").is_none());
    assert!(tools.iter().all(|tool| tool["name"] != "report" && tool["name"] != "define"));
}

#[test]
fn each_server_dispatch_rejects_the_other_servers_mutations() {
    let client = Client::new(CALL_TIMEOUT);
    assert!(call_node(&client, "create_task", &json!({})).is_err());
    assert!(call_orchestrator(&client, "present_result", &json!({})).is_err());
    assert!(call_node(&client, "domain_command", &json!({})).is_err());
    assert!(call_orchestrator(&client, "authorize_merge", &json!({})).is_err());
}

#[test]
fn nodes_are_told_to_ask_choices_before_delivering_never_inside_the_result() {
    let node = tools(Role::Node, "Alice");
    let present = node.as_array().unwrap().iter().find(|tool| tool["name"] == "present_result").unwrap();
    assert!(present["description"].as_str().unwrap()
        .contains("Ask any open choices before delivering: acceptance does not answer them"));
    assert!(skill_text(Role::Node).contains("ask it with `ask` before you deliver: each choice a question with the option you recommend"));
}

#[test]
fn named_dispatch_builds_a_strict_typed_envelope() {
    let valid = json!({"data_epoch":"epoch","command_id":"one","expected_revision":7,
        "task_id":"task-a","interaction_id":"delivery-a","body":"Done",
        "targets":[{"kind":"text","text":"Done"}],"is_final":true});
    let envelope = domain_envelope("present_result", &valid, "epoch", "one").unwrap();
    assert_eq!(envelope["protocol_version"], 2);
    assert_eq!(envelope["command"]["kind"], "present_result");
    assert_eq!(envelope["command"]["task_id"], "task-a");
    assert!(
        domain_envelope(
            "present_result",
            &json!({"data_epoch":"epoch","command_id":"x",
        "expected_revision":0,"task_id":"t","interaction_id":"i","body":"x",
        "targets":[],"is_final":true,"surprise":true}),
            "epoch",
            "x",
        )
        .is_err()
    );
    assert!(domain_envelope("domain_command", &valid, "epoch", "one").is_err());
}

#[test]
fn a_final_result_carries_the_plan_s_points_with_their_evidence() {
    let mark = json!({"item":"1","evidence":[{"kind":"commit","value":"3f2a1c9"},{"kind":"test","value":"bazel test //crates/core:alondra_core_test","detail":"713 passed"}]});
    let args = |mark: Value| json!({"task_id":"task-a","interaction_id":"delivery-a","need":"Review the fix","body":"Done",
        "content":{"kind":"report","body":"Done"},"targets":[{"kind":"text","text":"Done"}],"is_final":true,"checklist":[mark]});
    let envelope = domain_envelope("present_result", &args(mark), "epoch", "one").unwrap();
    assert_eq!(envelope["command"]["checklist"][0]["evidence"][1]["detail"], "713 passed");
    assert!(domain_envelope("present_result", &args(json!({"item":"1","evidence":[{"kind":"vibes","value":"trust me"}]})), "epoch", "one").is_err());
    let catalog = tools(Role::Node, "Ana");
    let schema = catalog.as_array().unwrap().iter().find(|tool| tool["name"] == "present_result").unwrap();
    let kinds = &schema["inputSchema"]["properties"]["checklist"]["items"]["properties"]["evidence"]["items"]["properties"]["kind"]["enum"];
    assert_eq!(kinds, &json!(["commit", "test", "command", "screenshot", "pr", "file", "link", "scenario"]));
}

#[test]
fn nodes_can_present_a_release_pr_with_only_the_completed_checklist_points() {
    let catalog = tools(Role::Node, "Ana");
    let find = |name: &str| catalog.as_array().unwrap().iter().find(|tool| tool["name"] == name).unwrap();
    let work = domain_envelope("post_merge_work", &json!({"task_id":"release", "reason":"Publish and install after merge"}), "epoch", "declare").unwrap();
    assert_eq!(work["command"]["kind"], "declare_post_merge_work");
    assert_eq!(work["command"]["reason"], "Publish and install after merge");
    let checklist: Vec<Value> = (1..=3).map(|n| json!({"item":n.to_string(), "evidence":[{"kind":"commit","value":"abcdef0"}]})).collect();
    let envelope = domain_envelope("present_result", &json!({
        "task_id":"release", "interaction_id":"release-review", "title":"Release ready for review", "language":"en",
        "content":{"kind":"report","body":"The PR is ready. Publication and installation follow the merge."},
        "targets":[{"kind":"pull_request"}], "is_final":true, "checklist":checklist,
    }), "epoch", "present").unwrap();
    assert_eq!(envelope["command"]["checklist"].as_array().unwrap().len(), 3);
    assert_eq!(envelope["command"]["targets"], json!([{"kind":"pull_request"}]));
    assert!(find("present_result")["description"].as_str().unwrap().contains("omitted points remain pending"));
    assert!(find("post_merge_work")["description"].as_str().unwrap().contains("every point and its evidence"));
    assert!(find("present_result")["inputSchema"]["properties"]["checklist"]["description"].as_str().unwrap().contains("After the merge"));
    assert!(skill_text(Role::Node).contains("omitted points stay pending"));
}

#[test]
fn a_presented_pr_may_leave_its_id_and_head_for_alondra_to_fill() {
    let args = json!({"task_id":"task-a","interaction_id":"delivery-a","need":"Review the fix","body":"Done",
        "content":{"kind":"report","body":"Done"},
        "targets":[{"kind":"pull_request"}],"is_final":true});
    let envelope = domain_envelope("present_result", &args, "epoch", "one").unwrap();
    assert_eq!(envelope["command"]["targets"][0], json!({"kind":"pull_request"}));
}

#[test]
fn separate_servers_advertise_distinct_method_catalogs() {
    let node = tools(Role::Node, "User");
    let orchestrator = tools(Role::Orchestrator, "User");
    fn names(tools: &Value) -> HashSet<&str> {
        tools.as_array().unwrap().iter()
            .filter_map(|tool| tool["name"].as_str()).collect()
    }
    let node_names = names(&node);
    let orchestrator_names = names(&orchestrator);
    assert!(!node_names.contains("tasks_in_progress"));
    assert!(!node_names.contains("launch"));
    assert!(orchestrator_names.contains("tasks_in_progress"));
    assert!(orchestrator_names.contains("launch"));
}

/// `launch` and `send` with a task wait for a start under way, then launch: the 30 s every
/// call had gave up first, and the orchestrator's retry made a second node.
#[test]
fn a_call_that_may_wait_for_a_launch_outlasts_it_and_the_one_before_it() {
    for tool in ["launch", "send"] {
        assert!(call_timeout(tool) > alondra_core::LAUNCH_TIMEOUT * 2, "{tool}: {:?}", call_timeout(tool));
    }
    assert_eq!(call_timeout("ask"), CALL_TIMEOUT);
    assert_eq!(call_timeout("create_task"), CALL_TIMEOUT);
}

#[test]
fn the_configured_name_reaches_every_text_a_node_reads() {
    for role in [Role::Node, Role::Orchestrator] {
        let text = format!("{} {}", instructions(role, "Mostafa"), tools(role, "Mostafa"));
        assert!(text.contains("Mostafa") && !text.contains("Alice"), "{text}");
    }
}

const SAID: &str = "Phase 1 is merged and deployed; the TUI, the Mac and the iPhone show notices inside their PR card.";
const ASKED: &str = "Approved, start with phase 1 and open the PR when it builds and its checks pass.";

fn every_text(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Array(a) => a.iter().for_each(|x| every_text(x, out)),
        Value::Object(o) => o.values().for_each(|x| every_text(x, out)),
        _ => out.extend(is_text(v).cloned()),
    }
}

fn assert_no_text_repeats(v: &Value) {
    let mut all = vec![];
    every_text(v, &mut all);
    let mut seen = HashSet::new();
    for t in &all {
        assert!(seen.insert(t), "repeated: {t}\n{v:#}");
    }
}

fn event(seq: u64, body: Value) -> Value {
    json!({"seq": seq, "at": seq * 1000, "event": body})
}

fn heartbeat(seq: u64) -> Value {
    event(seq, json!({"type": "daemon_seen", "session_id": "s", "short_id": "s", "state": "idle", "last_text": SAID, "last_prompt": ASKED, "updated_at": seq}))
}

/// A long-lived node as the daemon returns it: newest first, the watcher's heartbeats each
/// repeating the last message, and one question, report and message of each kind.
fn detail(timeline: Vec<Value>) -> Value {
    let mut timeline = timeline;
    timeline.reverse();
    json!({
        "node": {"name": "alondra/plan", "short_id": "s", "session_id": "s", "state": "working", "alive": true,
                 "last_message": SAID, "last_prompt": ASKED, "turn": 7},
        "questions": [
            {"id": 1, "title": "Which phase goes first, the card rules or stacked PRs?", "status": "answered", "asked_at": 1},
            {"id": 2, "title": "Test the new card on the iPhone and say whether it reads well", "status": "open", "action": true, "steps": ["Open the inbox"], "asked_at": 2}
        ],
        "reports": [
            {"id": 3, "title": "Phase 0 is done and every card now carries its node's mission", "kind": "final", "read": true, "created_at": 3},
            {"id": 4, "title": "The stacked PR support still waits on its last fix from review", "kind": "notice", "read": false, "created_at": 4}
        ],
        "messages": [
            {"id": 5, "from": "user", "text": "Start with phase 1 once the checks of the previous PR are green", "handed_at": 5},
            {"id": 6, "from": "orchestrator", "text": "Report kind final when the PR is open, with its link in links", "handed_at": null}
        ],
        "timeline": timeline
    })
}

fn long_lived() -> Vec<Value> {
    let mut t = vec![event(1, json!({"type": "hook", "event": "UserPromptSubmit", "prompt": ASKED}))];
    t.extend((2..32).map(heartbeat));
    t.push(event(32, json!({"type": "hook", "event": "Stop", "last_message": SAID})));
    t.push(event(33, json!({"type": "question_asked", "id": 2, "title": "Test the new card on the iPhone and say whether it reads well"})));
    t
}

#[test]
fn node_gives_the_last_message_once_and_collapses_heartbeats() {
    let v = node_view(&detail(long_lived()), Page::Recent);
    let text = v.to_string();
    assert_eq!(text.matches(SAID).count(), 1, "{v:#}");
    assert_no_text_repeats(&v);
    let events = v["recent_events"].as_array().unwrap();
    assert_eq!(events.iter().filter(|e| e["type"] == "daemon_seen").count(), 1, "30 identical heartbeats are one event: {v:#}");
    assert_eq!(events.iter().map(|e| e["seq"].as_u64().unwrap()).collect::<Vec<_>>(), vec![1, 2, 32, 33], "oldest first");
    assert_eq!(v["open_questions"].as_array().unwrap().iter().map(|q| q["id"].as_u64().unwrap()).collect::<Vec<_>>(), vec![2]);
    assert_eq!(v["open_questions"][0]["action"], true, "actions are open questions too");
    assert_eq!(v["reports"].as_array().unwrap().len(), 1, "only the unread report");
    assert_eq!(v["messages"].as_array().unwrap().len(), 1, "only the message not yet typed in");
    assert_eq!(v["hidden"], json!({"closed_questions": 1, "read_reports": 1, "delivered_messages": 1, "see_them_with": "node with history: true"}));
}

#[test]
fn node_shows_a_heartbeat_again_when_something_in_it_changes() {
    let mut t = long_lived();
    t.push(event(34, json!({"type": "daemon_seen", "state": "working", "last_text": SAID, "updated_at": 34})));
    let v = node_view(&detail(t), Page::Recent);
    let seen: Vec<&Value> = v["recent_events"].as_array().unwrap().iter().filter(|e| e["type"] == "daemon_seen").collect();
    assert_eq!(seen.len(), 2, "{v:#}");
    assert_eq!(seen[1]["state"], "working");
    assert_no_text_repeats(&v);
}

#[test]
fn node_keeps_only_the_newest_distinct_events() {
    let t: Vec<Value> = (1..=40).map(|i| event(i, json!({"type": "hook", "event": "PreToolUse", "tool_summary": format!("Bash cargo test --package alondra --lib mcp::tests number {i}")}))).collect();
    let v = node_view(&detail(t), Page::Recent);
    let seqs: Vec<u64> = v["recent_events"].as_array().unwrap().iter().map(|e| e["seq"].as_u64().unwrap()).collect();
    assert_eq!(seqs, (29..=40).collect::<Vec<_>>());
    assert_eq!(v["hidden"]["earlier_events"], true);
}

#[test]
fn history_reaches_every_question_report_message_and_event() {
    let v = node_view(&detail(long_lived()), Page::History { before: None });
    assert_no_text_repeats(&v);
    let ids = |k: &str| v[k].as_array().unwrap().iter().map(|x| x["id"].as_u64().unwrap()).collect::<Vec<_>>();
    assert_eq!(ids("closed_questions"), vec![1]);
    assert_eq!(ids("open_questions"), vec![2]);
    assert_eq!(ids("reports"), vec![3, 4]);
    assert_eq!(ids("messages"), vec![5, 6]);
    assert_eq!(v["events"].as_array().unwrap().len(), 4);
    assert!(v.get("hidden").is_none() && v.get("earlier_events").is_none(), "{v:#}");
}

#[test]
fn history_pages_back_through_events_the_daemon_has() {
    let page = Page::History { before: None };
    let mut t: Vec<Value> = (1..=page.window() as u64)
        .map(|i| event(i, json!({"type": "hook", "event": "PreToolUse", "tool_summary": format!("Read crates/alondra/src/mcp.rs lines {i} to {}", i + 40)})))
        .collect();
    t.push(event(1000, json!({"type": "hook", "event": "Stop", "last_message": SAID})));
    let first = node_view(&detail(t.split_off(t.len() - page.window())), page);
    let cursor = first["events"][0]["seq"].as_u64().unwrap();
    assert_eq!(first["events"].as_array().unwrap().len(), page.shown());
    assert_eq!(first["earlier_events"]["see_them_with"], format!("node with before: {cursor}"));

    let older: Vec<Value> = t.into_iter().chain((2..cursor).map(|i| event(i, json!({"type": "hook", "event": "PreToolUse", "tool_summary": format!("Read crates/alondra/src/mcp.rs lines {i} to {}", i + 40)})))).filter(|e| e["seq"].as_u64().unwrap() < cursor).collect();
    let next = node_view(&detail(older), Page::History { before: Some(cursor) });
    assert_eq!(next["node"], json!({"name": "alondra/plan", "short_id": "s"}), "a later page does not repeat the node");
    assert!(next.get("reports").is_none() && next.get("closed_questions").is_none());
    assert_eq!(next["events"].as_array().unwrap().last().unwrap()["seq"], cursor - 1, "it continues right where the first page stopped");
    assert_no_text_repeats(&next);
}
