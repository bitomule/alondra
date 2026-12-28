@spec:spec-decisions.approval-notice
Feature: The agent working on a task hears of each decision on its specs once
  Each time the user decides on a change of a task's approved specs (a change its agent asked for,
  or a lasting decision its author proposed) or approves a plan with specs, the agent working on
  the task hears of it exactly once, whether the answer arrives before, during or after a change of
  role. An approval that adds files is told only once Alondra wrote them into the worktree,
  together with the order to commit them exactly as they are, so the agent never looks for files
  that are not there yet. A decision that writes nothing is told at once. A change of role that has
  not started yet carries the decision in the new agent's packet instead, and once it started the
  message goes to the new agent after its packet.

  @id:approved-told-after-write @unit
  Scenario: A change approved while the agent works is told once its files are written
    Given a task in stages whose implementer asked for a change with the reason "A refund of zero is not covered"
    And its author drafted the change as a new text of "specs/billing/partial.feature"
    When the user approves the change with the words "Yes, refuse zero" while the implementer works
    Then no message about the change is queued for the implementer

  @id:approved-told-after-write-2 @unit
  Scenario: A change approved while the agent works is told once its files are written (2)
    Given a task in stages whose implementer asked for a change with the reason "A refund of zero is not covered"
    And its author drafted the change as a new text of "specs/billing/partial.feature"
    And the user approves the change with the words "Yes, refuse zero" while the implementer works
    And no message about the change is queued for the implementer
    When Alondra writes "specs/billing/partial.feature" into the worktree
    Then the implementer is told once that the user approved "A refund of zero is not covered" with "Yes, refuse zero"
    And that message names "specs/billing/partial.feature" and tells it to commit it exactly as it is

  @id:approved-after-handover-started @unit
  Scenario: A change approved once its change of role started reaches the new agent once
    Given a task in stages whose author drafted a change of "specs/billing/partial.feature"
    And the change of role to the implementer already started
    When the user approves the change and Alondra writes "specs/billing/partial.feature" into the worktree
    Then one message queued for the new implementer says the user approved the change
    And that message tells it to commit "specs/billing/partial.feature" exactly as it is

  @id:approved-before-handover-started @unit
  Scenario: A change approved before its change of role starts is told by the packet alone
    Given a task in stages whose author drafted a change of "specs/billing/partial.feature"
    And the change of role to the implementer has not started
    When the user approves the change and Alondra writes "specs/billing/partial.feature" into the worktree
    Then no message about the change is queued for the task
    And the new implementer's packet says the change was approved and its files are in the worktree

  @id:rejected-told-once @unit
  Scenario: A rejected change is told once with the user's words
    Given a task whose implementer works while its change of "specs/billing/partial.feature" waits for the user
    When the user rejects the change with the words "Zero never happens"
    Then the implementer is told once that the approved specs stay as they are, with "Zero never happens"
    And Alondra owes the worktree no file

  @id:rejected-after-handover-started @unit
  Scenario: A change rejected once its change of role started reaches the new agent once
    Given a task in stages whose change of "specs/billing/partial.feature" waits for the user
    And the change of role to the implementer already started
    When the user rejects the change with the words "Zero never happens"
    Then one message queued for the new implementer holds "Zero never happens"

  @id:decision-after-handover-started @unit
  Scenario: A lasting decision accepted once a change of role started reaches the new agent once
    Given a task in stages whose decision "keep-refunds" waits for the user
    And the change of role to the implementer already started
    When the user accepts the decision and Alondra writes "docs/decisions/keep-refunds.md" into the worktree
    Then one message queued for the new implementer says the user accepted the decision
    And that message tells it to commit "docs/decisions/keep-refunds.md" exactly as it is

  @id:plan-approved-during-turn @unit
  Scenario: A plan with specs approved during the turn of a task without stages
    Given a task without stages whose agent presented a plan with the spec "specs/billing/partial.feature"
    When the user approves the plan while the agent's turn runs
    Then no message about the specs is queued for the agent

  @id:plan-approved-during-turn-2 @unit
  Scenario: A plan with specs approved during the turn of a task without stages (2)
    Given a task without stages whose agent presented a plan with the spec "specs/billing/partial.feature"
    And the user approves the plan while the agent's turn runs
    And no message about the specs is queued for the agent
    When Alondra writes "specs/billing/partial.feature" into the worktree after that turn ended
    Then the agent is told once to commit "specs/billing/partial.feature" exactly as it is

  @id:refused-while-unwritten @unit
  Scenario: Validation and a new change wait until approved files are written
    Given a task whose user approved a change of "specs/billing/partial.feature" that Alondra has not written yet
    When its agent calls "ready_for_validation" or "request_spec_change"
    Then the call is refused with "specs_unwritten"
    And the refusal tells the agent to end its turn, after which Alondra writes the files and tells it to commit them
