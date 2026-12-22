@spec:node-calls.task-missions
@decision:explicit-task-missions
Feature: A new task has an explicit mission
  Creating a task starts a node, a worktree and its own validation. The orchestrator supplies
  a mission with at least two non-empty lines describing the coherent work and its verification.
  The daemon validates only that structure; it does not infer file ownership from prose.

  @id:mission-shape @unit
  Scenario: Creation requires a multiline mission without changing task roles
    Given a new task, a continuation, an approved plan phase or an independent reviewer
    When its mission is absent, blank or has only one non-empty line
    Then creation is refused with "task_mission_required" on "launch.mission"
    And the refusal asks for at least two non-empty lines
    And no task is stored

  @id:mission-shape-2 @unit
  Scenario: Creation requires a multiline mission without changing task roles (2)
    Given a new task, a continuation, an approved plan phase or an independent reviewer
    And its mission is absent, blank or has only one non-empty line
    And creation is refused with "task_mission_required" on "launch.mission"
    And the refusal asks for at least two non-empty lines
    And no task is stored
    When the mission has at least two non-empty lines, including CRLF-separated lines
    Then mission validation permits every task role and approved plan phase

  @id:suggestion-mission @unit
  Scenario: A suggestion that becomes a task needs the same mission
    Given a suggestion being settled as a new task
    When its mission is absent, blank or has only one non-empty line
    Then creation is refused with "task_mission_required" on "launch.mission"

  @id:suggestion-mission-2 @unit
  Scenario: A suggestion that becomes a task needs the same mission (2)
    Given a suggestion being settled as a new task
    And its mission is absent, blank or has only one non-empty line
    And creation is refused with "task_mission_required" on "launch.mission"
    When it has a multiline mission and a valid launch plan
    Then the launch plan is accepted

  @id:legacy-plans @unit
  Scenario: Existing stored plans remain usable
    Given an existing launch plan without a mission
    When its launch choices are validated or it is prepared for reopening
    Then the new-task mission requirement does not reject the saved plan
