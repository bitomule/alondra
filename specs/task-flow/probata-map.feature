@spec:kept-components.probata-map
@decision:a-task-keeps-the-components-its-specs-touch
Feature: A task keeps what Probata reads of its specs
  The screens never read a worktree, so the task keeps Probata's reading of its specs from the moment
  they are proposed and, once delivered, of the delivered commit with its states. It keeps the
  components the change touches and no other. What is kept never changes on its own: a card shows what
  was proposed or delivered, whatever happens to the branch later.

  Background:
    Given a task of a Probata project with the components "billing" and "shipping"

  @id:kept-with-the-proposal @unit
  Scenario Outline: An accepted proposal keeps Probata's reading of it
    When its agent calls "<tool>" with a change to a scenario of "billing" and the call is accepted
    Then the task keeps what Probata reads of "billing", with each item marked against <against>, and nothing of "shipping"
    And it is still there after the daemon starts again

    Examples:
      | tool              | against                                          |
      | propose_specs     | the commit where the task's branch left its base |
      | propose_amendment | the specs the user had approved for the task     |

  @id:approved-change-joins @unit
  Scenario: An approved change joins what the task keeps
    Given the user approved a plan that adds the scenario "Refund in part" to "billing"
    And its agent proposed a change that adds the scenario "Refund twice"
    When the user approves that change
    Then what the task keeps of its approved specs holds both scenarios, marked "new" against the commit where the task's branch left its base

  @id:kept-with-the-delivery @unit
  Scenario: A delivery keeps the states of its commit
    Given a pull request of the task at the commit "c1", which changes "billing" and has every check valid
    When its final result is presented
    Then the delivery keeps what Probata reads of "billing" at "c1": the marks against the commit where its branch left its base, and the state, the tests and the implementation files of each scenario
    And a later commit on the branch or a later result in the ledger changes nothing of it

  @id:older-tasks-read @unit
  Scenario: Tasks stored before this change read as they were
    Given a task stored by version 0.3.109 with proposed specs, approved specs and a final delivery
    When Alondra reads it
    Then each holds the same files and no reading of Probata, and the plan can be approved and the delivery accepted
