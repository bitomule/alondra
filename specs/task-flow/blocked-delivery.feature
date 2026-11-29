@spec:task-flow.blocked-delivery
@decision:a-validator-judges-only-the-code-against-its-specs
Feature: A validator hands back validated work it cannot deliver
  A validator judges the code against its specs and nothing else. When every validation of
  its round is met but something outside the specs keeps the work from being delivered (its
  pull request conflicts with its base, the repository's own checks are not clean on the
  commit), the validator never fixes it itself and never rebases: it ends the round with
  end_validation and says in its findings what blocks the delivery. Alondra decides on the
  states of the round's validations, never on the words of those findings. The round ends as
  blocked, not failed, and an implementer takes the work with those findings. What the
  validator recorded keeps counting, so after the implementer's update only what the spec
  engine lists again is validated again, and when it lists nothing the implementer delivers.

  @id:met-round-hands-back
  Scenario: A validator whose round is all met hands the work back
    Given a task in stages whose validator recorded "billing.partial/part" and "billing/unit" of round 1 as met
    When the validator calls "end_validation" with findings "The pull request conflicts with main in crates/billing/src/lib.rs"
    Then the call is accepted
    And round 1 ends with state "blocked" and those findings
    And the records of "billing.partial/part" and "billing/unit" are still met
    And the task hands over to a new implementer
    And the task's count of failed rounds is 0

  @id:answer-twice
  Scenario: A second end of the same round is refused
    Given a task in stages whose validator ended round 1 as blocked
    When "end_validation" is called again for that task
    Then it is refused with "no_validation"
    And the task holds exactly one handover, to its implementer

  @id:delivers-without-new-validator
  Scenario: Work whose validations still hold after the update is delivered by the implementer
    Given a task in stages whose validator recorded every validation of round 1 as met and ended it as blocked
    And its implementer pushed commit "c2" on which the spec engine lists nothing to validate and whose ledger holds the entries of round 1 with the same fingerprints and verdicts
    When the implementer presents its pull request at "c2" as its final result
    Then the delivery is accepted
    And the task still has exactly one round of validation

  @id:validates-only-what-changed
  Scenario: After the update only what the spec engine lists is validated again
    Given a task in stages whose validator recorded "billing.partial/part" and "billing/unit" of round 1 as met and ended it as blocked
    And its implementer pushed commit "c2" on which the spec engine lists only "billing/unit", whose fingerprint changed
    When the implementer calls "ready_for_validation"
    Then round 2 opens on "c2" with exactly the item "billing/unit"
    And the task hands over to a new validator

  @id:blocked-not-counted
  Scenario: Blocked rounds do not count toward the limit of failed rounds
    Given a task in stages whose validators ended rounds 1, 2 and 3 as blocked
    And the validator of round 4 recorded "billing.partial/part" as unmet
    When that validator calls "end_validation"
    Then round 4 ends with state "failed"
    And the task's count of failed rounds is 1
    And the task hands over to a new implementer with no card asking the user how the task goes on

  @id:without-stages
  Scenario: The agent of a task without stages fixes what blocks its own delivery
    Given a task without stages whose own agent recorded every validation of its round as met
    When the agent calls "end_validation" with findings "The pull request conflicts with main"
    Then its round ends with state "blocked"
    And the same agent is told to fix what blocks the delivery, then deliver with "present_result", or call "ready_for_validation" when "alondra spec validate" lists something
    And the task has no handover

  @id:conflict-refusal-names-the-exit
  Scenario: The refusal of a validator's conflicting pull request names the exit
    Given a task in stages whose validator recorded every validation of its round as met
    When the validator presents its pull request and the pull request conflicts with its base branch
    Then the result is refused with "pr_conflicts"
    And the refusal tells the validator to end its round with "end_validation", saying what blocks the delivery
    And the refusal says that what the validator recorded stays recorded and that an implementer resolves the conflicts

  @id:changed-refusal-names-the-exit
  Scenario: The refusal of a validator's own changes names the exit
    Given a task in stages whose validator committed a change to "crates/billing/src/lib.rs" after the commit "c1" the implementer handed over
    When the validator presents its result
    Then the result is refused with "changed_after_validation" naming "crates/billing/src/lib.rs"
    And the refusal tells the validator to take that change out, so that only the ledger differs from "c1"
    And the refusal tells the validator to end its round with "end_validation" when what blocks the delivery lies outside its specs
