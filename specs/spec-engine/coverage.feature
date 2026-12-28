@spec:spec-engine-coverage.coverage
@decision:spec-engine/every-changed-file-has-a-spec
Feature: Every changed file is covered by a spec or ignored
  The engine sorts each path a branch changed into one of three answers. A path is
  "covered" when a component's boundary names it (what it owns, its inputs, its data,
  its fixtures, the tests of its suites or its surface snapshot), or when it lies in
  the folders of specs, decisions or reference, or is "alondra.toml" itself. A path is
  "ignored" when no boundary names it and a pattern in "ignore" of the "[specs]" table
  matches it: generated files and records nobody writes by hand. Every other path is
  "uncovered": no spec says what it does. Ignore patterns are the same path patterns
  boundaries use, relative to the root of the repository.

  @id:owned-file-is-covered @unit
  Scenario: A file a component owns
    Given a project whose component "billing" owns "crates/billing/**"
    When the changed path "crates/billing/src/lib.rs" is classified
    Then it is "covered" by "billing"

  @id:boundary-paths-cover @unit
  Scenario Outline: Every path a boundary names covers
    Given a project whose component "billing" declares "<pattern>" as its <field>
    When the changed path "<path>" is classified
    Then it is "covered" by "billing"

    Examples:
      | field          | pattern                    | path                             |
      | inputs         | tools/rates.py             | tools/rates.py                   |
      | data           | data/billing/**            | data/billing/2026.json           |
      | fixtures       | fixtures/billing/**        | fixtures/billing/order.json      |
      | suite tests    | tests/billing_test.rs      | tests/billing_test.rs            |
      | surface        | specs/billing/surface.txt  | specs/billing/surface.txt        |

  @id:spec-folders-are-covered @unit
  Scenario: The files of the specs themselves
    Given a project with specs in "specs", decisions enabled in "docs/decisions" and reference enabled in "docs/reference"
    When "specs/billing/refunds.feature", "docs/decisions/refunds.md", "docs/reference/billing.md" and "alondra.toml" are classified
    Then each of them is "covered"

  @id:ignored-by-pattern @unit
  Scenario: Files an ignore pattern matches
    Given an "alondra.toml" whose "[specs]" table has ignore = [".musts/**", "Cargo.lock"]
    And no component names those files
    When ".musts/ledger/a1.json", "Cargo.lock" and "crates/billing/Cargo.lock" are classified
    Then ".musts/ledger/a1.json" and "Cargo.lock" are "ignored"
    And "crates/billing/Cargo.lock" is "uncovered"

  @id:owned-beats-ignored @unit
  Scenario: A file a component owns and a pattern ignores
    Given a project whose component "billing" owns "crates/billing/**" and whose ignore is ["crates/**/generated.rs"]
    When "crates/billing/src/generated.rs" is classified
    Then it is "covered" by "billing"

  @id:uncovered-file @unit
  Scenario: A file nothing names
    Given a project whose only component "billing" owns "crates/billing/**" and whose ignore is [".musts/**"]
    When "tools/report.py" is classified
    Then it is "uncovered"

  @id:no-ignore-key @unit
  Scenario: Settings without an ignore list
    Given an "alondra.toml" with "format = 1" and "[specs] enabled = true" only
    When the settings are read
    Then the ignore list is empty
    And ".musts/ledger/a1.json" is classified "uncovered"

  @id:ignore-pattern-outside-repository @unit
  Scenario Outline: An ignore pattern that is not a path of the repository
    Given an "alondra.toml" whose "[specs]" table has ignore = <value>
    When the settings are read
    Then reading fails with "<code>" naming "alondra.toml" and the line of "ignore"

    Examples:
      | value          | code                    |
      | ["../shared"]  | path_outside_repository |
      | ["/etc/**"]    | path_outside_repository |
      | ".musts/**"    | invalid_settings        |

  @id:classifying-reads-no-file @unit
  Scenario: Classifying many paths reads nothing more
    Given a project already loaded through its caller
    When 5000 changed paths are classified
    Then the caller is asked for no file to classify them
