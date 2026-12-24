@spec:node-calls.validation-batch
@decision:a-batch-of-validations-is-recorded-whole
Feature: Several validation results in one call
  A validator records the results of a whole spec or suite in one call of record_validation, with
  a list `results` of 1 to 100 items, each with the fields of a single record. The call is
  recorded whole or not at all: when any item is wrong, nothing is recorded and the refusal names
  every wrong item by its position and subject. Alondra reads the task's commit once for the whole
  list. The single form, with the fields at the top level, still works as before. The same call
  writes each judgment into the project's ledger, in a Probata project too, and its answer names
  every judgment it could not write and why.

  @id:batch-records-every-item @unit
  Scenario: A list of three results is recorded in one call
    Given round 1 of a task's validation is open on commit "c1"
    When the validator records in one call "billing/unit" (suite) met, "billing.partial/part" (adequate) met with its reasoning and nearest wrong, and "billing.partial/screen" (judged) unmet with its reasoning
    Then the call is answered with "3 validations recorded"
    And the round holds exactly those three records, each with its own verdict

  @id:one-wrong-item-refuses-the-batch @unit
  Scenario: One wrong item refuses the whole list and names every wrong item
    Given round 1 of a task's validation is open on commit "c1"
    When the validator records in one call "billing/unit" (suite) met, "billing.partial/part" (adequate) met without a nearest wrong, and "billing.nothing/here" (judged) met with its reasoning
    Then the call is refused with code "invalid_batch"
    And the refusal names item 2 "billing.partial/part" with field "nearest_wrong" and item 3 "billing.nothing/here" with code "unknown_subject"
    And the round holds no record of "billing/unit", "billing.partial/part" or "billing.nothing/here"

  @id:one-reading-per-batch @unit
  Scenario: The commit is read once for the whole list
    Given round 1 of a task's validation is open on commit "c1" with 20 scenarios listed
    When the validator records the 20 of them in one call
    Then git read the files of "c1" once
    And the round holds 20 records

  @id:list-limits @unit
  Scenario Outline: A list outside its limits is refused whole
    Given round 1 of a task's validation is open on commit "c1"
    When the validator records a list of <items>
    Then the call is refused with code "invalid_input" on field "results" saying "<message>"
    And the round holds no new record

    Examples:
      | items                                              | message                                        |
      | 0 results                                          | results holds 1 to 100 items                   |
      | 101 results                                        | results holds 1 to 100 items                   |
      | 2 results for "billing/unit" (suite)               | item 2 repeats item 1: billing/unit (suite)    |

  @id:single-form-still-records @unit
  Scenario: A single record with its fields at the top level is recorded as before
    Given round 1 of a task's validation is open on commit "c1"
    When the validator records "billing/unit" (suite) as met without a list
    Then the call is answered as a single record is today
    And the round holds one record of "billing/unit" (suite), met

  @id:cut-batch-is-recorded-once @unit
  Scenario: A list whose call was cut is recorded once
    Given round 1 of a task's validation is open on commit "c1", which git reads slower than the 20 seconds Alondra answers within
    And the validator recorded a list of 3 results and was answered "validation_pending"
    When it sends the same list again with another command id
    And git finishes reading "c1"
    Then the second send is answered with "3 validations recorded"
    And the round holds exactly one record of each of the three

  @id:guide-records-together @review
  Scenario: The validator's guide tells it to record a spec's or suite's results together
    Criteria: they tell it to judge every scenario of a spec or suite first and record their results in one call of record_validation with `results`
    Criteria: they tell it that record_validation writes the ledger entry of each judgment and composition into its checkout, also in a Probata project, so it never runs alondra spec record for what it records with record_validation
    Criteria: no line of the spec-validation skill still tells it to record each result in a call of its own
    Given the spec-validation skill and the text Alondra gives a validator when it starts
    When a validator reads them
    Then they tell it to judge every scenario of a spec or suite first and record their results in one call of record_validation with `results`
    And they tell it that record_validation writes the ledger entry of each judgment and composition into its checkout, also in a Probata project, so it never runs alondra spec record for what it records with record_validation
    And no line of the spec-validation skill still tells it to record each result in a call of its own

  @id:judgments-are-written-to-the-ledger @unit
  Scenario: The ledger entry of each judgment is written by the same call
    Given round 1 of a task's validation is open on commit "c1"
    When the validator records in one call "billing/unit" (suite) met, "billing.partial/part" (adequate) met, and "billing.partial/screen" (judged) unmet
    Then Alondra records the three results
    And the validator's checkout holds the ledger entries of "billing.partial/part" and "billing.partial/screen" and none for "billing/unit", whose entry comes from running it
    And the validator never runs alondra spec record

  @id:probata-judgments-are-written-to-the-ledger @unit
  Scenario: In a Probata project the same call writes its judgments and compositions
    Given a Probata project where the judgment "billing/refund-what-is-left [review]" and the composition of "billing/refunds" are the only checks left
    When the validator records in one call "billing/refund-what-is-left [review]" (judged) met with its reasoning and "billing/refunds" (composition) met with its reasoning and nearest wrong
    Then "refs/probata/ledger" holds verdict "met" for both, each with its reasoning, and the composition with its nearest wrong
    And "alondra spec validate --json" then ends with 0 with "status" "clean" and no items

  @id:the-answer-names-what-was-not-written @unit
  Scenario Outline: The answer names every judgment that was not written and why
    Given round 1 of a task's validation is open on commit "c1" of a Probata project
    When the validator records in one call "billing/refund-what-is-left [review]" (judged) met with its reasoning and <other>
    Then the call fails saying the validations are recorded in Alondra and naming "<named>" with <reason> as not written
    And the ledger entry of "billing/refund-what-is-left [review]" is written
    And it says to fix it and send the same record_validation again

    Examples:
      | other                                                                        | named           | reason                               |
      | "billing/refunds" (composition) met with its reasoning and no nearest wrong  | billing/refunds | what Probata says is missing         |
      | "billing/refunds" (composition) met with no reasoning                        | billing/refunds | that a judgment needs its reasoning  |

  @id:an-incomplete-judgment-is-named @unit
  Scenario: A judgment that could not run has no ledger entry and the answer says so
    Given round 1 of a task's validation is open on commit "c1"
    When the validator records "billing.partial/screen" (judged) as "incomplete" with why
    Then the call is answered as recorded and says that no ledger entry was written for "billing.partial/screen" because it is incomplete
