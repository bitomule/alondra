@spec:task-flow.full-level-validator
@decision:a-full-level-task-is-validated-by-another-agent
Feature: Work of level full is validated by an agent that did not do it
  If the specs the user approved for a task are of level full, the agent that did the
  work never validates it, also in a task without stages. Once that agent says its work is
  ready, Alondra starts a new agent in the same worktree as the validator of the round, as
  it does in a task in stages, and the agent that did the work ends its turn. What the
  validator finds unmet goes back to a new agent that fixes it, and every later round again
  goes to a validator. Level light keeps the cheaper way: the same agent validates its work.

  @id:full-goes-to-another-agent
  Scenario: Saying the work is ready hands it to a new validator
    Given a task without stages whose approved specs are of level "full"
    And the engine lists "billing.refunds/full" as not validated on its commit
    When its agent calls "ready_for_validation"
    Then a validation round opens on that commit with no validator yet
    And the agent is told to end its turn because another agent validates the work
    And a new execution starts in the same worktree with the role "validator"
    And the task records two executions

  @id:worker-cannot-record
  Scenario: The agent that did the work records nothing in the round
    Given a task without stages of level "full" whose round was handed to a new validator
    When the agent that did the work calls "record_validation" for "billing.refunds/full"
    Then the call is refused
    And the round holds no record for "billing.refunds/full"

  @id:unmet-goes-to-a-new-agent
  Scenario: Work the validator finds unmet goes to a new agent that fixes it
    Given a task without stages of level "full" whose validator records "billing.refunds/full" as "unmet" and calls "end_validation"
    When the round ends unmet
    Then a new execution starts in the same worktree to fix "billing.refunds/full"
    And it is told to call "ready_for_validation" again
    And when it does, the next round goes to a new validator again

  @id:delivery-waits-for-another-agent
  Scenario: The refusal of an unvalidated delivery names the separate validator
    Given a task without stages of level "full" whose commit the engine lists as not validated
    When its agent presents its final result
    Then the result is refused with "validation_required"
    And the refusal tells the agent to call "ready_for_validation" so that another agent validates the work

  @id:delivery-says-separate-agent
  Scenario: The delivery says a separate agent validated it
    Given a task without stages of level "full" whose validator's delivery passed its validation
    When its delivery card is shown in English and in Spanish
    Then its section "Specs" says "Validated by a separate agent"
    And in Spanish it says "Validado por otro agente"

  @id:open-round-finishes-as-it-started
  Scenario: A round its own agent already validates when this change arrives
    Given a task without stages of level "full", stored by the version before this change, whose agent validates its own open round
    When Alondra reads it and that agent records its validations and delivers
    Then the delivery is accepted
    And its section "Specs" says "Validated by the same agent that did the work"
    And a later round of that task goes to a new validator
