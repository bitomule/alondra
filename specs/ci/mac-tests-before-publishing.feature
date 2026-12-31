@spec:ci.mac-tests-before-publishing
@decision:ci-runs-on-linux-the-tests-nobody-passed @bazel
Feature: A release or a beta runs on a Mac the tests nobody has passed
  Linux never runs the tests of the iPhone and Mac apps nor the ones that need macOS. Before a release
  or a beta is published, the Mac that makes it runs those of them that have no pass at their present
  fingerprint, and a failure stops the publication. The ones already passed with the same code do not
  run again, and tests tagged "manual" never run.

  Scenario Outline: A Mac test that fails stops what was going to be published
    Given a test of the apps has no pass at its fingerprint and fails
    When <publication> runs
    Then it fails naming the test and publishes nothing

    Examples:
      | publication                       |
      | "deploy/brew/ci-release.py 0.4.0" |
      | "deploy/brew/release.sh 0.4.0"    |
      | "make beta"                       |

  Scenario: Only the Mac tests without a pass run
    Given every test of the apps and every test that needs macOS has a pass at its present fingerprint but one
    When a release or a beta runs them
    Then Bazel is asked to test that one alone

  Scenario: A Mac test tagged manual never runs before publishing
    Given a test of the apps tagged "manual" has no pass at its fingerprint
    When a release or a beta runs the tests without a pass
    Then Bazel is not asked to test it

  Scenario: Without knowing what was passed nothing is published
    Given the ledger of origin cannot be fetched
    When a release or a beta runs
    Then it fails before publishing anything
