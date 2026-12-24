@spec:session-recovery.catalog-change
@decision:a-new-session-resolves-its-model-in-the-catalog-of-now
Feature: A new session takes its model from the account's catalog as it is now
  Alondra reads the models each account offers again after an update, a new sign-in or a new
  version of Claude Code, and each reading has a new revision. A task keeps the model it was
  started with together with the revision it was read from. When the task goes on in a new
  session (its prompt cache expired, its session cannot open, Claude never started in it), that
  model is looked up again in the catalog read since: the same model and effort go on by
  themselves, with no card and no failure. Only a model or effort the account no longer offers
  stops the task, and the stop names that model and the ones the account offers now, so the
  orchestrator can choose another for the task without cancelling it.

  Background:
    Given the Claude account "claude/work" whose catalog of revision "r1" offers "claude/opus" with effort "high"
    And task "t1" that runs "claude/opus" with effort "high", read from revision "r1"

  @id:expired-cache-new-revision @unit
  Scenario: A large conversation whose cache expired goes on in a new session after the models were read again
    Given the conversation of "t1" holds 180000 tokens and its prompt cache expired 8 hours ago
    And the catalog of "claude/work" was read again as revision "r2", which still offers "claude/opus" with effort "high"
    When the user tells "t1" "Sigue"
    Then a new session of "t1" starts with the handover and "Sigue", and no host resumes the earlier session
    And "t1" runs "claude/opus" with effort "high", read from revision "r2"
    And the user has no card about "t1"

  @id:never-started-new-revision @unit
  Scenario: A session Claude never starts in is replaced on the same model after the models were read again
    Given the catalog of "claude/work" was read again as revision "r2", which still offers "claude/opus" with effort "high"
    When 3 hosts in a row that resume the session of "t1" fail before Claude said anything
    Then the next host of "t1" starts a new session with the handover on "claude/opus" with effort "high", read from revision "r2"
    And "t1" is not in the state "cannot_start" and the user has no card about "t1"

  @id:stuck-task-goes-on-after-the-update @unit
  Scenario: A task an earlier release left unable to start goes on after the update
    Given "t1" is in the state "cannot_start" because its new session was refused with "The native model catalog changed; refresh the requested model"
    And the catalog of "claude/work" was read again as revision "r2", which still offers "claude/opus" with effort "high"
    When Alondra starts after the update
    Then a new session of "t1" starts with the handover on "claude/opus" read from revision "r2"
    And the user has no card about "t1"

  @id:model-gone-names-it @unit
  Scenario: A model the account no longer offers stops the task with its name and the models offered now
    Given the catalog of "claude/work" was read again as revision "r2", which offers only "claude/sonnet" and "claude/haiku"
    When the session of "t1" has to go on in a new session
    Then no host of a new session starts for "t1"
    And after 3 failures in a row "t1" is in the state "cannot_start"
    And the orchestrator's case for "t1" says "The task's model claude/opus can no longer run" and names "claude/sonnet" and "claude/haiku"
    And the user has no card about "t1"

  @id:orchestrator-chooses-another-model @unit
  Scenario: The orchestrator chooses another model for a task whose model is gone, and the task goes on
    Given "t1" is in the state "cannot_start" because "claude/work" no longer offers "claude/opus"
    When the orchestrator calls update_launch_plan for "t1" with the model "claude/sonnet"
    And the orchestrator has it try again with settle_stall
    Then a new session of "t1" starts with the handover on "claude/sonnet"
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
