@spec:validation-rounds.validation-ways-out
@decision:a-validator-judges-only-the-code-against-its-specs @bazel
Feature: A round of validation always has a way out
  A validator delivers only the code its round received, and Alondra reads the fingerprint of
  every validation it records from a commit, never from what the validator says. When the
  validator brings its base into its branch with a merge that changes nothing else, the commit
  its worktree is on differs from the commit the implementer handed over only by files that came
  from the base and by the ledgers. The round follows that commit: what the validator records
  carries the fingerprints of the commit it delivers, and the delivery goes through. A commit that
  changes anything else is never followed: the round keeps its commit and the delivery is refused
  as before. A card that asked the user how a round that could not run goes on holds that round
  only while it waits for its answer: once the user answered it, a validator that again cannot run
  all of the round hands the work to an implementer instead of being refused. A round holds a
  delivery only while a validator works on it or a change of role to one is pending: a round its
  own agent left unfinished in a task without stages, or one no validator will ever take, holds
  nothing, and the delivered commit is judged by what the spec engine lists on it. A validator that
  delivered has no round left, so when the commit of its pull request turns out to owe validations,
  also after the user accepted it and Alondra brought it up to date, the task hands over to a new
  implementer instead of staying with a validator that can record nothing. Only tests left on a commit
  whose merge is accepted are not handed over, because Alondra runs them itself. A delivery
  always carries an interaction id its agent has not used: the id of a card Alondra already
  stored, withdrawn or not, is refused at once and says so, because a stored card is answered as
  already recorded without reading the commit again, so an unread commit would stay unread on
  every send.

  @id:follows-a-merge-of-the-base
  Scenario: The round follows a commit that brings in its base
    Given a task in stages whose round 1 validates commit "c1", which forked from "main" at "b1"
    And "main" moved to "b2", which changed "crates/billing/src/money.rs" and with it the fingerprint of "billing/unit"
    And the validator's worktree is on "c2", which merges "b2" into "c1" and changes nothing else
    When the validator records "billing/unit" (suite) as met
    Then round 1 validates "c2"
    And the record holds the fingerprint of "billing/unit" on "c2"
    And the commit the implementer handed over is still "c1"

  @id:own-change-is-not-followed
  Scenario: A commit with a change of the validator's own is not followed
    Given a task in stages whose round 1 validates commit "c1", which forked from "main" at "b1"
    And "main" moved to "b2", which changed "crates/billing/src/money.rs"
    And the validator's worktree is on "c2", which merges "b2" into "c1" and also changes "crates/billing/src/lib.rs"
    When the validator records "billing/unit" (suite) as met
    Then round 1 still validates "c1"
    And the record holds the fingerprint of "billing/unit" on "c1"

  @id:merged-work-is-delivered
  Scenario: A validator that merged its base delivers the merged commit
    Given a task in stages whose validator took round 1 on the implementer's commit of pull request #7
    And "main" moved on with a commit that changed the fingerprint of the suite "billing/unit"
    And the validator merged "main" into its branch, wrote the ledger the spec engine lists there and committed it
    When the validator records every validation the spec engine lists on its commit as met
    And the validator presents pull request #7 at that commit as its final result
    Then the delivery is accepted
    And the task waits for the user's review

  Scenario: A round waits while its card has no answer
    Given a task in stages whose validator ended round 1 without running all of it, and whose card asks the user how the task goes on
    When that validator calls "end_validation" again before the user answers
    Then the call is refused
    And the card still waits for the user, with no other card
    And the task hands over to no agent

  @id:answered-card-does-not-hold
  Scenario: A card the user already answered does not refuse the next end of the round
    Given a task in stages whose round 1 two validators ended without running all of it
    And the user answered the card that asked how the task goes on with "Validate again"
    And the next validator ended round 1 without running all of it
    When the validator after it calls "end_validation" with findings "The suite needs a database this Mac lacks"
    Then the call is accepted
    And round 1 ends with state "blocked" and those findings
    And the task hands over to a new implementer
    And no new card asks the user how the task goes on

  @id:own-round-left-unfinished
  Scenario: A round its own agent left unfinished does not hold the delivery
    Given a task without stages whose agent ended its round 1 with "end_validation" before running all of it
    And the spec engine lists nothing to validate on the agent's commit, so "ready_for_validation" is refused with "nothing_to_validate"
    When its agent presents its final result
    Then the delivery is accepted
    And the task waits for the user's review

  @id:round-no-validator-takes
  Scenario: A stored round no validator will take does not hold the delivery
    Given a task in stages whose round 1 was stored waiting for a validator
    And the task's current agent is its implementer and no change of role to a validator is pending
    And the spec engine lists nothing to validate on the implementer's commit
    When Alondra loads that stored state and the implementer presents its final result
    Then the delivery is accepted
    And the task waits for the user's review

  @id:coming-validator-holds
  Scenario: A round a validator is coming for still holds the delivery
    Given a task in stages whose implementer called "ready_for_validation" on its commit
    And no validator has started yet
    When the implementer presents its final result
    Then the result is refused with "validation_open"

  @id:accepted-commit-that-owes-goes-to-an-implementer
  Scenario: An accepted commit Alondra brought up to date that owes validations goes to an implementer
    Given a task in stages whose validator delivered pull request #7, and the user accepted its merge
    And Alondra brought pull request #7 up to date with "main" at commit "c2"
    When Alondra reads that the spec engine lists "billing.partial/part" as not validated on "c2"
    Then the task hands over to a new implementer, who can call "ready_for_validation" on "c2"
    And the delivery no longer stands

  @id:accepted-commit-that-owes-nothing-wakes-nobody
  Scenario: An accepted commit Alondra brought up to date that owes nothing wakes nobody
    Given a task in stages whose validator delivered pull request #7, and the user accepted its merge
    And Alondra brought pull request #7 up to date with "main" at commit "c2"
    When Alondra reads that the spec engine lists nothing on "c2"
    Then the merge the user accepted still stands
    And the task hands over to no agent and its node is told nothing

  @id:accepted-commit-that-owes-only-tests-stays
  Scenario: An accepted commit that owes only tests Alondra runs itself stays where it is
    Given a task in stages whose validator delivered pull request #7, and the user accepted its merge
    And Alondra brought pull request #7 up to date with "main" at commit "c2"
    When Alondra reads that the spec engine lists only the test "billing/refund-in-part [unit]" as not validated on "c2"
    Then the merge the user accepted still stands
    And the task hands over to no agent

  @id:used-delivery-id
  Scenario: A delivery sent with the id of a card already stored is refused at once
    Given a task whose delivery "result-1" Alondra stored and then withdrew
    And the agent's new commit has no reading yet
    When the agent presents a final result with the interaction id "result-1"
    Then the result is refused with "invalid_input" for "interaction_id"
    And the refusal says to present the result again with an interaction id the agent has not used
    And the result is not refused with "validation_unread"

  Scenario: A delivery sent with the id of a card that still waits is refused at once
    Given a task whose delivery "result-1" waits for the user's review
    And the agent's new commit has no reading yet
    When the agent presents a final result with the interaction id "result-1"
    Then the result is refused with "invalid_input" for "interaction_id"
    And the refusal says to present the result again with an interaction id the agent has not used
    And the delivery that waits stays as it was
