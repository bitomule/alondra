@spec:stage-handover.validator
@decision:a-validator-starts-from-the-commit-and-the-specs
Feature: What a validator starts from
  A validator judges the delivered commit against the specs the user approved, and nothing else
  may lean on its judgment. It starts from the worktree at the commit to validate, the approved
  specs and Alondra's own instructions for validating and recording the result. It gets nothing
  the implementer, the author or an earlier validator said, no record of the task and no file
  that holds one, so what it starts from is as large in the last round as in the first.

  @id:only-the-commit-and-the-specs @unit
  Scenario: A validator gets the commit, the approved specs and how to validate
    Given a task in stages whose request is "Let customers get part of an order refunded"
    And the user told it "Use cents, not floats"
    And its approved plan holds the line "- [ ] Refund any amount up to what is left"
    And its implementer wrote "The refund model is done, I only skipped the ledger" in its conversation
    And its implementer asked for a change of the specs because "Zero refunds need a rule" and the user approved it with "Yes, refuse zero"
    And its approved spec is "specs/billing/partial.feature"
    When the task hands over to its validator on commit "c1"
    Then the validator's packet names the worktree, its branch, the commit "c1" and "specs/billing/partial.feature"
    And it says to load the "spec-validation" skill, to record with "record_validation" and to end with "present_result" or "end_validation"
    And it says that "present_result" names the points of the approved plan that need evidence
    And none of the six texts quoted above from the request, the user, the plan and the implementer is in the packet
    And the packet names neither "approved-plan.md" nor "task-records.md"

  @id:starts-with-a-huge-record @unit
  Scenario: A task with a huge record starts its validator
    Given a task in stages whose record is estimated at 1,224,382 tokens
    And the validator's model has no known context window
    When the task hands over to its validator
    Then the validator starts on that model
    And no start problem is raised for the task
    And what it starts from is estimated at fewer than 10,000 tokens

  @id:same-size-every-round @unit
  Scenario: What a validator starts from does not grow with the rounds
    Given a task in stages whose validators sent rounds 1 and 2 back, each with findings of 4,000 characters
    And whose record grew by 100,000 characters in each round
    And whose three rounds list the same checks
    When the validator of round 3 starts
    Then its packet differs from the packet of round 1 only in the number of the round and the commit

  @id:earlier-reasons-left-out @unit
  Scenario: A validator that takes over a round does not get what the one before said
    Given a round of 1,639 checks whose validator ended it with 1,633 left to run and an explanation of 2,160 characters
    And the next validator's model has no known context window
    When the next validator of that round starts
    Then it starts and no start problem is raised for the task
    And its packet says how many checks are left to run
    And no part of that explanation is in the packet

  @id:long-list-by-count @unit
  Scenario: A long list of checks is named up to 100, judgments first
    Given a round of 5,000 checks not validated, 4 of them judgments and 4,996 of them tests
    When its validator starts
    Then its packet names the 4 judgments and 96 of the tests
    And it says that 4,900 more are not validated and that "spec_validate" lists them, narrowed by "component"

  @id:every-start-the-same @unit
  Scenario Outline: A validator that starts again gets the same packet
    Given a validator working on round 1 of a task whose record holds "Use cents, not floats"
    When <what happens>
    Then its new session starts from the validator's packet of round 1
    And neither the task's record nor any file of a conversation is named in what it starts from

    Examples:
      | what happens                                          |
      | the task moves to another account                     |
      | the prompt cache of its conversation expires          |
      | its provider no longer holds its session              |

  @id:conversation-refused @unit
  Scenario: A validator cannot read the task's conversation
    Given a validator working on a task whose implementer's conversation Alondra retains
    When the validator calls "task_context"
    Then the call is refused with "role_forbids_tool"
    And the implementer of the same task still reads it

  @id:stuck-validator-tries-again @unit
  Scenario: Trying again a validator refused for its size starts it
    Given a task in stages whose handover to its validator was refused three times because its context did not fit
    And the task waits on a start problem card that offers "Try again"
    When the user presses "Try again"
    Then the validator starts
    And the start problem card is no longer open
