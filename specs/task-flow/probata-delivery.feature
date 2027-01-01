@spec:probata-delivery.probata-delivery
@decision:spec-cli/probata-is-the-spec-engine
@decision:probata-delivery/probata-results-count-once-shared
@decision:probata-delivery/a-delivery-answers-for-the-ledger-of-its-commit
Feature: A task of a Probata project is validated and delivered
  A project whose "alondra.toml" sets "engine = 'probata'" passes the same gate as any project with
  specs: the work reaches a validator with its tests passed, each check of the round is listed at the
  fingerprint Alondra reads of the commit, a verdict of the validator is taken only with the worktree
  at that commit, and the delivery goes out only when nothing is left. What changes is what is listed
  and where the results live. A test or a judgment is named by its rule and what proves it,
  "billing/refund-what-is-left [unit]". Since Probata 0.14 a rule with a test is proved by one green
  run of every test of the project at the content of the commit, named "complete": Probata lists that
  run, the tests that failed in it, and judgments of an agent; never adequacy, and no group of rules
  is reviewed, so a composition recorded before counts for nothing. What a person judges is the subject of
  "task-flow/person-judgment". A round lists what the commit does not hold valid in the ledger, and a
  valid result counts whoever recorded it: this task, another task, or a clone outside any round.
  Which branch a check belongs to is never asked. Probata's ledger is in git outside the branch, so
  nothing is committed after validating, and the delivery asks that the results have reached
  "origin", where continuous integration and the other clones read them. Alondra reads the commit in
  the task's worktree, so the worktree has to be at it with nothing left to commit. A task that
  delivers several pull requests of one repository has a worktree of it for each, and each commit is
  read in the worktree that is at it.

  Background:
    Given a Probata project with the component "billing" and the scenario "Refund what is left" tagged "@unit @agent"
    And "specs/probata.toml" declares the runner "unit", and the judgments are of "agent"
    And a task of that project whose commit "c1" has the test of "billing/refund-what-is-left [unit]"

  @id:a-round-lists-its-checks @bazel
  Scenario: A round lists what the ledger does not hold valid on the commit
    Given "billing/refund-what-is-left [unit]" holds a pass at its fingerprint on "c1" and the branch adds its test
    And "billing/refund-in-full [unit]" holds a pass at its fingerprint on "c1" that another task's validation shared
    And the judgment "billing/refund-what-is-left [agent]" has no record
    When the agent calls "ready_for_validation"
    Then a round opens at "c1"
    And it lists exactly "billing/refund-what-is-left [agent]" as "judged", at the fingerprint Alondra read of "c1"

  @id:the-complete-run-holds-the-round-back @bazel
  Scenario: The complete run holds the round back, not each test it proves
    Given the complete run of the tests has no green line at the content of "c1", so "billing/refund-what-is-left [unit]" waits for it
    When the agent calls "ready_for_validation"
    Then it is refused with "suites_not_passed" naming "complete" and the tool "spec_run"
    And "billing/refund-what-is-left [unit]" is not named

  @id:tests-pass-first @bazel
  Scenario: A test without a pass holds the round back
    Given "billing/refund-what-is-left [unit]" has no pass at its fingerprint on "c1"
    When the agent calls "ready_for_validation"
    Then it is refused with "suites_not_passed" naming "billing/refund-what-is-left [unit]" and the tool "spec_run"
    And the refusal says that the results are shared by that tool and that there is nothing to commit

  @id:a-check-without-fingerprint @bazel
  Scenario: A judgment that reads something missing holds the round back by name
    Given the judgment "billing/refund-what-is-left [agent]" has no record and Probata gives it no fingerprint because a file it reads is missing
    When the agent calls "ready_for_validation"
    Then it is refused with "check_unrecordable" naming "billing/refund-what-is-left [agent]"
    And the refusal says that something the check reads is missing, to restore it, commit, and call "ready_for_validation" again
    And no round is opened

  @id:a-rule-without-its-test @bazel
  Scenario: A rule whose test mark was deleted holds the round back
    Given commit "c1" deletes the line "// spec: billing/refund-what-is-left"
    When the agent calls "ready_for_validation"
    Then it is refused with "specs_uncovered" naming "billing/refund-what-is-left [unit]"

  @id:unreadable-is-never-without-specs @bazel
  Scenario: Specs Probata cannot read are never taken as a project without specs
    Given commit "c1" leaves "specs/billing/billing.feature" with a scenario that has a "When" and no "Then"
    When the agent calls "ready_for_validation"
    Then it is refused with "specs_unreadable" naming "specs/billing/billing.feature" and the line Probata reports

  @id:a-manual-reminder-never-blocks @bazel
  Scenario: A manual reminder blocks nothing
    Given the scenario is also tagged "@manual" and every other check is validated, recorded in the task's round and shared with "origin"
    When the agent presents its final result
    Then the result is presented

  @id:delivered-with-everything-validated @bazel
  Scenario: A commit with everything recorded and shared is delivered as it is
    Given the round at "c1" has every check recorded "met"
    And "origin" holds each of them at the same fingerprint
    When the validator presents the pull request at "c1"
    Then the result is presented with no commit after "c1"

  @id:the-card-shows-the-rules @bazel
  Scenario: The delivery card shows each rule with its state and verdict
    Given a delivery of that task that passed its validation, whose judgment "review" was recorded with the reasoning "The refund screen shows what is left"
    When its card is shown
    Then its section "Specs" has "Refund what is left" with its steps, the test that proves it and the reasoning "The refund screen shows what is left"

  @id:blocked-deliveries @bazel
  Scenario Outline: A validator's delivery is refused with its reason
    Given the round at "c1" has every check recorded "met" and shared with "origin"
    But <change>
    When the validator presents the pull request
    Then it is refused with "<code>" and its text names "<names>"

    Examples:
      | change                                                                                          | code                     | names                              |
      | the test then fails in another clone at the same fingerprint, which takes its pass out of "origin" | validation_pending       | billing/refund-what-is-left [unit] |
      | commit "c2" of the pull request deletes the mark of the test                                    | validation_pending       | billing/refund-what-is-left [unit] |
      | commit "c2" of the pull request changes "src/billing/refund.rs", which the test depends on      | validation_pending       | billing/refund-what-is-left [unit] |
      | commit "c2" of the pull request changes "Cargo.lock", which "ignore" names and no check reads   | changed_after_validation | Cargo.lock                         |
      | commit "c2" of the pull request changes "tools/report.py", which no spec covers                 | files_without_spec       | tools/report.py                    |
      | commit "c2" of the pull request changes "engine" to "alondra" in "alondra.toml" without approval | specs_differ             | alondra.toml                       |

  @id:a-judgment-never-recorded @bazel
  Scenario: A judgment without a record holds the delivery by name
    Given the round at "c1" has "billing/refund-what-is-left [unit]" recorded "met" and shared with "origin"
    And the judgment "billing/refund-what-is-left [agent]" has no record, in the task or in the ledger
    When the validator presents the pull request at "c1"
    Then it is refused with "validation_pending" naming only "billing/refund-what-is-left [agent]"

  @id:a-result-counts-whoever-recorded-it @bazel
  Scenario: A valid result counts whoever recorded it
    Given the branch adds the rule "Refund what is left" and its test
    And the ledger holds a pass of "billing/refund-what-is-left [unit]" and "met" for "billing/refund-what-is-left [agent]", each at its fingerprint on "c1" and shared with "origin"
    And no validator of the task recorded either of them: "alondra spec run" and "probata judge" wrote them outside any round
    When the agent calls "ready_for_validation"
    Then it is refused with "nothing_to_validate" and no round opens
    And when the agent presents the pull request at "c1" as its final result, the result is presented

  @id:another-tasks-results-count @bazel
  Scenario: Results another task recorded count for a branch that adds a rule of its own
    Given the ledger holds a valid result at its fingerprint on "c1", shared with "origin", for every other check of the project, recorded by other tasks
    And the branch adds the scenario "Refund twice" and "src/twice.rs" carrying "// implements: billing/refund-twice", a rule the base does not have
    And the judgment "billing/refund-twice [agent]" has no record
    When the agent calls "ready_for_validation"
    Then a round opens at "c1" listing exactly "billing/refund-twice [agent]" as "judged"
    And once the agent records it as "met", the pull request at "c1" is presented as its final result

  @id:recorded-at-the-commit-of-the-round @bazel
  Scenario Outline: A verdict is recorded only with the worktree at the validated commit
    Given the round at "c1" lists "billing/refund-what-is-left [agent]" as pending
    And <difference>
    When the validator records it as "met" with "record_validation"
    Then it is refused with "<code>" naming "<named>"
    And the check is still pending

    Examples:
      | difference                                                        | code                   | named                |
      | the worktree has "tests/refund_test.rs" changed and not committed | uncommitted_work       | tests/refund_test.rs |
      | the worktree is at commit "c0", before "c1"                       | commit_not_checked_out | c0                   |

  @id:delivered-from-its-worktree @bazel
  Scenario Outline: A pull request is delivered only with the worktree at its commit
    Given the round at "c1" has every check recorded "met" and shared with "origin"
    And <difference>
    When the validator presents the pull request at "c1"
    Then it is refused with "<code>" naming "<named>"
    And what the round recorded stays recorded

    Examples:
      | difference                                                        | code                   | named                |
      | the worktree has "tests/refund_test.rs" changed and not committed | worktree_not_clean     | tests/refund_test.rs |
      | the worktree is at commit "c0", before "c1"                       | commit_not_checked_out | c0                   |

  @id:each-pull-request-in-its-worktree @bazel
  Scenario: Two pull requests of one repository are each read in the worktree at their commit
    Given the task has the pull request 12 at "c1" and the pull request 13 at "c2", both of the repository of its own worktree
    And every check of both commits is recorded "met" and shared with "origin"
    And the task has two worktrees of that repository, one at "c1" and one at "c2"
    When the final result with both pull requests is presented
    Then the result is presented, whichever of the two commits the task's own worktree is at

  @id:a-worktree-for-each-pull-request @bazel
  Scenario Outline: A pull request no worktree is at asks for a worktree of its own
    Given the task has the pull request 12 at "c1" and the pull request 13 at "c2", both of the repository of its own worktree
    And that worktree is the only one the task has and is at "<at>"
    When the final result with both pull requests is presented
    Then it is refused with "commit_not_checked_out" naming only the pull request <missing> and its commit "<commit>"
    And the refusal says to add a worktree on its branch with "git worktree add" and to register it with "register_pr", its path in "worktree" and its branch in "branch"
    And it says to leave the worktree the task has at the commit it is at

    Examples:
      | at | missing | commit |
      | c1 | 13      | c2     |
      | c2 | 12      | c1     |

  @id:results-not-in-origin @bazel
  Scenario: Results that did not reach origin hold the delivery
    Given the round at "c1" has every check recorded "met"
    And the push of "refs/probata/ledger" failed, so "origin" holds none of them
    When the validator presents the pull request at "c1"
    Then it is refused with "ledger_not_shared" naming "billing/refund-what-is-left [unit]" and "billing/refund-what-is-left [agent]"
    And the refusal says to call "spec_run", which shares them again, and to ask the user when GitHub gives no permission

  @id:origin-cannot-be-read @bazel
  Scenario: A ledger Alondra cannot read from origin holds the delivery
    Given the round at "c1" has every check recorded "met" and "origin" does not give its ledger
    When the validator presents the pull request at "c1"
    Then it is refused with "ledger_unread" saying why and to present the result again
    And what the round recorded stays recorded

  @id:a-new-engine-the-user-approved @bazel
  Scenario: A branch that moves the project to Probata is read by Probata
    Given the base is read by Alondra's own engine and the user approved "alondra.toml" with "engine = 'probata'" and the specs of Probata
    When the agent of that branch calls "ready_for_validation"
    Then the round lists the checks Probata reads of the commit and finds without a valid result
    And it lists none that holds a valid result in the ledger, whoever recorded it

  @id:an-update-that-reopens-checks @bazel
  Scenario: Bringing in the base sends back only the judgment it reopened
    Given a pull request the user accepted
    And the base changed a file the judgment "billing/refund-what-is-left [agent]" reads, and every test holds a pass on the updated branch
    When Alondra brings the branch up to date with its base to merge it
    Then the task goes back naming exactly "billing/refund-what-is-left [agent]", with nothing to commit

  @id:older-tasks-still-read @bazel
  Scenario: Validations stored by earlier versions still read
    Given a task stored by version 0.3.97 with a round of "suite", "adequate", "judged" and "reference" validations
    When Alondra reads it
    Then each has the same kind, state and fingerprint

  @id:the-skill-says-it @agent
  Scenario: The validator's skill says what changes in a Probata project
    Criteria: it says how a check is named, that "spec_run" runs the tests and "record_validation" writes the judgments, that no group of rules is reviewed, that adequacy is not listed, that nothing of the ledger is committed, and how a person's judgment is asked
    Given "plugin/skills/spec-validation/SKILL.md"
    When its part for a Probata project is read
    Then it says how a check is named, that "spec_run" runs the tests and "record_validation" writes the judgments, that no group of rules is reviewed, that adequacy is not listed, that nothing of the ledger is committed, and how a person's judgment is asked
