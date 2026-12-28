@spec:antigravity-turns.live
Feature: What a node's agy is doing shows in the task while it works
  While a node's turn runs, the task's live view shows what agy is doing from
  the updates agy sends: the tool it runs, with the summary agy gives for it,
  and the list of steps agy keeps for the turn. agy keeps that list with its
  own tool "update_steps", whose arguments hold the steps with a title and a
  status, and calls Alondra's tools through its tool "call_mcp_tool".

  @id:steps-become-the-task-list @unit
  Scenario: The steps agy keeps with its "update_steps" tool become the task's list
    Given a turn in which agy calls "update_steps" with the steps "Read AGENTS.md" in progress and "Run git status" pending
    When the task's live view is read
    Then the task's list shows "Read AGENTS.md" in progress and "Run git status" pending
    And a later "update_steps" call replaces the list, as a "plan" update does

  @id:activity-names-the-tool-and-its-summary @unit
  Scenario: The node's activity names agy's tool and the summary agy gives
    Given a turn in which agy runs the tool call named "run_command" whose arguments have "toolSummary" "Run the tests" and "CommandLine" "make test"
    When the task's live view is read
    Then the activity shows the tool "run_command" with the summary "Run the tests"
    And a tool call with no "toolSummary" shows its title
    And a "call_mcp_tool" call whose arguments have "ServerName" "alondra" and "ToolName" "present_result" shows the tool "present_result"
