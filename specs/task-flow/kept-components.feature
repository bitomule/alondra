@spec:kept-components.kept-components
@decision:a-task-keeps-the-components-its-specs-touch
Feature: A task keeps the components its specs touch
  Each time a task's specs are proposed, edited or changed, Alondra keeps with them, for each
  component whose specs they add, change or remove, the component's boundary and the title and
  number of scenarios of each of its other specs, as the worktree holds them with the change over
  it. Approving keeps them with the approved specs. The screens of the task's specs draw them from
  there, never from the worktree, so they still draw once the worktree is gone.

  @id:kept-when-proposed @unit
  Scenario: Proposing specs keeps each component they touch
    Given a project whose component "billing" owns "src/billing/**", depends on "ledger" and has the specs "billing.refunds" with 2 scenarios, "billing.receipts" titled "Refund receipts" with 4 and "billing.reports" titled "Refund reports" with 2
    And whose component "ledger" has the spec "ledger.balances"
    When a task proposes "specs/billing/partial.feature" with 3 scenarios and a change to "specs/billing/refunds.feature"
    Then the task keeps for "billing" its boundary as the worktree holds it, owning "src/billing/**" and depending on "ledger"
    And it keeps for "billing" the other specs "billing.receipts" titled "Refund receipts" with 4 scenarios and "billing.reports" titled "Refund reports" with 2
    And it keeps nothing for "ledger"

  @id:kept-boundary-is-the-proposed-one @unit
  Scenario: A proposal that changes a boundary keeps the boundary it proposes
    Given a task whose proposal changes "specs/billing/boundary.toml" to add "specs/ledger/**" to its data
    When its specs are proposed
    Then the boundary the task keeps for "billing" names "specs/ledger/**" as its data

  @id:edit-keeps-the-new-component @unit
  Scenario: An edit that touches another component keeps it too
    Given a plan that waits for approval, whose proposal touches only the component "billing"
    When the user adds a spec to the component "ledger" on the plan's card
    Then the task keeps "ledger" too, read from the worktree with the edited proposal over it

  @id:approval-keeps-them @unit
  Scenario: Approving keeps the components with the approved specs
    Given a task whose proposal kept the component "billing"
    When the user approves its plan and the task's worktree is then deleted
    Then the task's approved specs still hold the boundary and the other specs of "billing" as they were kept

  @id:older-task-reads @unit
  Scenario: A task stored before components were kept reads as it was
    Given a task stored by an earlier version of Alondra, with approved specs and no kept components
    When the daemon starts and reads its state
    Then the task reads with the same approved specs and no kept components

  @id:at-most-fifty @unit
  Scenario: A component keeps at most 50 of its other specs
    Given a touched component with 70 other specs
    When the task's specs are proposed
    Then the task keeps the title and number of scenarios of the first 50 in the order of their identifiers, and the number 20 for the rest
