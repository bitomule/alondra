@spec:delivery-coverage.uncovered-files
@decision:spec-engine/every-changed-file-has-a-spec
Feature: A delivery that changes a file no spec covers is not presented
  In a project with specs nothing changes without a spec. Before a final result with a
  pull request goes out, Alondra classifies every file its commit changed from its base.
  If any is uncovered, the result is not presented and the agent is told which files
  and how to go on: cover each one in a component's boundary, with the scenarios that say
  what it does, or add it to the ignore list of alondra.toml when it is generated. Both
  are changes of specs, so the user approves them like any other. The check applies to
  every task of such a project, with stages or without, with approved specs or without.

  @id:uncovered-refused @unit
  Scenario: A delivery that changes an uncovered file
    Given a project with specs whose only component "billing" owns "crates/billing/**"
    And a task whose pull request #12 at commit "c1" changes "crates/billing/src/lib.rs" and "tools/report.py"
    When its final result is presented
    Then it is refused with "files_without_spec" naming "tools/report.py"
    And nothing is presented
    And the refusal says to cover the file in a component's "boundary.toml" or add it to "ignore" in "alondra.toml", both a change of specs the user approves

  @id:every-task-of-the-project @unit
  Scenario Outline: Every kind of task is checked
    Given a project with specs whose only component "billing" owns "crates/billing/**"
    And a <kind> whose pull request #12 changes "tools/report.py"
    When its final result is presented
    Then it is refused with "files_without_spec" naming "tools/report.py"

    Examples:
      | kind                                          |
      | task in stages, presented by its validator    |
      | task without stages whose specs were approved |
      | task without stages and without specs         |

  @id:covered-by-another-component @unit
  Scenario: A file another component covers
    Given a project with specs whose components "billing" own "crates/billing/**" and "accounts" own "crates/accounts/**"
    And a task about "billing" whose pull request #12 changes "crates/accounts/src/lib.rs" and whose every listed validation is recorded
    When its final result is presented
    Then it is presented

  @id:ignored-files-pass-and-count @unit
  Scenario: Ignored files go out and are counted
    Given a project with specs whose ignore is [".musts/**"]
    And a task whose pull request #12 changes "crates/billing/src/lib.rs", which "billing" owns, and 530 files under ".musts/ledger/"
    And whose every listed validation is recorded
    When its final result is presented
    Then it is presented
    And what its delivery shows of its specs counts 530 ignored files and names none of them

  @id:ignoring-needs-approval @unit
  Scenario: Ignoring a file is a change of specs
    Given a task whose branch adds "tools/**" to ignore in "alondra.toml" and the user approved no such change
    When its final result is presented
    Then it is refused with "specs_differ" naming "alondra.toml"

  @id:project-without-specs @unit
  Scenario: A project without specs is not checked
    Given a project with no "alondra.toml"
    And a task whose pull request #12 changes "tools/report.py"
    When its final result is presented
    Then it is presented

  @id:many-uncovered @unit
  Scenario: Many uncovered files
    Given a project with specs and a task whose pull request #12 changes 45 uncovered files
    When its final result is presented
    Then it is refused with "files_without_spec" naming the first 20 paths in order and "and 25 more"
    And the reading of that commit keeps 45 as the count of uncovered files
