@spec:delivery-coverage.files-outside-the-task
@decision:spec-engine/one-component-owns-the-rest
Feature: The validator is told which changed files lie outside the task
  Once the work of a task is handed over for validation, the validator is told which files the
  branch changed outside the components of the task, so it says in the delivery whether each
  belongs to the work. A file counts as inside when a component of the task owns it, as the spec
  engine classifies it, or names it as an input, or when it is one of the files of the specs. A file
  of the rest is owned by the rest owner, so it is inside exactly when the rest owner is one of the
  components of the task.

  @id:rest-file-inside-when-the-rest-is-the-tasks @unit
  Scenario: A file of the rest in a task of the rest owner
    Given a project whose component "billing" owns "crates/billing/**" and whose component "legacy" sets owns_rest = true
    And a task whose validation lists the suite "legacy/all-tests"
    When it is handed over for validation with a branch that changed "tools/report.py" and "crates/billing/src/lib.rs"
    Then the validator is told that "crates/billing/src/lib.rs" lies outside the task's components, and nothing else

  @id:rest-file-outside-for-another-component @unit
  Scenario: A file of the rest in a task of another component
    Given a project whose component "billing" owns "crates/billing/**" and whose component "legacy" sets owns_rest = true
    And a task whose approved specs are of "billing" and whose validation lists only the suite "billing/unit"
    When it is handed over for validation with a branch that changed "tools/report.py" and "crates/billing/src/lib.rs"
    Then the validator is told that "tools/report.py" lies outside the task's components, and nothing else

  @id:input-of-the-task-is-inside @unit
  Scenario: A file a component of the task names as an input
    Given a project whose component "billing" owns "crates/billing/**" and names "Cargo.toml" as an input, and whose component "legacy" sets owns_rest = true
    And a task whose validation lists only the suite "billing/unit"
    When it is handed over for validation with a branch that changed "Cargo.toml"
    Then the validator is told of no file outside the task's components

  @id:spec-files-are-inside @unit
  Scenario: The files of the specs themselves
    Given a project whose component "billing" owns "crates/billing/**" and whose component "legacy" sets owns_rest = true
    And a task whose validation lists only the suite "billing/unit"
    When it is handed over for validation with a branch that changed "specs/billing/refunds.feature", "specs/ledger/billing/suites/unit.toml" and "alondra.toml"
    Then the validator is told of no file outside the task's components
