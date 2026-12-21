@spec:task-flow.probata-proposals
@decision:spec-cli/probata-is-the-spec-engine
Feature: Specs of a Probata project are proposed and approved with the plan
  The specs of a Probata project change only with the user's approval, as in any project with specs.
  Alondra reads a proposal with Probata over the task's commit: the ".feature" files, "probata.toml",
  the ".toml" beside a feature and the decisions in "adr". Until the cards draw Probata's rules, each
  file is shown as its text, whole, and the user asks for changes instead of editing it there.

  Background:
    Given a task in a Probata project whose commit has "specs/probata.toml" with the method "unit"

  @id:a-proposal-probata-reads @unit
  Scenario Outline: A proposal Probata reads is kept for the user
    When its agent calls "<tool>" with "specs/billing/billing.feature", whose scenario "Refund what is left" is tagged "@unit" and has no "@id"
    Then the call is accepted and the task holds that file exactly

    Examples:
      | tool              |
      | propose_specs     |
      | propose_amendment |

  @id:a-proposal-with-errors @unit
  Scenario: A proposal with errors is refused with every one of them
    When its agent proposes "specs/billing/billing.feature" with a scenario that has a "When" and no "Then", and another with a data table under its "Then"
    Then it is refused naming "specs/billing/billing.feature" and the line Probata reports for each of the two errors
    And the task holds no proposal

  @id:read-over-the-commit @unit
  Scenario: A proposal is read together with what the commit has
    Given the commit also has "specs/shipping/shipping.feature"
    When its agent proposes "specs/shipping/shipping.toml" with "depends = ['billing']" together with "specs/billing/billing.feature"
    Then the call is accepted
    And the same "specs/shipping/shipping.toml" alone is refused naming "billing", which is not a component

  @id:the-card-shows-the-text @unit
  Scenario: The plan's card shows each file whole
    Given an accepted proposal of "specs/billing/billing.feature" and "specs/probata.toml"
    When the card of the plan is shown
    Then it shows the whole text of both files, and the text each had before when it existed
    And it offers to approve the plan and to request changes, and no button to edit a spec

  @id:approved-files-are-delivered-as-approved @unit
  Scenario: The approved files are the ones delivered
    Given the user approved the plan with "specs/billing/billing.feature"
    When Alondra writes the file in the worktree and the agent delivers it with one more scenario
    Then the delivery is refused with "specs_differ" naming "specs/billing/billing.feature"
