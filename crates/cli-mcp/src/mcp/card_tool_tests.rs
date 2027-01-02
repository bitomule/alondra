use super::*;
use alondra_domain_model::DomainError;

mod antigravity_nodes_tests;
mod pr_records_tests;
mod validation_verdicts_tests;

fn tool(role: Role, name: &str) -> Value {
    tools(role, "Ana").as_array().unwrap().iter().find(|t| t["name"] == name)
        .unwrap_or_else(|| panic!("{name} is missing")).clone()
}

fn required(tool: &Value) -> Vec<String> {
    tool["inputSchema"]["required"].as_array().unwrap().iter().map(|r| r.as_str().unwrap().to_owned()).collect()
}

fn place() -> Value {
    json!({"interaction_id":"card-1","scope":{"kind":"task","task_id":"t-1"},"recipient":{"kind":"user"}})
}

fn with(extra: Value) -> Value {
    let mut args = place();
    args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    if args.get("questions").is_none() && args.get("title").is_none() {
        args["title"] = json!("Release design");
    }
    args
}

fn built(name: &str, args: Value) -> Value {
    domain_envelope(name, &args, "epoch", "id").unwrap_or_else(|e| panic!("{name}: {e}"))["command"].clone()
}

#[test]
fn card_title_contract_is_advertised_to_both_roles() {
    for role in [Role::Node, Role::Orchestrator] {
        for tool in tools(role, "User").as_array().unwrap() {
            if tool["inputSchema"]["properties"].get("need").is_none() { continue; }
            assert_eq!(tool["inputSchema"]["properties"]["title"]["maxLength"], alondra_domain_model::CardSpec::TITLE_MAX);
            let help = tool["description"].as_str().unwrap();
            assert!(help.contains("Correct:") && help.contains("Incorrect:") && help.contains("never wording"));
        }
    }
    let node = tools(Role::Node, "User");
    let mut args = with(json!({"title":"Release design","need":"Choose a design","why":"The release needs one","language":"es",
        "blocking":true,"options":[{"id":"a","label":"Atlas"},{"id":"b","label":"Borealis"}],"content":{"kind":"options","body":"# Release design\n\nAtlas or Borealis."}}));
    assert_eq!(check_arguments(&node, "ask", &args), Ok(()));
    assert_eq!(built("ask", args.clone())["card"]["content"]["body"], args["content"]["body"]);
    args.as_object_mut().unwrap().remove("title");
    let missing = check_arguments(&node, "ask", &args).unwrap_err();
    assert!(missing.contains("title"), "{missing}");
    args["title"] = json!(42);
    let wrong = check_arguments(&node, "ask", &args).unwrap_err();
    assert!(wrong.contains("title") && wrong.contains("string"), "{wrong}");
    let orchestrator = tools(Role::Orchestrator, "User");
    let notice = with(json!({"title":"Release design","need":"Read this update",
        "content":{"kind":"report","body":"The release uses Atlas."}}));
    assert_eq!(check_arguments(&orchestrator, "publish_information", &notice), Ok(()));
    let command = built("publish_information", notice);
    assert_eq!(command["body"], "The release uses Atlas.");
    assert_eq!(command["card"]["content"]["body"], "The release uses Atlas.");
}

const OPTIONS: &str = r#"[{"id":"a","label":"Atlas","inputs":[]},{"id":"b","label":"Borealis","inputs":[]}]"#;

fn options() -> Value {
    serde_json::from_str(OPTIONS).unwrap()
}

#[test]
fn each_card_tool_requires_the_words_of_its_card() {
    let table: [(&str, &[&str]); 7] = [
        ("ask", &["why", "blocking"]),
        ("request_action", &["need", "why", "verify", "blocking"]),
        ("request_input", &["need", "why", "kind", "blocking"]),
        ("request_test", &["need", "why", "where", "steps", "works", "fails"]),
        ("present_result", &["task_id", "targets", "is_final"]),
        ("withdraw", &["interaction_id"]),
        ("answer_clarification", &["id"]),
    ];
    for (name, fields) in table {
        let found = required(&tool(Role::Node, name));
        for field in fields {
            assert!(found.iter().any(|f| f == field), "{name} must require {field}: {found:?}");
        }
    }
    assert!(!required(&tool(Role::Node, "present_result")).iter().any(|f| f == "need"), "Alondra writes a result's need");
    for name in ["ask", "request_action", "request_input", "request_test"] {
        let properties = &tool(Role::Node, name)["inputSchema"]["properties"];
        assert_eq!(properties["need"]["maxLength"], 90, "{name}");
        assert_eq!(properties["need"]["minLength"], 1, "{name}");
    }
    let ask = tool(Role::Node, "ask");
    let properties = &ask["inputSchema"]["properties"];
    assert_eq!(properties["why"]["maxLength"], 240);
    assert_eq!(properties["content"]["required"], json!(["kind", "body"]));
    assert_eq!(properties["content"]["properties"]["summary"]["maxLength"], 60);
    for field in ["recommended", "blocking", "blocks", "replaces", "options"] {
        assert!(properties.get(field).is_some(), "ask lacks {field}");
    }
    assert!(tool(Role::Node, "request_action")["inputSchema"]["properties"].get("steps").is_some());
    assert_eq!(tool(Role::Node, "request_input")["inputSchema"]["properties"]["kind"]["enum"], json!(["file", "text", "secret"]));
}

#[test]
fn every_node_card_tool_requires_the_language_its_card_is_written_in() {
    for name in ["ask", "request_action", "request_input", "request_test", "present_result"] {
        let node = tool(Role::Node, name);
        assert!(required(&node).iter().any(|f| f == "language"), "{name} must require language");
        assert_eq!(node["inputSchema"]["properties"]["language"]["enum"], json!(["en", "es"]), "{name}");
    }
    for name in ["ask", "request_action", "request_input", "publish_information"] {
        assert!(tool(Role::Orchestrator, name)["inputSchema"]["properties"].get("language").is_none(), "{name}");
    }
    let node = tools(Role::Node, "Ana");
    let without = with(json!({"need":"Choose a design","why":"The release needs one","blocking":true,"options":options()}));
    let refused = check_arguments(&node, "ask", &without).unwrap_err();
    assert!(refused.contains("language"), "{refused}");
}

#[test]
fn the_declared_language_goes_on_the_card_or_on_the_group() {
    let single = built("ask", with(json!({"need":"Choose a design","why":"The release needs one","blocking":true,"options":options(),"language":"es"})));
    assert_eq!(single["card"]["language"], "es");
    assert!(single.get("language").is_none());
    let result = built("present_result", json!({"task_id":"t-1","interaction_id":"card-1","title":"Release fix","need":"Review the fix","body":"Done","targets":[{"kind":"text","text":"Done"}],"is_final":false,"language":"es"}));
    assert_eq!(result["card"]["language"], "es");
    let question = |title: &str| json!({"title":title,"question":"Which one?","options":options(),"why":"It decides the release"});
    let group = built("ask", with(json!({"why":"Two things","blocking":true,"questions":[question("Name"), question("Channel")],"language":"en"})));
    assert_eq!(group["language"], "en");
    assert!(group.get("card").is_none());
}

#[test]
fn the_catalogs_have_no_way_to_authorize_and_the_orchestrator_alone_raises_problems() {
    for role in [Role::Node, Role::Orchestrator] {
        for hidden in ["request_authorization", "authorize", "authorize_merge"] {
            assert!(tools(role, "Ana").as_array().unwrap().iter().all(|t| t["name"] != hidden), "{hidden}");
        }
    }
    let problem = tool(Role::Orchestrator, "raise_problem");
    assert_eq!(required(&problem), ["interaction_id", "scope", "need", "why", "options", "title"]);
    assert!(tools(Role::Node, "Ana").as_array().unwrap().iter().all(|t| t["name"] != "raise_problem"));
    assert!(call_node(&Client::new(CALL_TIMEOUT), "raise_problem", &json!({})).is_err());
    for name in ["ask", "request_action", "request_input", "publish_information", "withdraw", "withdraw_question", "answer_clarification"] {
        tool(Role::Orchestrator, name);
    }
    assert!(tool(Role::Node, "withdraw_question")["description"].as_str().unwrap().contains("Alias of withdraw"));
}

#[test]
fn each_tool_descriptions_say_when_to_use_it_and_where_long_text_goes() {
    for name in ["ask", "request_action", "request_input", "request_test", "present_result"] {
        let description = tool(Role::Node, name)["description"].as_str().unwrap().to_owned();
        assert!(description.contains("Ana"), "{name} names the user");
    }
    assert!(tool(Role::Node, "ask")["description"].as_str().unwrap().contains("Prefer a recommendation"));
    assert!(tool(Role::Node, "ask")["description"].as_str().unwrap().contains("never in why"));
    assert!(tool(Role::Node, "ask")["inputSchema"]["properties"]["why"]["description"].as_str().unwrap().contains("Long text goes in content"));
    let node = instructions(Role::Node, "Ana");
    for tool in ["request_input", "request_test", "replaces"] {
        assert!(node.contains(tool), "{tool}");
    }
    assert!(node.contains("never a permission") && node.contains("do not proceed"));
    let skill = skill_text(Role::Node);
    assert!(skill.contains("`answer_clarification`") && skill.contains("`withdraw`") && skill.contains("never in `why`"));
    let orchestrator = instructions(Role::Orchestrator, "Ana");
    assert!(orchestrator.contains("close_request (headline and answer, outcome answered)") && !orchestrator.contains("before close_request") && orchestrator.contains("raise_problem"));
}

#[test]
fn every_card_is_decided_from_the_card_alone_never_from_the_chat() {
    let cards = [(Role::Node, "ask"), (Role::Node, "request_action"), (Role::Node, "present_result"), (Role::Orchestrator, "ask"), (Role::Orchestrator, "request_action"), (Role::Orchestrator, "publish_information")];
    for (role, name) in cards {
        let text = tool(role, name)["description"].as_str().unwrap().to_owned();
        assert!(text.contains("Every card is decided without reading your chat: Ana sees only the card"), "{text}");
        assert!(text.contains("the proposed text and the current one") && text.contains("never a summary"), "{text}");
        assert!(text.contains("Each option says what happens if it is chosen, and the recommended one why"), "{text}");
        assert!(text.contains("Never refer to the chat") && text.contains("whether someone who sees only this card can decide"), "{text}");
    }
    for role in [Role::Node, Role::Orchestrator] {
        assert!(instructions(role, "Ana").contains("Every card is decided without reading your chat: Ana sees only the card"));
        let skill = skill_text(role);
        assert!(skill.contains("Every card is decided from the card alone") && skill.contains("promotional text for Quill"));
    }
}

#[test]
fn the_node_skill_allows_the_lease_push_without_asking_and_forbids_improvising() {
    let skill = skill_text(Role::Node);
    for words in ["It is allowed even if your harness lists `git push --force` or `-f` as denied", "without opening a card",
        "state the exact command and the denial message", "no `git merge -s ours`"] {
        assert!(skill.contains(words), "{words}");
    }
}

#[test]
fn the_orchestrator_skill_chooses_models_from_the_table_and_never_by_brand() {
    let skill = skill_text(Role::Orchestrator);
    for rule in ["Give every task `tags` on `launch` and in every launch plan", "`machine` starts with the Available models table",
        "or one the request text names (\"use Codex\"), is the model", "Exclude a model for clearly worse measured quality only when both it and the better model have at least 5 tasks of that kind",
        "A task tagged `concurrency`, `security` or `data_migration` takes the model with the best measured results for its kind",
        "Never by brand reputation", "`reason` cites the row"] {
        assert!(skill.contains(rule), "{rule}");
    }
    let lower = skill.to_lowercase();
    for brand_rule in ["opus, effort", ", sonnet)", "one sonnet task", "alondra models"] {
        assert!(!lower.contains(brand_rule), "{brand_rule}");
    }
}

#[test]
fn plans_and_launches_name_the_model_with_its_provider() {
    let skill = skill_text(Role::Orchestrator);
    assert!(skill.contains("Name the model with its provider in every launch plan and `launch`: `claude/opus`, `codex/gpt-…`, `antigravity/gemini-…`"), "the skill says how a plan names its model");
    for model in [tool(Role::Orchestrator, "launch")["inputSchema"]["properties"]["model"]["description"].clone(),
        tool(Role::Orchestrator, "create_task")["inputSchema"]["properties"]["launch"]["properties"]["model"]["description"].clone(),
        tool(Role::Orchestrator, "set_launch_plan")["inputSchema"]["properties"]["launch"]["properties"]["model"]["description"].clone()] {
        let text = model.as_str().unwrap();
        assert!(text.contains("claude/opus") && text.contains("antigravity/") && text.contains("refused when more than one provider offers it"), "{text}");
    }
}

#[test]
fn a_notice_says_what_it_means_for_the_user_and_never_answers_claude_or_maintenance() {
    let notice = tool(Role::Orchestrator, "publish_information")["description"].as_str().unwrap().to_owned();
    assert!(notice.contains("only when knowing it helps Ana") && notice.contains("never script names, task ids or internal steps"), "{notice}");
    assert!(notice.contains("An answer to a message from Claude or a maintenance message never becomes a notice for Ana"), "{notice}");
    let result = tool(Role::Node, "present_result")["description"].as_str().unwrap().to_owned();
    assert!(result.contains("what the result means for Ana in plain words, never script names, task ids or internal steps"), "{result}");
}

#[test]
fn a_node_has_no_notice_tool_and_is_told_what_to_use_instead() {
    assert!(tools(Role::Node, "Ana").as_array().unwrap().iter().all(|t| t["name"] != "publish_information"));
    tool(Role::Orchestrator, "publish_information");
    let client = Client::new(CALL_TIMEOUT);
    let refused = call_node(&client, "publish_information", &with(json!({"need":"Done","body":"All green"}))).unwrap_err().to_string();
    assert!(refused.starts_with("forbidden: Nodes don't send notices."), "{refused}");
    assert!(refused.contains("use ask") && refused.contains("present_result"), "{refused}");
    for role in [Role::Node, Role::Orchestrator] {
        assert!(tools(role, "Ana").as_array().unwrap().iter().all(|t| t["name"] != "propose"));
    }
    for refused in [call_node(&client, "propose", &json!({})), call_orchestrator(&client, "propose", &json!({}))] {
        let refused = refused.unwrap_err().to_string();
        assert!(refused.starts_with("forbidden: Nodes don't send notices.") && refused.contains("use ask"), "{refused}");
    }
    let text = call_node(&client, "answer_clarification", &json!({"id":"card-1","text":"Because"})).unwrap_err().to_string();
    assert!(text.starts_with("forbidden: Nodes don't send notices."), "{text}");
    let node = tool(Role::Node, "answer_clarification");
    assert!(node["inputSchema"]["properties"].get("text").is_none());
    assert!(tool(Role::Orchestrator, "answer_clarification")["inputSchema"]["properties"].get("text").is_some());
}

#[test]
fn a_notice_or_result_sent_with_only_a_body_carries_it_as_the_cards_content() {
    let body = "Ejecútalo una vez en el terminal del Mac:\n\n```\ncp ~/.claude.json ~/.claude.json.bak && python3 - <<'PY'\nprint(\"Confiados\")\nPY\n```\n\nSi clonas repos nuevos, vuelve a ejecutarlo.";
    let notice = built("publish_information", with(json!({"need":"Pega este comando en el terminal","body":body})));
    assert_eq!(notice["card"]["content"], json!({"kind":"report","body":body}));
    assert_eq!(notice["body"], body);
    let result = built("present_result", json!({"task_id":"t-1","interaction_id":"card-1","need":"Read the answer","targets":[{"kind":"text","text":"done"}],"is_final":true,"body":body}));
    assert_eq!(result["card"]["content"], json!({"kind":"report","body":body}));
    let headline_only = built("publish_information", with(json!({"need":"The build is green","body":"The build is green"})));
    assert_eq!(headline_only["card"]["content"]["body"], "The build is green", "a supplied body is preserved literally");
    let own = built("publish_information", with(json!({"need":"Run it","body":body,"content":{"kind":"command","body":"ls"}})));
    assert_eq!(own["card"]["content"], json!({"kind":"command","body":"ls"}), "the node's own content wins");
}

#[test]
fn each_card_tool_builds_the_card_of_its_kind() {
    let cases = [
        ("ask", with(json!({"need":"Pick a name","why":"The release needs one","options":options(),"blocking":true})), "ask_question", "decide"),
        ("request_action", with(json!({"need":"Rotate the key","why":"It leaked","verify":"I call the API","blocking":true})), "request_action", "do"),
        ("request_input", with(json!({"need":"Send the API key","why":"The build needs it","kind":"secret","destination":{"file":".env","variable":"API_KEY"},"blocking":true})), "ask_question", "provide"),
        ("request_test", a_test(json!({})), "ask_question", "test"),
        ("publish_information", with(json!({"need":"The build is green","body":"All 400 tests pass"})), "publish_information", "know"),
        ("present_result", json!({"task_id":"t-1","interaction_id":"card-1","need":"Review the parser","targets":[{"kind":"text","text":"done"}],"is_final":true,"content":{"kind":"report","body":"Done"}}), "present_result", "review"),
        ("present_result", json!({"task_id":"t-1","interaction_id":"card-1","need":"Phase 1 is in","targets":[{"kind":"text","text":"done"}],"is_final":false}), "present_result", "know"),
    ];
    for (name, args, command_kind, card_kind) in cases {
        let command = built(name, args);
        assert_eq!(command["kind"], command_kind, "{name}");
        assert_eq!(command["card"]["kind"], card_kind, "{name}");
        for flat in ["need", "why", "where", "what", "size", "steps", "verify"] {
            assert!(command.get(flat).is_none(), "{name} leaks {flat} outside the card");
        }
        let role = if name == "publish_information" { Role::Orchestrator } else { Role::Node };
        let invalid = check_arguments(&tools(role, "Ana"), name, &with(json!({})));
        assert!(invalid.is_err(), "{name} without its fields must be refused");
    }
}

#[test]
fn a_problem_carries_its_cause_on_the_card() {
    let command = built("raise_problem", json!({
        "interaction_id":"card-1","scope":{"kind":"task","task_id":"t-1"},
        "need":"Launch of the parser failed","why":"Nothing starts the task","options":options(),"cause":"launch:t-12"
    }));
    assert_eq!(command["card"]["cause"], "launch:t-12");
    assert!(command.get("cause").is_none());
}

#[test]
fn a_card_carries_what_the_node_said_and_nothing_invented() {
    let command = built("ask", with(json!({
        "need":"Pick a name","why":"The release needs one","options":options(),"blocking":false,
        "recommended":"a","replaces":"old-card","blocks":[{"kind":"pull_request","pr_id":"pr-1"}],
        "content":{"kind":"options","summary":"2 names","body":"Atlas is shorter"}
    })));
    let card = &command["card"];
    assert_eq!((card["need"].as_str(), card["why"].as_str(), card["recommended"].as_str(), card["replaces"].as_str()),
        (Some("Pick a name"), Some("The release needs one"), Some("a"), Some("old-card")));
    assert_eq!(card["blocks"][0]["pr_id"], "pr-1");
    assert_eq!(card["content"]["summary"], "2 names");
    assert_eq!(command["body"], "Atlas is shorter", "the long part is the body, not a derivation of it");

    let without = built("ask", with(json!({"options":options(),"blocking":false,"body":"A long text\n\nthat used to become the need"})));
    assert_eq!((without["card"]["need"].as_str(), without["card"]["why"].as_str()), (Some(""), Some("")),
        "a missing need is not read from the body: alondrad refuses it with the field and the fix");
    assert!(without["card"].get("content").is_none());

    let parsed: alondra_domain_model::CommandEnvelope = serde_json::from_value(
        domain_envelope("ask", &with(json!({"need":"Pick a name","why":"Why","options":options(),"blocking":false})), "epoch", "id").unwrap(),
    ).unwrap();
    assert!(matches!(parsed.command, alondra_domain_model::Command::AskQuestion { .. }));
}

#[test]
fn an_ask_with_several_questions_is_one_group_of_questions_each_with_its_own_options() {
    let args = with(json!({
        "why":"The release needs all three","blocking":true,
        "questions":[
            {"question":"Which name?","options":options(),"recommended":"a","why":"It goes on the tag"},
            {"question":"Ship it today?","options":[{"id":"y","label":"Yes (Recommended)","inputs":[]},{"id":"n","label":"No","inputs":[]}]},
        ]
    }));
    let envelope = domain_envelope("ask", &args, "epoch", "id").unwrap();
    assert_eq!(envelope["command"]["kind"], "ask_questions");
    assert_eq!(resource_target("ask", &args).unwrap(), ("POST", "/question-groups".to_owned()));
    let command = &envelope["command"];
    assert!(command.get("card").is_none() && command.get("options").is_none(), "no card of its own");
    let questions = command["questions"].as_array().unwrap();
    assert_eq!((questions[0]["need"].as_str(), questions[0]["why"].as_str(), questions[0]["recommended"].as_str()),
        (Some("Which name?"), Some("It goes on the tag"), Some("a")));
    assert_eq!(questions[1]["options"][0]["label"], "Yes", "the mark is taken off the label");
    assert_eq!(questions[1]["recommended"], "y", "and becomes the recommendation");
    let parsed: alondra_domain_model::CommandEnvelope = serde_json::from_value(envelope).unwrap();
    let alondra_domain_model::Command::AskQuestions { questions, blocking, .. } = parsed.command else { panic!("ask questions") };
    assert_eq!((questions.len(), blocking), (2, true));
}

#[test]
fn an_ask_that_names_a_check_of_a_person_carries_no_card_of_the_agent() {
    const LOOK: &str = "billing/refund-screen [capture]";
    let mut args = with(json!({"judges":LOOK,"why":"The capture changed","blocking":true}));
    args.as_object_mut().unwrap().remove("title");
    let envelope = domain_envelope("ask", &args, "epoch", "id").unwrap();
    assert_eq!(resource_target("ask", &args).unwrap(), ("POST", "/questions".to_owned()));
    let parsed: alondra_domain_model::CommandEnvelope = serde_json::from_value(envelope).unwrap();
    let alondra_domain_model::Command::AskJudgment { judges, why, blocking, asked, .. } = parsed.command else { panic!("ask a judgment") };
    assert_eq!((judges.as_str(), why.as_str(), blocking, asked), (LOOK, "The capture changed", true, None));
    let refused = domain_envelope("ask", &with(json!({"judges":LOOK,"title":"Does it look right?","options":options()})), "epoch", "id").unwrap_err().to_string();
    assert!(refused.contains("does not go with judges"), "{refused}");
    assert!(tool(Role::Node, "ask")["inputSchema"]["properties"].get("judges").is_some());
    assert!(tool(Role::Orchestrator, "ask")["inputSchema"]["properties"].get("judges").is_none(), "only a validator asks for it");
}

#[test]
fn a_suggestion_is_a_question_for_the_orchestrator_with_its_fixed_answers() {
    assert!(!required(&tool(Role::Node, "suggest")).contains(&"recipient".to_owned()));
    assert!(tools(Role::Orchestrator, "Ana").as_array().unwrap().iter().all(|t| t["name"] != "suggest"));
    let built = built("suggest", with(json!({"what":"The README names the old flag","where":"README.md:12",
        "why_not_mine":"This task only touches the CLI","detail":"Seen while reading the docs"})));
    assert_eq!(domain_envelope("suggest", &with(json!({"what":"w","where":"x","why_not_mine":"y"})), "epoch", "id").unwrap()["command"]["kind"], "ask_question");
    assert_eq!(built["recipient"], json!({"kind":"orchestrator"}), "never the user, whatever the node sent");
    assert_eq!(built["blocking"], false);
    assert_eq!(built["card"]["kind"], "propose");
    assert_eq!(built["card"]["title"], "The README names the old flag");
    assert_eq!(built["card"]["need"], "Consider this suggestion");
    assert_eq!(built["card"]["why"], "This task only touches the CLI");
    assert_eq!(built["card"]["content"]["body"], "Where: README.md:12\n\nSeen while reading the docs");
    let ids: Vec<&str> = built["options"].as_array().unwrap().iter().map(|o| o["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["yours", "discarded", "new_task"]);
    let missing = domain_envelope("suggest", &with(json!({"what":"w","why_not_mine":"y"})), "epoch", "id").unwrap_err().to_string();
    assert!(missing.contains("what, where and why_not_mine are required"), "{missing}");
}

#[test]
fn the_orchestrator_settles_a_suggestion_with_one_typed_decision() {
    assert!(tools(Role::Orchestrator, "Ana").as_array().unwrap().iter().any(|t| t["name"] == "settle_suggestion"));
    assert!(tools(Role::Node, "Ana").as_array().unwrap().iter().all(|t| t["name"] != "settle_suggestion"));
    let args = json!({"interaction_id":"p-1","decision":{"kind":"new_task","task_id":"t-readme","request_id":"r-readme",
        "title":"Update the README flag","launch":{"name":"readme","cwd":"/tmp"}}});
    let (method, path, body) = command_request("settle_suggestion", &args, "epoch").unwrap();
    assert_eq!((method, path.as_str()), ("POST", "/interactions/p-1/settlement"));
    assert_eq!(body["decision"]["task_id"], "t-readme");
    let parsed: alondra_domain_model::CommandEnvelope = serde_json::from_value(domain_envelope("settle_suggestion", &args, "epoch", "id").unwrap()).unwrap();
    assert!(matches!(parsed.command, alondra_domain_model::Command::SettleSuggestion {
        decision: alondra_domain_model::SuggestionDecision::NewTask { .. }, .. }));
    let words = json!({"interaction_id":"p-1","decision":{"kind":"later","text":"It goes as a separate task"}});
    assert!(domain_envelope("settle_suggestion", &words, "epoch", "id").unwrap_err().to_string().starts_with("invalid_input"));
    let reasonless = json!({"interaction_id":"p-1","decision":{"kind":"discard"}});
    assert!(domain_envelope("settle_suggestion", &reasonless, "epoch", "id").is_err());
}

#[test]
fn the_orchestrator_settles_a_held_plan_with_one_typed_outcome() {
    assert!(tools(Role::Orchestrator, "Ana").as_array().unwrap().iter().any(|t| t["name"] == "settle_plan_review"));
    assert!(tools(Role::Node, "Ana").as_array().unwrap().iter().all(|t| t["name"] != "settle_plan_review"));
    let args = json!({"task_id":"t-c","review_id":"q-1","outcome":{"kind":"plan_changed","launch":{"name":"phase-c","cwd":"/tmp","mission":"Use 512 px prints"},
        "reason":"The user chose 512 px prints"}});
    let (method, path, body) = command_request("settle_plan_review", &args, "epoch").unwrap();
    assert_eq!((method, path.as_str()), ("POST", "/tasks/t-c/plan-review"));
    assert_eq!(body["outcome"]["launch"]["mission"], "Use 512 px prints");
    let parsed: alondra_domain_model::CommandEnvelope = serde_json::from_value(domain_envelope("settle_plan_review", &args, "epoch", "id").unwrap()).unwrap();
    assert!(matches!(parsed.command, alondra_domain_model::Command::SettlePlanReview {
        outcome: alondra_domain_model::PlanReviewOutcome::PlanChanged { .. }, .. }));
    let reasonless = json!({"task_id":"t-c","review_id":"q-1","outcome":{"kind":"unchanged"}});
    assert!(domain_envelope("settle_plan_review", &reasonless, "epoch", "id").is_err());
    let kept = json!({"task_id":"t-c","review_id":"q-1","outcome":{"kind":"later","reason":"Ask the user"}});
    assert!(domain_envelope("settle_plan_review", &kept, "epoch", "id").unwrap_err().to_string().starts_with("invalid_input"));
}

#[test]
fn the_orchestrator_settles_a_stopped_node_with_one_closed_outcome() {
    assert!(tools(Role::Orchestrator, "Ana").as_array().unwrap().iter().any(|t| t["name"] == "settle_stall"));
    assert!(tools(Role::Node, "Ana").as_array().unwrap().iter().all(|t| t["name"] != "settle_stall"));
    let args = json!({"case_id":"stalled-t-1-turn-2","task_id":"t","outcome":{"kind":"instruct","text":"Present PR #12"}});
    let (method, path, body) = command_request("settle_stall", &args, "epoch").unwrap();
    assert_eq!((method, path.as_str()), ("POST", "/tasks/t/stall-settlement"));
    assert_eq!(body["outcome"]["text"], "Present PR #12");
    let parsed: alondra_domain_model::CommandEnvelope = serde_json::from_value(domain_envelope("settle_stall", &args, "epoch", "id").unwrap()).unwrap();
    assert!(matches!(parsed.command, alondra_domain_model::Command::SettleStall {
        outcome: alondra_domain_model::StallOutcome::Instruct { .. }, .. }));
    let words = json!({"case_id":"stalled-t-1-turn-2","task_id":"t","outcome":{"kind":"ask_the_user","text":"What next?"}});
    assert!(domain_envelope("settle_stall", &words, "epoch", "id").unwrap_err().to_string().starts_with("invalid_input"), "no free-text outcome");
    let resultless = json!({"case_id":"stalled-t-1-turn-2","task_id":"t","outcome":{"kind":"close"}});
    assert!(domain_envelope("settle_stall", &resultless, "epoch", "id").is_err());
}

#[test]
fn one_question_in_questions_is_the_single_decision_and_a_label_never_carries_the_recommendation() {
    let args = with(json!({"need":"Pick","why":"Why","blocking":true,
        "questions":[{"question":"Which name?","options":options(),"recommended":"b"}]}));
    let folded = built("ask", args.clone());
    assert_eq!((folded["card"]["recommended"].as_str(), folded["options"].as_array().map(Vec::len)), (Some("b"), Some(2)));
    assert_eq!(domain_envelope("ask", &args, "epoch", "id").unwrap()["command"]["kind"], "ask_question");
    let marked = built("ask", with(json!({"need":"Pick","why":"Why","blocking":true,
        "options":[{"id":"a","label":"Atlas (Recommended)","inputs":[]},{"id":"b","label":"Borealis","inputs":[]}]})));
    assert_eq!(marked["options"][0]["label"], "Atlas");
    assert_eq!(marked["card"]["recommended"], "a");
    let chosen = built("ask", with(json!({"need":"Pick","why":"Why","blocking":true,"recommended":"b",
        "options":[{"id":"a","label":"Atlas (Recommended)","inputs":[]},{"id":"b","label":"Borealis","inputs":[]}]})));
    assert_eq!(chosen["card"]["recommended"], "b", "the node's own choice wins");
    let two = || json!([{"question":"A?","options":options()},{"question":"B?","options":options()}]);
    for bad in [
        json!({"why":"w","blocking":true,"options":options(),"questions":two()}),
        json!({"why":"w","blocking":true,"questions":"A?"}),
        json!({"why":"w","blocking":true,"questions":[{"question":"A?","options":options(),"hint":"x"},{"question":"B?","options":options()}]}),
        json!({"why":"w","blocking":true,"replaces":"old","questions":two()}),
    ] {
        assert!(domain_envelope("ask", &with(bad.clone()), "epoch", "id").is_err(), "{bad}");
    }
    let schema = tool(Role::Node, "ask")["inputSchema"]["properties"]["questions"].clone();
    assert_eq!((schema["maxItems"].as_u64(), schema["items"]["required"].clone()), (Some(4), json!(["title", "question", "options"])));
}

#[test]
fn the_fixed_choices_of_the_card_tools() {
    let ids = |command: &Value| command["options"].as_array().unwrap().iter().map(|o| o["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    let test = built("request_test", a_test(json!({})));
    assert_eq!(ids(&test), ["works", "fails"]);
    assert_eq!(test["blocking"], false);
    assert!(test["card"].get("content").is_none());
    assert_eq!(test["card"]["test"], json!({"where":"Build 41","steps":["Open the login","Sign in twice"],"works":"You are in","fails":"You see an error"}));
    assert_eq!(test["card"]["why"], "The login changed");
    let input = built("request_input", with(json!({"need":"Send the key","why":"Needed","kind":"file","blocking":true})));
    assert_eq!(ids(&input), ["skip"], "the value comes as the answer written on the card");
    assert!(input["card"].get("secret_destination").is_none());
    let secret = built("request_input", with(json!({"need":"Send the key","why":"Needed","kind":"secret","blocking":true,"destination":{"file":".env","variable":"STRIPE_KEY"}})));
    assert_eq!(secret["card"]["secret_destination"], json!({"file":".env","variable":"STRIPE_KEY"}));
    let action = built("request_action", with(json!({"need":"Rotate","why":"Leaked","verify":"I call it","blocking":false,"steps":["Open the console","Rotate it"]})));
    assert_eq!(ids(&action), ["done", "cannot"]);
    assert_eq!(action["card"]["content"], json!({"kind":"steps","body":"1. Open the console\n2. Rotate it"}));
    let alone = built("request_action", with(json!({"need":"Rotate","why":"Leaked","blocking":false,"content":{"kind":"report","body":"The key leaked in the log."}})));
    assert_eq!(alone["card"]["content"], json!({"kind":"report","body":"The key leaked in the log."}));
    let both = built("request_action", with(json!({"need":"Open the ports","why":"Holepunch test","blocking":false,
        "content":{"kind":"report","body":"Relay at 203.0.113.7\n"},"steps":["Open UDP 4433","Open UDP 4434"]})));
    assert_eq!(both["card"]["content"], json!({"kind":"report","body":"Relay at 203.0.113.7\n\n1. Open UDP 4433\n2. Open UDP 4434"}),
        "steps sent beside content are never dropped");
    let command = built("request_action", with(json!({"need":"Run it","why":"Probe","blocking":false,
        "content":{"kind":"command","body":"nc -u 203.0.113.7 4433"},"steps":["Run it on the Mac"]})));
    assert_eq!(command["card"]["content"], json!({"kind":"report","body":"```\nnc -u 203.0.113.7 4433\n```\n\n1. Run it on the Mac"}),
        "a command keeps its fence when steps follow it");
    assert_eq!(action["card"]["verify"], "I call it");
    for card in [&test, &input, &action] {
        assert!(card["options"].as_array().unwrap().iter().all(|option| option.get("inputs").is_none()),
            "an option is a button that answers when pressed: {card}");
    }
}

#[test]
fn a_card_carries_the_markdown_files_it_lists_and_never_reads_a_mention() {
    let pointer = "Plan completo: docs/relay-plan.md (PR #975, sin fusionar).\n\nPASOS:\n0. Medir.";
    let mentioned = built("ask", with(json!({"need":"Aprueba el plan de conexión rápida","why":"Son 8 tareas","options":options(),"blocking":false,
        "content":{"kind":"document","body":pointer}})));
    assert_eq!(mentioned["card"]["content"]["body"], pointer, "a mention is never read nor refused");
    assert!(mentioned["card"].get("files").is_none());
    let refused = domain_envelope("ask", &with(json!({"need":"Aprueba el plan","why":"Son 8 tareas","options":options(),"blocking":false,
        "files":["docs/relay-plan.md"]})), "epoch", "id").unwrap_err().to_string();
    assert!(refused.starts_with("invalid_input: files: docs/relay-plan.md cannot be read"), "{refused}");
    let outside = domain_envelope("ask", &with(json!({"need":"Aprueba","why":"x","options":options(),"blocking":false,"files":["/etc/a.md"]})), "epoch", "id").unwrap_err().to_string();
    assert!(outside.contains("not a Markdown file of your worktree"), "{outside}");
    let worktree = tempfile::tempdir().unwrap();
    std::fs::create_dir(worktree.path().join("docs")).unwrap();
    std::fs::write(worktree.path().join("docs/relay-plan.md"), "# Plan\n\n- [ ] Medir").unwrap();
    std::fs::write(worktree.path().join("notes.md"), "Notas").unwrap();
    let files = vec!["notes.md".to_owned(), "docs/relay-plan.md".to_owned()];
    assert_eq!(with_files(pointer, &files, Some(worktree.path())).unwrap(),
        format!("{pointer}\n\n---\n\n## notes.md\n\nNotas\n\n---\n\n## docs/relay-plan.md\n\n### Plan\n\n- ☐ Medir"));
    assert_eq!(with_files("", &files[..1], Some(worktree.path())).unwrap(), "---\n\n## notes.md\n\nNotas");
    assert_eq!(with_files("Nada que incluir", &[], Some(worktree.path())).unwrap(), "Nada que incluir");
    for name in ["ask", "request_action", "request_input", "request_test", "present_result"] {
        let files = &tool(Role::Node, name)["inputSchema"]["properties"]["files"];
        assert!(files["description"].as_str().unwrap().contains("a path you mention in need, why, content or plan is never read"), "{name}: {files}");
    }
}

#[test]
fn a_node_is_told_that_finishing_is_present_result_with_the_whole_report_never_an_ask() {
    let node = instructions(Role::Node, "Ana");
    assert!(node.contains("Use ask only for a real decision whose options change what you do next"), "{node}");
    let skill = skill_text(Role::Node);
    assert!(skill.contains("It never announces that your work is ready, never shows a report or a plan for the user to read, and never points at a file"));
    assert!(skill.contains("written out, never a path to the file that holds it"));
    assert!(skill.contains("An `ask` that says the work is done is not a delivery"));
    let ask = tool(Role::Node, "ask")["description"].as_str().unwrap().to_owned();
    assert!(ask.contains("Reports go through present_result; plans through native plan mode."), "{ask}");
    let result = tool(Role::Node, "present_result")["description"].as_str().unwrap().to_owned();
    assert!(result.contains("Finishing is always present_result, never an ask."), "{result}");
    assert!(result.contains("written out in its body, never a path or a pasted document: Ana cannot open files from the app"), "{result}");
    let content = tool(Role::Node, "present_result")["inputSchema"]["properties"]["content"]["description"].as_str().unwrap_or_default().to_owned();
    assert!(content.contains("A separate document (a plan, a design, a spec) is never pasted here"), "{content}");
    assert!(skill.contains("a document it goes with (a plan, a design, a spec) is never pasted"));
}

#[test]
fn content_a_node_calls_a_plan_is_a_report_whatever_its_body() {
    let kind_of = |body: &str| built("ask", with(json!({"need":"Fix the badge","why":"Stuck","options":options(),"blocking":false,"content":{"kind":"plan","body":body}})))["card"]["content"]["kind"].clone();
    assert_eq!(kind_of("- Relay: add a push type\n- Daemon: send it\n- App: lower the badge"), "report");
    assert_eq!(kind_of("1. a\n2. b\nNotas"), "report");
    assert_eq!(kind_of("1. Relay\n2. Daemon"), "report");
    assert_eq!(kind_of("Today the push raises the number, nothing lowers it."), "report");
    let asked = built("ask", with(json!({"need":"Pick","why":"Why","options":options(),"blocking":false,"content":{"kind":"plan","body":"Prose only"}})));
    assert_eq!(asked["card"]["content"]["kind"], "report");
    let kept = built("ask", with(json!({"need":"Fix","why":"Stuck","options":options(),"blocking":false,"content":{"kind":"diagnosis","body":"- a"}})));
    assert_eq!(kept["card"]["content"]["kind"], "diagnosis");
    assert!(!content_schema()["properties"]["kind"]["enum"].as_array().unwrap().contains(&json!("plan")));
}

/// The arguments of a whole test, with `changed` put over them; a null takes the part out.
fn a_test(changed: Value) -> Value {
    let mut args = with(json!({"need":"Try the login","why":"The login changed","where":"Build 41",
        "steps":["1. Open the login","Sign in twice"],"works":"You are in","fails":"You see an error","language":"en"}));
    let fields = args.as_object_mut().unwrap();
    for (key, value) in changed.as_object().unwrap() {
        match value {
            Value::Null => { fields.remove(key); }
            _ => { fields.insert(key.clone(), value.clone()); }
        }
    }
    args
}

fn test_refusal(args: &Value) -> String {
    check_arguments(&tools(Role::Node, "User"), "request_test", args)
        .and_then(|()| domain_envelope("request_test", args, "epoch", "id").map(drop).map_err(|error| error.to_string()))
        .expect_err("a refusal")
}

// spec: card-reading/test-card/a-request-without-one-of-its-parts-goes-back-to-the-agent
#[test]
fn a_test_without_one_of_its_parts_is_refused_by_its_name() {
    assert_eq!(check_arguments(&tools(Role::Node, "User"), "request_test", &a_test(json!({}))), Ok(()));
    for part in ["why", "where", "steps", "works", "fails"] {
        let error = test_refusal(&a_test(json!({ part: null })));
        assert!(error.starts_with("invalid_input") && error.contains(part), "{part}: {error}");
    }
}

// spec: card-reading/test-card/a-part-that-does-not-fit-goes-back-to-the-agent-instead-of-being-cut
#[test]
fn a_part_of_a_test_that_does_not_fit_is_refused_with_its_limit() {
    let long = |count: usize| "a".repeat(count);
    for (changed, field, limit) in [
        (json!({"where": long(121)}), "where", "120 characters"),
        (json!({"where": "Build 41\nSettings"}), "where", "one line"),
        (json!({"steps": vec!["Open"; 11]}), "steps", "10 steps"),
        (json!({"steps": [long(301)]}), "steps", "300 characters a step"),
        (json!({"steps": ["Open\nSettings"]}), "steps", "one line a step"),
        (json!({"works": long(201)}), "works", "200 characters"),
        (json!({"fails": long(201)}), "fails", "200 characters"),
        (json!({"why": long(241)}), "why", "240 characters"),
    ] {
        let error = test_refusal(&a_test(changed));
        assert!(error.starts_with(&format!("invalid_input: {field}:")) && error.contains(limit), "{field}: {error}");
    }
}

#[test]
fn arguments_that_cannot_make_a_card_are_refused_before_anything_is_sent() {
    for (name, args, said) in [
        ("request_input", with(json!({"need":"n","why":"w","kind":"photo","blocking":true})), "kind must be file, text or secret"),
        ("request_input", with(json!({"need":"n","why":"w","kind":"secret","blocking":true})), "destination is required for kind secret"),
        ("request_input", with(json!({"need":"n","why":"w","kind":"text","blocking":true,"destination":{"file":".env","variable":"K"}})), "destination goes only with kind secret"),
        ("ask", with(json!({"need":"n","why":"w","options":options(),"blocking":false,"surprise":1})), "surprise"),
        ("ask", json!({"need":"n"}), "interaction_id"),
    ] {
        let error = domain_envelope(name, &args, "epoch", "id").unwrap_err().to_string();
        assert!(error.starts_with("invalid_input") && error.contains(said), "{name}: {error}");
    }
}

#[test]
fn withdraw_is_one_command_under_both_names() {
    for name in ["withdraw", "withdraw_question"] {
        let envelope = domain_envelope(name, &json!({"interaction_id":"card-1"}), "epoch", "id").unwrap();
        assert_eq!(envelope["command"]["kind"], "withdraw");
        assert_eq!(resource_target(name, &envelope["command"]).unwrap(), ("POST", "/interactions/card-1/withdrawal".to_owned()));
    }
    assert_eq!(resource_target("raise_problem", &json!({})).unwrap().1, "/problems");
    assert_eq!(resource_target("request_input", &json!({})).unwrap().1, "/questions");
}

#[test]
fn a_native_call_reconnection_keeps_its_durable_command_identity() {
    let args=json!({"task_id":"t-1"});
    let (_,_,first)=scoped_command_request("cleanup_done",&args,"epoch",Some("ab12")).unwrap();
    let (_,_,reconnected)=scoped_command_request("cleanup_done",&args,"epoch",Some("ab12")).unwrap();
    let (_,_,other)=scoped_command_request("cleanup_done",&args,"epoch",Some("cd34")).unwrap();
    assert_eq!(first,reconnected);
    assert_ne!(first["command_id"],other["command_id"]);
}

#[test]
fn a_retried_card_keeps_its_command_id_and_another_card_does_not() {
    let ask = |id: &str| with(json!({"interaction_id":id}));
    assert_eq!(command_id("ask", &ask("card-1")), command_id("ask", &ask("card-1")));
    assert_ne!(command_id("ask", &ask("card-1")), command_id("ask", &ask("card-2")));
    assert_ne!(command_id("ask", &ask("card-1")), command_id("request_input", &ask("card-1")));
    assert_ne!(command_id("start_task", &json!({"task_id":"t"})), command_id("start_task", &json!({"task_id":"t"})),
        "only a card has an id of its own to retry by");
    assert_ne!(command_id("ask", &ask(&"x".repeat(300))), command_id("ask", &ask(&"x".repeat(300))));
}

#[test]
fn a_refusal_says_what_where_and_how_and_is_never_a_permission() {
    let mut refused = DomainError::new("invalid_input", "card.why: At most 240 characters: long text goes in card.content.body, never in why");
    refused.subject = Some("card.why".into());
    let text = explain(&anyhow::Error::new(crate::client::Refused(refused)));
    assert!(text.contains("invalid_input") && text.contains("card.why") && text.contains("long text goes in card.content.body"), "{text}");
    assert!(text.contains("never an answer or a permission") && text.contains("same interaction_id"), "{text}");
    let conflict = explain(&anyhow::Error::new(crate::client::Refused(DomainError::new("idempotency_conflict", "request ID reused"))));
    assert!(conflict.contains("new interaction_id") && conflict.contains("replaces"), "{conflict}");
}

/// A daemon that answers the capabilities read and then the command with `answer`.
fn daemon_answering(answer: Value) -> Client {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for body in [json!({"data_epoch": "epoch"}), answer] {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if line == "\r\n" || line.is_empty() { break; }
            }
            reader.read_exact(&mut vec![0; length]).unwrap();
            let text = body.to_string();
            write!(&stream, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}", text.len()).unwrap();
        }
    });
    crate::test_client(base)
}

#[test]
fn an_accepted_command_says_what_it_changed_never_a_bare_recorded() {
    let first = json!({"revision": 8, "changed": true, "effect": ["Task t went from running to for your review.", "Card d-1 created."]});
    let text = submit(&daemon_answering(first), &"a".repeat(64), "withdraw", &json!({"interaction_id": "d-0"})).unwrap();
    assert_eq!(text, "Task t went from running to for your review. Card d-1 created.");
    let again = confirmation(&json!({"revision": 8, "changed": true, "replayed": true, "effect": ["Card d-1 created."]}));
    assert!(again.starts_with("Already recorded") && again.contains("Card d-1 created."), "{again}");
    let older = confirmation(&json!({"revision": 8, "changed": true}));
    assert!(older.contains("without saying what changed") && !older.contains("Recorded."), "{older}");
    let noticed = confirmation(&json!({"revision": 9, "changed": true, "effect": ["Task t updated."], "notice": "End your turn."}));
    assert!(noticed.starts_with("Task t updated") && noticed.ends_with("End your turn."), "{noticed}");
    for text in [text, again, older, noticed] {
        assert!(!text.starts_with("Recorded"), "{text}");
    }
    let refused = explain(&anyhow::Error::new(crate::client::Refused(DomainError::new("no_effect", "cancel_task changed nothing"))));
    assert!(refused.contains("no_effect") && refused.contains("do not send it again"), "{refused}");
}

#[test]
fn a_daemon_that_does_not_answer_is_never_a_success() {
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let client = crate::test_client(format!("http://127.0.0.1:{port}"));
    let args = with(json!({"need":"Pick a name","why":"Why","options":options(),"blocking":true}));
    let error = submit(&client, &"a".repeat(64), "ask", &args).unwrap_err();
    let text = explain(&error);
    assert!(text.starts_with("don't proceed: Alondra did not confirm this ask after 3 sends") && !text.contains("Nothing was sent"), "{text}");
    assert!(text.contains("same interaction_id: it never duplicates the card") && text.contains("permission"), "{text}");
    let error = submit(&client, &"a".repeat(64), "start_task", &json!({"task_id":"t-1"})).unwrap_err();
    let text = explain(&error);
    assert!(text.starts_with("don't proceed: could not reach Alondra;") && text.contains("unconfirmed") && text.contains("durable outcome"), "{text}");
    assert!(text.contains("never blindly") && text.contains("permission") && !text.contains("Nothing was sent"), "{text}");
}

/// What the daemon does with each connection, in order.
enum Daemon {
    Answers(&'static str),
    Refuses(&'static str),
    CutsTheConnection,
}

/// A daemon on a free port that serves one request per connection as `script` says, and the
/// bodies of the requests it received.
fn scripted_daemon(script: Vec<Daemon>) -> (String, std::thread::JoinHandle<Vec<String>>) {
    use std::io::{Read as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let mut bodies = vec![];
        for step in script {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = vec![];
            let mut chunk = [0; 8192];
            let complete = |request: &[u8]| {
                let text = String::from_utf8_lossy(request);
                let (head, body) = text.split_once("\r\n\r\n")?;
                let length = head.lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|n| n.trim().parse::<usize>().unwrap())).unwrap_or(0);
                (body.len() >= length).then(|| body.to_owned())
            };
            let body = loop {
                let read = stream.read(&mut chunk).unwrap();
                request.extend_from_slice(&chunk[..read]);
                if let Some(body) = complete(&request) { break body; }
            };
            bodies.push(body);
            match step {
                Daemon::Answers(json) => {
                    let reply = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}", json.len());
                    stream.write_all(reply.as_bytes()).unwrap();
                }
                Daemon::Refuses(json) => {
                    let reply = format!("HTTP/1.1 409 Conflict\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}", json.len());
                    stream.write_all(reply.as_bytes()).unwrap();
                }
                Daemon::CutsTheConnection => drop(stream),
            }
        }
        bodies
    });
    (base, server)
}

#[test]
fn a_card_whose_answer_is_lost_is_sent_again_with_the_same_command_id_and_logged() {
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    calls_log::TEST_HOME.with(|test| *test.borrow_mut() = Some(home.to_path_buf()));
    let (base, daemon) = scripted_daemon(vec![
        Daemon::Answers(r#"{"data_epoch":"epoch"}"#), Daemon::CutsTheConnection,
        Daemon::Answers(r#"{"data_epoch":"epoch"}"#), Daemon::Answers(r#"{"effect":["The question waits for the user."]}"#),
    ]);
    let args = with(json!({"need":"Pick a name","why":"Why","options":options(),"blocking":true}));

    let answer = submit(&crate::test_client(base), &"a".repeat(64), "ask", &args);

    calls_log::TEST_HOME.with(|test| *test.borrow_mut() = None);
    assert_eq!(answer.unwrap(), "The question waits for the user.");
    let bodies = daemon.join().unwrap();
    let ids: Vec<Value> = [&bodies[1], &bodies[3]].iter().map(|body| serde_json::from_str::<Value>(body).unwrap()["command_id"].clone()).collect();
    assert_eq!(ids[0], ids[1], "both sends are the same command");
    let log = std::fs::read_to_string(home.join("mcp-calls.log")).unwrap();
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines.len(), 4, "{log}");
    assert!(lines[0].ends_with("ask card-1: sent (1 of 3)"), "{log}");
    assert!(lines[1].contains("ask card-1: no answer after ") && lines[2].ends_with("ask card-1: sent (2 of 3)")
        && lines[3].contains("ask card-1: answered in "), "{log}");
}

const EPOCH: &str = r#"{"data_epoch":"epoch"}"#;
const PENDING: &str = r#"{"code":"validation_pending","message":"Nothing is recorded yet: Alondra is still reading the task's commit with git."}"#;

fn suite_met() -> Value {
    json!({"task_id":"t-1","subject":"billing/unit","check":"suite","verdict":"met"})
}

/// How many commands the daemon received: every send asks for the epoch first.
fn commands(bodies: &[String]) -> usize {
    bodies.iter().filter(|body| !body.is_empty()).count()
}

// spec: node-calls/resends/pending-is-sent-again
#[test]
fn a_validation_answered_still_under_way_is_sent_again_until_it_is_recorded() {
    let (base, daemon) = scripted_daemon(vec![
        Daemon::Answers(EPOCH), Daemon::Refuses(PENDING), Daemon::Answers(EPOCH), Daemon::Refuses(PENDING),
        Daemon::Answers(EPOCH), Daemon::Answers(r#"{"effect":["Validation recorded."]}"#),
    ]);

    let answer = submit(&crate::test_client(base), &"a".repeat(64), "record_validation", &suite_met());

    let told = validation_answer("record_validation", &suite_met(), answer.expect("sent until it was recorded"));
    assert!(told.starts_with("Recorded at the fingerprint Alondra read of the commit you validate"), "{told}");
    assert_eq!(commands(&daemon.join().unwrap()), 3, "the same record was sent three times");
}

// spec: node-calls/resends/lost-answer-is-sent-again
#[test]
fn a_validation_whose_answer_is_lost_is_sent_again() {
    let (base, daemon) = scripted_daemon(vec![
        Daemon::Answers(EPOCH), Daemon::CutsTheConnection,
        Daemon::Answers(EPOCH), Daemon::Answers(r#"{"effect":["Round 1 of validation opened on the commit."]}"#),
    ]);

    let answer = submit(&crate::test_client(base), &"a".repeat(64), "ready_for_validation", &json!({"task_id":"t-1"}));

    let told = validation_answer("ready_for_validation", &json!({}), answer.expect("sent again after the lost answer"));
    assert!(told.starts_with("Round 1 of validation opened on the commit."), "the agent hears the second send's answer: {told}");
    assert_eq!(commands(&daemon.join().unwrap()), 2, "sent twice");
}

#[test]
fn a_search_that_cannot_be_made_never_asks_to_send_a_card_again() {
    for code in ["no_project", "search_unavailable"] {
        let refused = DomainError::new(code, "Finished work cannot be searched here");
        let told = explain(&crate::client::Refused(refused).into());
        assert!(told.starts_with(&format!("Alondra refused it [{code}]")) && !told.contains("card"), "{told}");
    }
}

// spec: node-calls/resends/three-sends-without-a-sure-answer
#[test]
fn a_validation_without_a_sure_answer_after_three_sends_says_sending_it_again_is_safe() {
    let (base, daemon) = scripted_daemon(vec![
        Daemon::Answers(EPOCH), Daemon::CutsTheConnection, Daemon::Answers(EPOCH), Daemon::Refuses(PENDING),
        Daemon::Answers(EPOCH), Daemon::CutsTheConnection,
    ]);

    let error = submit(&crate::test_client(base), &"a".repeat(64), "record_validation", &suite_met()).unwrap_err();

    let told = explain(&error);
    assert!(told.starts_with("Alondra may not have recorded this record_validation yet"), "{told}");
    assert!(told.contains("Send the same record_validation again with the same arguments") && told.contains("never records it twice"), "{told}");
    assert!(!told.contains("unconfirmed") && !told.contains("durable outcome"), "{told}");
    assert_eq!(commands(&daemon.join().unwrap()), 3);
}

// spec: node-calls/resends/refusal-is-not-sent-again
#[test]
fn a_refused_validation_is_sent_once() {
    let (base, daemon) = scripted_daemon(vec![
        Daemon::Answers(EPOCH), Daemon::Refuses(r#"{"code":"unknown_subject","message":"The spec engine has no suite validation of billing/unit"}"#),
    ]);

    let error = submit(&crate::test_client(base), &"a".repeat(64), "record_validation", &suite_met()).unwrap_err();

    assert_eq!(commands(&daemon.join().unwrap()), 1);
    let told = explain(&error);
    assert!(told.starts_with("Alondra refused it [unknown_subject]"), "{told}");
}

fn three_results() -> Value {
    json!({"task_id":"t-1","results":[
        {"subject":"billing/unit","check":"suite","verdict":"met","output":"test result: ok. 12 passed"},
        {"subject":"billing.partial/part","check":"adequate","verdict":"met","reasoning":"It asserts the amount","nearest_wrong":"Refunding the whole order"},
        {"subject":"billing.partial/screen","check":"judged","verdict":"unmet","reasoning":"The screen shows the wrong amount"}]})
}

#[test]
fn a_list_of_results_is_one_command_and_a_single_record_stays_the_command_it_was() {
    let list = domain_envelope("record_validation", &three_results(), "epoch", "one").unwrap();
    assert_eq!(list["command"]["kind"], "record_validations");
    assert_eq!(list["command"]["results"].as_array().unwrap().len(), 3);
    let single = domain_envelope("record_validation", &suite_met(), "epoch", "one").unwrap();
    assert_eq!(single["command"]["kind"], "record_validation");
    assert_eq!(command_request("record_validation", &three_results(), "epoch").unwrap().1, "/tasks/t-1/validations");
}

// spec: node-calls/validation-batch/batch-records-every-item
#[test]
fn a_node_is_told_how_many_results_were_recorded() {
    let told = validation_answer("record_validation", &three_results(), String::new());
    assert!(told.starts_with("3 validations recorded"), "{told}");
    let single = validation_answer("record_validation", &suite_met(), String::new());
    assert!(single.starts_with("Recorded at the fingerprint"), "{single}");
}

// spec: node-calls/validation-batch/judgments-are-written-to-the-ledger
#[test]
fn a_validation_call_writes_the_ledger_entry_of_each_judgment_and_none_for_a_suite() {
    let (base, daemon) = scripted_daemon(vec![Daemon::Answers(EPOCH), Daemon::Answers(r#"{"effect":["Validation recorded."]}"#)]);
    let mut call = three_results();
    call["results"][2]["evidence"] = json!(["captures/screen.png"]);
    let mut written = vec![];

    let answer = record_validation(&crate::test_client(base), &"a".repeat(64), &call, &mut |_, judgment, _| {
        written.push((judgment.subject.clone(), judgment.kind, judgment.verdict, judgment.evidence.clone(), judgment.reasoning.clone(), judgment.nearest_wrong.clone()));
        Ok(true)
    }).unwrap();

    daemon.join().unwrap();
    assert!(answer.starts_with("3 validations recorded"), "{answer}");
    let subjects: Vec<&str> = written.iter().map(|entry| entry.0.as_str()).collect();
    assert_eq!(subjects, ["billing.partial/part", "billing.partial/screen"]);
    assert!(matches!((written[0].1, written[0].2), (RecordKind::Adequate, RecordVerdict::Met)));
    assert!(matches!((written[1].1, written[1].2), (RecordKind::Judged, RecordVerdict::Unmet)));
    assert_eq!(written[1].3, [PathBuf::from("captures/screen.png")]);
    assert_eq!((written[0].4.as_deref(), written[0].5.as_deref()), (Some("It asserts the amount"), Some("Refunding the whole order")));
    assert_eq!(written[1].4.as_deref(), Some("The screen shows the wrong amount"));
}

#[test]
fn only_judgments_with_a_verdict_hold_a_ledger_entry() {
    assert!(judgments(&suite_met()).is_empty(), "a suite's entry comes from running it");
    assert!(judgments(&json!({"task_id":"t-1","subject":"billing.partial/part","check":"adequate","verdict":"incomplete"})).is_empty(), "an incomplete check holds no verdict");
    assert_eq!(judgments(&json!({"task_id":"t-1","subject":"docs/section","check":"reference","verdict":"met"})).len(), 1, "the single form is written too");
    assert!(judgments(&json!({"task_id":"t-1","subject":"billing/refunds","check":"composition","verdict":"met"})).is_empty(), "no group of rules is reviewed");
}

#[test]
fn a_refused_ledger_entry_tells_the_node_to_send_the_same_call_again() {
    let call = json!({"task_id":"t-1","subject":"billing.partial/part","check":"adequate","verdict":"met"});
    let error = write_judgments_to_ledger(&call, None, &mut |_, _, said| { said.write_all(b"unknown scenario").unwrap(); Ok(false) }).unwrap_err().to_string();
    assert!(error.contains("billing.partial/part: unknown scenario") && error.contains("never records it twice"), "{error}");
}

// spec: node-calls/validation-batch/the-answer-names-what-was-not-written
#[test]
fn every_judgment_that_was_not_written_is_named_after_the_others_are_written() {
    let call = json!({"task_id":"t-1","results":[
        {"subject":"billing/receipt [agent]","check":"judged","verdict":"met","reasoning":"It shows the total"},
        {"subject":"billing/totals [agent]","check":"judged","verdict":"met"},
        {"subject":"billing/refund-what-is-left [agent]","check":"judged","verdict":"met","reasoning":"It shows what is left"},
        {"subject":"billing/screen [agent]","check":"judged","verdict":"incomplete","reasoning":"No capture"}]});
    let mut written = vec![];

    let error = write_judgments_to_ledger(&call, None, &mut |_, judgment, said| match judgment.subject.as_str() {
        "billing/receipt [agent]" => { said.write_all(b"no rule `billing/receipt`").unwrap(); Ok(false) }
        "billing/totals [agent]" => anyhow::bail!("git could not list the files"),
        subject => { written.push(subject.to_owned()); Ok(true) }
    }).unwrap_err().to_string();

    assert_eq!(written, ["billing/refund-what-is-left [agent]"]);
    for said in ["billing/receipt [agent]: no rule `billing/receipt`", "billing/totals [agent]: git could not list the files", "send the same record_validation again", "billing/screen [agent], because it is incomplete"] {
        assert!(error.contains(said), "{said}: {error}");
    }
}

// spec: node-calls/validation-batch/an-incomplete-judgment-is-named
#[test]
fn a_judgment_that_could_not_run_is_answered_as_recorded_and_not_written() {
    let (base, daemon) = scripted_daemon(vec![Daemon::Answers(EPOCH), Daemon::Answers(r#"{"effect":["Validation recorded."]}"#)]);
    let call = json!({"task_id":"t-1","subject":"billing.partial/screen","check":"judged","verdict":"incomplete","reasoning":"No capture"});

    let answer = record_validation(&crate::test_client(base), &"a".repeat(64), &call, &mut |_, _, _| panic!("an incomplete judgment holds no verdict")).unwrap();

    daemon.join().unwrap();
    assert!(answer.starts_with("Recorded at the fingerprint"), "{answer}");
    assert!(answer.ends_with("No ledger entry was written for billing.partial/screen, because it is incomplete."), "{answer}");
}

#[test]
fn record_validation_takes_a_list_of_results_or_the_fields_of_one() {
    let catalog = tools(Role::Node, "Ana");
    let tool = catalog.as_array().unwrap().iter().find(|tool| tool["name"] == "record_validation").unwrap();
    let results = &tool["inputSchema"]["properties"]["results"];
    assert_eq!((results["minItems"].as_u64(), results["maxItems"].as_u64()), (Some(1), Some(100)));
    assert_eq!(results["items"]["required"], json!(["subject", "check", "verdict"]));
    assert_eq!(tool["inputSchema"]["required"], json!(["task_id"]));
    let one = json!({"subject":"billing/refunds [agent]","check":"judged","verdict":"met"});
    let mut single = one.clone();
    single["task_id"] = json!("t-1");
    assert_eq!(check_arguments(&catalog, "record_validation", &single), Ok(()));
    assert_eq!(check_arguments(&catalog, "record_validation", &json!({"task_id":"t-1","results":[one]})), Ok(()));
    let neither = check_arguments(&catalog, "record_validation", &json!({"task_id":"t-1"})).unwrap_err();
    assert!(neither.contains("missing `results` or missing `subject`, `check`, `verdict`"), "{neither}");
}

#[test]
fn a_clarification_is_settled_by_a_replacement_or_by_words_never_both_or_neither() {
    let client = Client::new(CALL_TIMEOUT);
    for (args, said) in [
        (json!({}), "id is required"),
        (json!({"id":"card-1"}), "exactly one of replacement"),
        (json!({"id":"card-1","text":"Because","replacement":{"tool":"ask","arguments":{}}}), "exactly one of replacement"),
        (json!({"id":"card-1","replacement":{"tool":"complete_task","arguments":{}}}), "replacement.tool must be one of"),
        (json!({"id":"card-1","text":"Because"}), "interaction_id is required with text"),
    ] {
        let error = answer_clarification(&client, &args).unwrap_err().to_string();
        assert!(error.starts_with("invalid_input") && error.contains(said), "{args}: {error}");
    }
}

#[test]
fn a_result_and_a_document_carry_their_relative_images_and_the_node_hears_which_stayed_out() {
    use sha2::Digest;
    let hex = |bytes: &[u8]| sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect::<String>();
    let dir = crate::test_support::Directory::new();
    let (cwd, home) = (dir.join("worktree"), dir.join("home"));
    std::fs::create_dir_all(cwd.join("docs")).unwrap();
    std::fs::create_dir_all(home.join("files")).unwrap();
    std::fs::write(cwd.join("docs/shot.png"), b"png").unwrap();
    let route = format!("/files?path=files/images/{}.png", hex(b"png"));
    let result = json!({"task_id":"t-1","content":{"kind":"report","body":"![s](docs/shot.png) ![g](docs/gone.png)"}});
    let (carried, notice) = with_relative_images("present_result", &result, &cwd, &home);
    assert_eq!(carried["content"]["body"], format!("![s]({route}) ![g](docs/gone.png)"));
    assert!(notice.unwrap().contains("docs/gone.png (there is no such file in your working folder)"));
    std::fs::write(home.join("files/doc.md"), "![s](docs/shot.png)").unwrap();
    let digest = hex(b"![s](docs/shot.png)");
    let document = json!({"task_id":"t-1","document_id":"d","content_reference":"files/doc.md","content_digest":digest});
    let (carried, notice) = with_relative_images("create_document", &document, &cwd, &home);
    let stored = std::fs::read_to_string(carried["content_reference"].as_str().unwrap()).unwrap();
    assert_eq!(stored, format!("![s]({route})"));
    assert_eq!(carried["content_digest"], hex(stored.as_bytes()));
    assert_eq!(notice, None);
}

// spec: design-choices/an-image-written-in-the-text-of-a-question-is-shown
#[test]
fn a_question_carries_the_images_of_its_text_and_the_node_hears_which_stayed_out() {
    use sha2::Digest as _;
    let dir = crate::test_support::Directory::new();
    let (cwd, home) = (dir.join("worktree"), dir.join("home"));
    std::fs::create_dir_all(cwd.join("designs")).unwrap();
    std::fs::create_dir_all(home.join("files")).unwrap();
    std::fs::write(cwd.join("designs/compact.png"), b"png").unwrap();
    let digest: String = sha2::Sha256::digest(b"png").iter().map(|b| format!("{b:02x}")).collect();
    let question = json!({"need":"Choose a design","content":{"kind":"options","body":"![Compact](designs/compact.png) ![Gone](designs/gone.png)"}});
    let (carried, notice) = with_relative_images("ask", &question, &cwd, &home);
    assert_eq!(carried["content"]["body"], format!("![Compact](/files?path=files/images/{digest}.png) ![Gone](designs/gone.png)"));
    assert_eq!(std::fs::read(home.join(format!("files/images/{digest}.png"))).unwrap(), b"png");
    assert!(notice.unwrap().contains("designs/gone.png (there is no such file in your working folder)"));
}

#[test]
fn a_markdown_attachment_carries_the_images_its_table_cites() {
    use sha2::Digest as _;
    let hex = |bytes: &[u8]| sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect::<String>();
    let dir = crate::test_support::Directory::new();
    let (cwd, home) = (dir.join("worktree"), dir.join("home"));
    std::fs::create_dir_all(cwd.join(".scratch/probe")).unwrap();
    std::fs::create_dir_all(home.join("files")).unwrap();
    std::fs::write(cwd.join(".scratch/probe/duo.png"), b"png").unwrap();
    let report = "| screen |\n|---|\n| ![duo](probe/duo.png) |";
    let path = cwd.join(".scratch/report.md");
    std::fs::write(&path, report).unwrap();
    let attachment = json!({"id":"report","name":"report.md","content_digest":hex(report.as_bytes()),"content_reference":path.display().to_string(),"bytes":report.len()});
    let result = json!({"task_id":"t-1","body":"Done","attachments":[attachment]});
    let (carried, notice) = with_relative_images("present_result", &result, &cwd, &home);
    let moved = &carried["attachments"][0];
    let stored = std::fs::read_to_string(moved["content_reference"].as_str().unwrap()).unwrap();
    assert_eq!(stored, format!("| screen |\n|---|\n| ![duo](/files?path=files/images/{}.png) |", hex(b"png")));
    assert_eq!(moved["content_digest"], hex(stored.as_bytes()));
    assert_eq!(moved["bytes"], stored.len());
    assert_eq!(notice, None);
}

/// Every schema a tool publishes is spelled out where it is used, with its type: Claude Code
/// sends a property without one (an empty schema, a `$ref`) as text.
fn explicit(schema: &Value, at: &str, problems: &mut Vec<String>) {
    const KNOWN: [&str; 18] = ["type", "properties", "required", "additionalProperties", "items", "oneOf", "anyOf", "enum", "const",
        "description", "default", "minItems", "maxItems", "minLength", "maxLength", "minimum", "maximum", "pattern"];
    let Some(fields) = schema.as_object() else { return problems.push(format!("{at}: not a schema")) };
    if let Some(unknown) = fields.keys().find(|key| !KNOWN.contains(&key.as_str())) {
        problems.push(format!("{at}: {unknown}"));
    }
    if !fields.contains_key("type") {
        problems.push(format!("{at}: no type"));
    }
    let is_object = |t: &Value| t == "object" || t.as_array().is_some_and(|ts| ts.contains(&json!("object")));
    if fields.get("type").is_some_and(is_object) && !fields.contains_key("properties") && !fields.contains_key("additionalProperties") && !fields.contains_key("oneOf") {
        problems.push(format!("{at}: an object that says nothing of its fields"));
    }
    for (key, property) in fields.get("properties").and_then(Value::as_object).into_iter().flatten() {
        explicit(property, &format!("{at}.{key}"), problems);
    }
    for (i, branch) in fields.get("oneOf").or_else(|| fields.get("anyOf")).and_then(Value::as_array).into_iter().flatten().enumerate() {
        explicit(branch, &format!("{at}|{i}"), problems);
    }
    if let Some(items) = fields.get("items") {
        explicit(items, &format!("{at}[]"), problems);
    }
    if let Some(extra @ Value::Object(_)) = fields.get("additionalProperties") {
        explicit(extra, &format!("{at}{{}}"), problems);
    }
}

#[test]
fn every_tool_schema_is_inline_explicit_and_typed() {
    for role in [Role::Node, Role::Orchestrator] {
        let mut problems = vec![];
        for tool in tools(role, "User").as_array().unwrap() {
            explicit(&tool["inputSchema"], tool["name"].as_str().unwrap(), &mut problems);
        }
        assert!(problems.is_empty(), "{problems:#?}");
    }
}

#[test]
fn no_tool_schema_has_a_union_at_its_top_level_that_makes_claude_drop_the_tool() {
    for role in [Role::Node, Role::Orchestrator] {
        for tool in tools(role, "User").as_array().unwrap() {
            let schema = tool["inputSchema"].as_object().unwrap();
            for union in ["anyOf", "oneOf", "allOf"] {
                assert!(!schema.contains_key(union), "{} publishes a top-level {union}", tool["name"]);
            }
        }
    }
}

#[test]
fn a_call_that_carries_none_of_its_alternative_fields_is_refused_with_all_of_them() {
    for role in [Role::Node, Role::Orchestrator] {
        let tools = tools(role, "User");
        let ask = json!({"interaction_id":"q","scope":{"kind":"task","task_id":"t"},"recipient":{"kind":"user"},"why":"x","blocking":true});
        let refused = check_arguments(&tools, "ask", &ask).unwrap_err();
        assert!(refused.contains("missing `title`, `need` or missing `questions` or missing `judges`"), "{refused}");
    }
    let refused = check_arguments(&tools(Role::Orchestrator, "User"), "answer_clarification", &json!({"id":"card-1"})).unwrap_err();
    assert!(refused.contains("missing `replacement` or missing `text`"), "{refused}");
}

#[test]
fn calls_that_fit_the_schema_pass_untouched() {
    let node = tools(Role::Node, "User");
    let ask = json!({"interaction_id":"q-1","scope":{"kind":"task","task_id":"t-1"},"recipient":{"kind":"user"},
        "title":"Release icon","need":"Pick the icon","why":"It ships in the next beta","blocking":true,"options":[{"id":"a","label":"A"},{"id":"b","label":"B"}],
        "recommended":"a","content":{"kind":"report","body":"Both icons"},"replaces":null,"language":"es"});
    assert_eq!(check_arguments(&node, "ask", &ask), Ok(()));
    let orchestrator = tools(Role::Orchestrator, "User");
    let stack_cleared = json!({"task_id":"t-1","dependencies":[],"stack":null});
    assert_eq!(check_arguments(&orchestrator, "set_dependencies", &stack_cleared), Ok(()));
    let without_stack = json!({"task_id":"t-1","dependencies":[]});
    assert_eq!(check_arguments(&orchestrator, "set_dependencies", &without_stack), Ok(()), "a field that takes null may be left out");
    let to_the_orchestrator = json!({"interaction_id":"q-2","scope":{"kind":"orchestrator","request_id":null},"recipient":{"kind":"orchestrator"},
        "title":"Release icon","need":"Choose an icon","why":"x","blocking":false,"options":[]});
    assert_eq!(check_arguments(&orchestrator, "ask", &to_the_orchestrator), Ok(()));
    assert_eq!(check_arguments(&node, "no_such_tool", &json!("anything")), Ok(()), "an unknown tool is refused by its dispatch");
    let mut with_metadata = ask.clone();
    for key in PROTOCOL_METADATA {
        with_metadata[key] = json!(1);
    }
    assert_eq!(check_arguments(&node, "ask", &with_metadata), Ok(()), "what Alondra supplies itself is dropped, never refused");
}

#[test]
fn question_buttons_keep_long_explanations_out_of_short_labels() {
    for role in [Role::Node, Role::Orchestrator] {
        let tools = tools(role, "User");
        let mut ask = json!({"interaction_id":"q","scope":{"kind":"task","task_id":"t"},"recipient":{"kind":"user"},
            "title":"Release icon","need":"Choose the icon","why":"It ships in the next beta","blocking":true,"language":"es",
            "options":[{"id":"a","label":"á".repeat(40),"description":"The explanation belongs in the body. ".repeat(10)},
                {"id":"b","label":"Keep the icon"}]});
        if role == Role::Orchestrator { ask.as_object_mut().unwrap().remove("language"); }
        assert_eq!(check_arguments(&tools, "ask", &ask), Ok(()), "short labels and long explanations remain separate fields");
        let ask_schema = tools.as_array().unwrap().iter().find(|tool| tool["name"] == "ask").unwrap();
        assert_eq!(ask_schema.pointer("/inputSchema/properties/options/items/properties/label/maxLength"), Some(&json!(40)));
    }
}

#[test]
fn a_union_says_which_kinds_it_takes_and_a_corrected_card_is_checked_against_its_own_tool() {
    let node = tools(Role::Node, "User");
    let ask = |recipient: Value| json!({"interaction_id":"q","scope":{"kind":"task","task_id":"t"},"recipient":recipient,"title":"Release icon","need":"Choose an icon","why":"x","blocking":true});
    let wrong = check_arguments(&node, "ask", &ask(json!({"kind":"everyone"}))).unwrap_err();
    assert!(wrong.contains("`recipient.kind` must be one of user, orchestrator, agent, got \"everyone\""), "{wrong}");
    let typo = check_arguments(&node, "ask", &ask(json!({"type":"user"}))).unwrap_err();
    assert!(typo.contains("missing `recipient.kind`: one of user, orchestrator, agent"), "{typo}");
    let clarified = json!({"id":"card-1","replacement":{"tool":"ask","arguments":{"interaction_id":"q","scope":{"kind":"task","task_id":"t"},
        "recipient":{"kind":"user"},"why":"x","blocking":true,"content":"the log"}}});
    let refused = check_arguments(&node, "answer_clarification", &clarified).unwrap_err();
    assert!(refused.starts_with("replacement: invalid_input: the arguments of ask") && refused.contains("`content` must be an object, got a string"), "{refused}");
}

#[test]
fn the_summary_of_a_result_goes_on_its_card_also_when_it_corrects_another() {
    let summary = json!({"headline":"A search answers in half the time","why":"It read every file twice","language":"en","blocks":[{"kind":"text","text":"Half the time"}]});
    let arguments = json!({"task_id":"t-1","interaction_id":"r-1","title":"Search","targets":[{"kind":"text","text":"Done"}],"is_final":true,"language":"en",
        "summary":summary,"content":{"kind":"report","body":"Detail"}});
    let result = built("present_result", arguments.clone());
    assert_eq!((&result["card"]["summary"], result.get("summary")), (&summary, None));
    let node = tools(Role::Node, "User");
    assert_eq!(check_arguments(&node, "present_result", &arguments), Ok(()));
    assert_eq!(check_arguments(&node, "answer_clarification", &json!({"id":"card-1","replacement":{"tool":"present_result","arguments":arguments}})), Ok(()));
}

#[test]
fn a_command_alondra_cannot_build_never_names_its_internal_fields() {
    let error = domain_envelope("present_result", &json!({"task_id":"t","interaction_id":"r","is_final":true,"need":"Review it","targets":[{"kind":"text","text":"x"}],"title":"T","surprise":true}), "epoch", "c").unwrap_err().to_string();
    assert!(error.contains("unknown field `surprise`") && !error.contains("expected one of") && !error.contains("card"), "{error}");
    let error = domain_envelope("present_result", &json!({"task_id":"t","interaction_id":"r","is_final":true,"targets":[],"card":"{\"need\":\"Review it\"}"}), "epoch", "c").unwrap_err().to_string();
    assert!(error.contains("present_result has no field card: title, need, why and content go at the top level"), "{error}");
}
