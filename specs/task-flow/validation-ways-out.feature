@spec:task-flow.validation-ways-out
@decision:a-validator-judges-only-the-code-against-its-specs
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
  all of the round hands the work to an implementer instead of being refused.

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
