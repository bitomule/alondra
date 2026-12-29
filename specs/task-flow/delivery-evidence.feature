@spec:delivery-coverage.delivery-evidence
Feature: A delivery keeps what it showed of its specs, whoever presents it
  The card of a final delivery shows the specs the work is about as they were on the
  delivered commit: each scenario, the state of its validations and what was judged.
  Alondra keeps that for every delivery its validation gate admits, whoever presents
  it: the validator, the agent that validated its own work, the implementer that
  delivers once nothing is left to validate, or Alondra delivering an open pull
  request. A delivery that was stored without it gets it later from the delivered
  commit and the validations Alondra saved.

  @id:every-deliverer @unit
  Scenario Outline: Whoever presents the delivery
    Given a task with specs whose delivered commit has every validation recorded and met
    When its final delivery is presented by <deliverer>
    Then Alondra keeps, for that delivery, each scenario of the task's specs with its validations "valid" on the delivered commit
    And the verdict and reasoning recorded for each of its judgments

    Examples:
      | deliverer                                                                                                     |
      | the validator of a task in stages                                                                             |
      | the implementer of a task in stages, after a blocked round and a commit that leaves nothing to validate        |
      | the agent of a task without stages whose specs were approved                                                  |
      | Alondra, which delivers the open pull request of the task                                                     |

  @id:recovered-from-saved-validations @unit
  Scenario: A delivery stored without its evidence gets it back
    Given a final delivery with nothing kept of its specs, whose delivered commit Alondra read when it was presented
    And a task whose worktree was removed after its pull request merged
    When Alondra starts
    Then it keeps for that delivery what the delivered commit shows, read from the project's repository and compared with the base of that reading
    And each judgment is the one saved for the task at that commit's fingerprint

  @id:kept-once @unit
  Scenario: Evidence already kept is never read or written again
    Given a final delivery whose evidence is kept
    When Alondra starts
    Then that delivery's commit is not read
    And its kept evidence is unchanged

  @id:unreadable-delivery @unit
  Scenario: A commit Alondra cannot read
    Given a final delivery with nothing kept of its specs whose delivered commit cannot be read
    When Alondra tries to keep its evidence
    Then the delivery stays as it was presented
    And the daemon's log names the delivery and why it could not be read
    And its card says the evidence is not available
