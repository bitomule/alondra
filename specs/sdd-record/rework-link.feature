@spec:sdd-record.rework-link
Feature: A task that fixes what another delivered
  The orchestrator names the earlier task each time it creates a task to fix something that task
  delivered. Alondra keeps the link, and the earlier task's record counts the fix: how many later
  tasks fix it and what they cost. That is the rework after a delivery, which no other figure sees.

  @id:link-counted
  Scenario: A fix is counted on the task it fixes
    Given a task "Add the search" that was delivered and became done
    When the orchestrator creates a task with a plan that fixes "Add the search"
    And that fix ends costing 1.50 dollars
    Then the record of "Add the search" has "fixes_later" 1 and "rework_cost_usd" 1.50

  @id:unknown-task
  Scenario: A fix of a task that does not exist is refused
    When the orchestrator creates a task that fixes the task id "t-missing"
    Then the creation is refused with "There is no task t-missing to fix"
    And no task is created

  @id:never-delivered
  Scenario: A fix of a task that never delivered is refused
    Given a task "Add the search" that has not presented a final result
    When the orchestrator creates a task that fixes it
    Then the creation is refused with "Add the search has delivered nothing yet: a fix follows a delivery"
    And no task is created

  @id:no-link-no-rework
  Scenario: A task created without a link counts as no one's rework
    When the orchestrator creates a task with a plan and names no task it fixes
    Then the task is created
    And no record counts it as a fix
