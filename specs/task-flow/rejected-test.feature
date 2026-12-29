@spec:validation-verdicts.rejected-test
@decision:validation-verdicts/a-validator-only-rejects-a-test
Feature: A validator rejects a test that does not prove its rule, and never records a pass
  In a project Probata reads, Probata's ledger alone says that a test passed: "record_validation"
  refuses to record it. A test can pass and still not prove what its rule says, so a validator reads
  the tests the work adds or changes. It records nothing of a good one, and rejects a bad one as
  "unmet" with its reasoning. The rejection is a judgment Alondra keeps in the task: Probata's ledger
  still holds the pass. From then on the pass is not enough in that task. The test is listed in each
  round, whatever its fingerprint, until a validator judges it "met" with its reasoning, the only case
  in which a test is recorded as good by hand.

  Background:
    Given a Probata project with the component "billing" and the scenario "Refund what is left" tagged "@unit @review"
    And a round of a task at "c1" that lists exactly "billing/refund-what-is-left [review]" as "judged"
    And "billing/refund-what-is-left [unit]" holds a pass at its fingerprint on "c1" shared with "origin"

  @id:nobody-records-a-pass @bazel
  Scenario Outline: A pass is never recorded in Alondra
    When the validator records "billing/refund-what-is-left [unit]" (check) as "<verdict>" with a reasoning, <form>
    Then it is refused with "<code>", naming "billing/refund-what-is-left [unit]" and "pass_from_the_ledger"
    And the refusal says that the pass comes from Probata's ledger and that only a test that does not prove its rule is recorded, as "unmet"
    And the task holds no record of either check and "billing/refund-what-is-left [review]" is still pending

    Examples:
      | verdict    | form                                                                             | code                 |
      | met        | alone                                                                            | pass_from_the_ledger |
      | incomplete | alone                                                                            | pass_from_the_ledger |
      | met        | in a list with "billing/refund-what-is-left [review]" (judged) "met" and its reasoning | invalid_batch        |

  @id:a-rejection-says-why @bazel
  Scenario: A rejection needs its reasoning
    When the validator records "billing/refund-what-is-left [unit]" (check) as "unmet" without a reasoning
    Then it is refused with "invalid_input" on the field "reasoning"
    And the task holds no record of it

  @id:a-rejected-test-sends-the-work-back @bazel
  Scenario: Rejecting a test the round does not list sends the work back
    Given the validator recorded "billing/refund-what-is-left [review]" as "met"
    When it records "billing/refund-what-is-left [unit]" (check) as "unmet" with the reasoning "It only refunds the whole order"
    Then the round holds "billing/refund-what-is-left [unit]" as "unmet"
    And presenting the pull request at "c1" is refused with "validation_unmet" naming "billing/refund-what-is-left [unit]"
    And after "end_validation" the round ends as failed, and whoever does the work is told "billing/refund-what-is-left [unit]" with that reasoning

  @id:a-rejection-stays-out-of-the-ledger @bazel
  Scenario: A rejection writes nothing to Probata's ledger
    When the validator records "billing/refund-what-is-left [unit]" (check) as "unmet" with its reasoning
    Then "refs/probata/ledger" is as it was, with the pass of that test

  @id:a-rejected-test-is-listed-again @bazel
  Scenario Outline: A rejected test is listed again although it passes
    Given the round at "c1" ended as failed with "billing/refund-what-is-left [unit]" rejected
    And <commit>, where every check holds a valid result in the ledger
    When the agent calls "ready_for_validation"
    Then a round opens that lists exactly "billing/refund-what-is-left [unit]" as "check", pending, at the fingerprint Alondra reads there

    Examples:
      | commit                                               |
      | the worktree is still at "c1"                        |
      | the worktree is at "c2", which changes that test     |

  @id:a-rejected-test-holds-the-delivery @bazel
  Scenario: A rejected test holds the delivery until it is judged
    Given the round at "c1" ended as failed with "billing/refund-what-is-left [unit]" rejected
    And every check of "c1" holds a valid result in the ledger, shared with "origin"
    When the agent presents the pull request at "c1" without another round
    Then it is refused with "validation_required" naming "billing/refund-what-is-left [unit]" and "ready_for_validation"

  @id:judged-good-with-its-reasoning @bazel
  Scenario Outline: A rejected test is recorded as good with its reasoning
    Given <round>
    When the validator records "billing/refund-what-is-left [unit]" (check) as "met" without a reasoning
    Then it is refused with "invalid_input" on the field "reasoning"
    And when it records it as "met" with the reasoning "It now refunds more than what is left", the round holds it as "met"
    And once every other check of the round is "met" the pull request is presented as its final result
    And the next round of the task does not list that test

    Examples:
      | round                                                                        |
      | a later round at "c2" that lists the rejected test as pending                |
      | the round at "c1", still open, where the validator rejected the test by mistake |

  @id:a-removed-test-is-not-asked @bazel
  Scenario: A rejected test whose rule is gone is no longer asked
    Given the round at "c1" ended as failed with "billing/refund-what-is-left [unit]" rejected
    And "c2" no longer has the scenario "Refund what is left", as the user approved, and every check of "c2" holds a valid result shared with "origin"
    When the agent calls "ready_for_validation" on "c2"
    Then it is refused with "nothing_to_validate"
    And the pull request at "c2" is presented as its final result

  @id:a-round-of-an-earlier-version @bazel
  Scenario: A round an earlier version opened does not wait for its tests
    Given a task stored by version 0.3.105 with an open round that lists "billing/refund-what-is-left [unit]" as "check" and "billing/refund-what-is-left [review]" as "judged", both pending
    When the validator records "billing/refund-what-is-left [review]" as "met" and presents the pull request
    Then the result is presented when the ledger holds a pass of the test at its fingerprint
    And it is refused with "validation_pending" naming "billing/refund-what-is-left [unit]" and "spec_run" when it holds none

  @id:the-guide-says-what-is-recorded @agent
  Scenario: The validator is told to read the tests of the work and record only a rejection
    Criteria: they say to read each test the work adds or changes and compare it with its rule
    Criteria: they say that a pass is never recorded, that a test that proves its rule needs no record, and that one that does not is recorded as "check" "unmet" with its reasoning
    Criteria: they say that a test the round lists was rejected before and is judged again, "met" or "unmet" with its reasoning
    Criteria: no line still tells the validator to record a test that passed in a project Probata reads
    Given the spec-validation skill, the description of "record_validation" and the text Alondra gives a validator when it starts
    When a validator of a Probata project reads them
    Then they say to read each test the work adds or changes, to record nothing of one that proves its rule and to reject one that does not with its reasoning
    And they say that a test the round lists was rejected before and is judged again
    And no line still tells it to record a test that passed
