@spec:session-recovery.catalog-change
@decision:the-orchestrator-replaces-a-model-that-is-gone
Feature: The orchestrator chooses another model for a started task whose model is gone
  A new session runs the task's model and effort as its account offers them now. When the account
  no longer offers that model, the task stops as one that cannot start and keeps its model. The
  orchestrator's case names the model and the ones the account offers now, so the orchestrator can
  choose one of them for the task and have it try again, without cancelling it: the task goes on
  in a new session of the model chosen. A started task changes its model only in that case, and
  only to a model its account offers.

  Background:
    Given the Claude account "claude/work" whose catalog offers "claude/opus" with effort "high"
    And task "t1" that runs "claude/opus" with effort "high"

  @id:model-gone-names-it @unit
  Scenario: A model the account no longer offers stops the task with its name and the models offered now
    Given the catalog of "claude/work" was read again and offers only "claude/sonnet" and "claude/haiku"
    When the session of "t1" has to go on in a new session
    Then no host of a new session starts for "t1" and "t1" is in the state "cannot_start"
    And the orchestrator's case for "t1" says "The task's model claude/opus can no longer run" and names "claude/sonnet" and "claude/haiku"
    And the user has no card about "t1"

  @id:orchestrator-chooses-another-model @unit
  Scenario: The orchestrator chooses another model for a task whose model is gone, and the task goes on
    Given "t1" is in the state "cannot_start" because "claude/work" no longer offers "claude/opus"
    When the orchestrator calls update_launch_plan for "t1" with the model "claude/sonnet"
    And the orchestrator has it try again with settle_stall
    Then a new session of "t1" starts with the handover on "claude/sonnet"
    And the task reads "Sesión nueva: el modelo de la anterior ya no se ofrece" in Spanish and "New session: the model of the earlier one is no longer offered" in English
    And "t1" keeps its branch, its pull requests and its approved plan

  @id:other-model-must-be-offered @unit
  Scenario Outline: A model choice for a started task is refused unless its own model is gone and the new one is offered
    Given <state>
    When the orchestrator calls update_launch_plan for "t1" with the model "<model>"
    Then the call is refused with the code "<code>" and the selection of "t1" is unchanged

    Examples:
      | state                                                                                    | model         | code          |
      | "t1" is in the state "cannot_start" because "claude/work" no longer offers "claude/opus" | claude/nova-9 | invalid_input |
      | "t1" is in the state "cannot_start" and "claude/work" still offers "claude/opus"        | claude/sonnet | conflict      |
      | "t1" works and "claude/work" no longer offers "claude/opus"                             | claude/sonnet | conflict      |
