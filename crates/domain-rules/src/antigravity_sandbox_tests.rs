//! The rules suite of the component `antigravity-sandbox`: what Alondra answers by itself for the
//! commands `agy` asks to run.
use super::*;

/// A command agy's `run_command` asks to run outside its sandbox from the worktree, carded as the
/// daemon cards it, for the task `task`.
fn agy_command_in(task: &str, epoch: u64, command: &str) -> Command {
    let input = json!({"command": command, "description": "Commit", "toolCall": {"name": "run_command", "args": {"BypassSandbox": true, "CommandLine": command, "toolSummary": "Commit"}}});
    let prompt = alondra_core::allow_for_task::Prompt { tool: Some("run_command"), input: &input, cwd: Some(WORKTREE), persistent_refused: false, ask_rule: false };
    let offer = alondra_core::allow_for_task::assess(&prompt, &[std::path::PathBuf::from(WORKTREE)]);
    let options = Hold::Permission.permission_offering(false, offer.offered());
    let mut card = CardSpec::new(CardKind::Authorize, format!("run_command: {command}"));
    card.allow_for_task = Some(offer);
    Command::RecordDecisionRequest { task_id: task.into(), generation: 1, epoch, hold: Hold::Permission, tool: Some("run_command".into()), input, mcp_server: None,
        prompt: DecisionPrompt::Card { body: format!("```\n{command}\n```"), options, card } }
}

// spec: antigravity-sandbox/sandbox/allowed-in-the-task-is-answered-by-the-host
#[test]
fn an_antigravity_command_allowed_in_the_task_is_answered_by_alondra_only_when_the_same_command_comes_again() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    let first = must(&mut s, Actor::System, agy_command_in("t", 1, "git commit -m wip"));
    let card = first.created_ids[0].clone();
    let options: Vec<String> = match &s.interactions[&InteractionId::from(card.as_str())].payload {
        InteractionPayload::Question { options, .. } => options.iter().map(|option| option.id.clone()).collect(),
        _ => panic!("a question"),
    };
    assert_eq!(options, [Hold::ALLOW, Hold::FOR_TASK, Hold::DENY], "no option writes a rule into agy's settings");
    decide(&mut s, 1, &card, Hold::FOR_TASK);
    let again = must(&mut s, Actor::System, agy_command_in("t", 2, "git commit -m wip"));
    assert!(again.created_ids.is_empty(), "the same command in the same task brings no card");
    assert_eq!(last(&s, "t"), LifecycleRecord::DecidedByPolicy { epoch: 2, decision: DecisionRecord::Allow }, "Alondra answers it allow");
    settle(&mut s, 2);
    assert_eq!(allowed(&s), [(card, 1)]);
    for (epoch, command) in [(3, "git commit -m second"), (4, "git push --force")] {
        let outcome = must(&mut s, Actor::System, agy_command_in("t", epoch, command));
        assert_eq!(outcome.created_ids.len(), 1, "{command} reaches the user as a card");
        decide(&mut s, epoch, &outcome.created_ids[0], Hold::ALLOW);
    }
    sdk_turn(&mut s, "u", "b");
    let elsewhere = must(&mut s, Actor::System, agy_command_in("u", 1, "git commit -m wip"));
    assert_eq!(elsewhere.created_ids.len(), 1, "in another task the same command reaches the user as a card");
    assert_aggregate_rules(&s);
}
