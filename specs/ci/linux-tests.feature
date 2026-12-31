@spec:ci.linux-tests
@decision:ci-runs-on-linux-the-tests-nobody-passed @bazel
Feature: Linux runs the tests nobody has passed
  A test is skipped only when the ledger of origin holds a pass of that test at its present
  fingerprint, which covers its code and everything it depends on: that its spec is validated is not
  enough. A pass recorded on a Mac counts on Linux. After validating the specs, the check of a pull
  request runs on Linux, with Bazel, every other test outside the Apple apps, cited by a rule or not.
  It reads the remote cache and never writes to it, and writes nothing to the ledger. Some tests run
  however the ledger stands: the two that guard private data, whose list of private names does not
  change their fingerprint, and those of the code that differs between macOS and Linux. Two lists
  stay out, each pinned by a test so it cannot grow unnoticed: the tests that need macOS (Xcode,
  signing, Homebrew or launchd), which say so to Bazel, and the tests that do not compile on Linux
  yet, each with its reason. Tests tagged "manual" never run. When main changes, the same runs on
  main and uploads the results to the cache, so a pull request runs only what its own change affects.

  Scenario: A test nobody passed runs and its failure fails the check
    Given the test "//crates/core:alondra_core_test" has no pass at its fingerprint and fails
    And no rule cites it, and "alondra-spec validate" lists nothing
    When the check of the pull request runs
    Then the job fails and its output names the test

  Scenario: A test passed with the same code does not run
    Given the ledger of origin holds a pass of "//crates/store:alondra_store_test" at its present fingerprint
    When the check of the pull request runs
    Then Bazel is not asked to test "//crates/store:alondra_store_test"

  Scenario: A dependency that changed makes the test run again
    Given the ledger of origin holds a pass of a test at the fingerprint of the commit before
    And the pull request changes a file the test depends on that its rules do not declare
    When the check of the pull request runs
    Then Bazel is asked to test it

  Scenario: A pass recorded on a Mac counts on Linux
    Given the ledger of origin holds a pass of a test at its present fingerprint, recorded on a Mac
    When the check of the pull request runs on Linux
    Then Bazel is not asked to test it

  Scenario: A test tagged manual never runs
    Given a test tagged "manual" has no pass at its fingerprint
    When the check of the pull request runs
    Then Bazel is not asked to test it

  Scenario Outline: A check that cannot tell what was passed fails
    Given <problem>
    When the check of the pull request runs
    Then the job fails and no test is taken as passed

    Examples:
      | problem                                          |
      | the ledger of origin cannot be fetched           |
      | the list of tests without a pass ends with code 2 |

  Scenario: Nothing left to run passes without testing
    Given every test has a pass at its present fingerprint and none has to run always
    When the check of the pull request runs
    Then Bazel is not asked to test anything and the step ends with 0

  Scenario Outline: Some tests run whatever the ledger holds
    Given the ledger of origin holds a pass of <test> at its present fingerprint
    When the check of the pull request runs
    Then Bazel is asked to test it

    Examples:
      | test                                            |
      | "//tools:public_data_guard_test"                |
      | "//crates/scenarios:transcript_guard_test"      |
      | a test of code that differs between macOS and Linux |

  Scenario Outline: The tests that stay off Linux are pinned
    Given <change>
    When the test that guards the lists runs
    Then it fails and names the target

    Examples:
      | change                                                        |
      | a test says it needs macOS and the macOS list does not name it |
      | the list of tests that do not compile yet gains a target       |
      | a list names a test that does not exist                        |

  Scenario: Main fills the cache with the Linux results
    Given the workflow ".github/workflows/warm-remote-cache.yml"
    When a commit reaches main
    Then a Linux job runs the tests without a pass and uploads their results to the remote cache
    And it writes nothing to the ledger

  Scenario: The check keeps no privilege to run the tests
    Given the workflow ".github/workflows/ci.yml"
    When it is read
    Then the token stays at "contents: read" and the tests read the remote cache with "--noremote_upload_local_results"
    And a pull request from a fork runs them without a key or a remote cache
