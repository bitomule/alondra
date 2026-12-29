@spec:spec-engine-lint.lint
@decision:spec-engine/engine-reads-through-its-caller
@decision:spec-cli/same-command-runs-once
Feature: Lint reports what makes validations collide
  "lint" reads a project offline and reports, as warnings, each place where a validation rests on
  more than it is about, so that unrelated work re-opens it. It knows files, patterns and text,
  never a build system. Each finding names its rule, a file and a line, and what it is about.
  The limits are the caller's: files a component may own, lines a document may have, components
  that may name one file as an input.

  @id:catch-all-suite @unit
  Scenario: A suite whose component owns more files than the limit is a catch-all
    Given the component "billing" owns 4 files and has the suite "unit"
    When lint runs with a limit of 3 owned files, and again with a limit of 4
    Then the first reports "catch_all_suite" for "billing/unit" at the line of its id, and the second reports nothing

  @id:shared-ownership @unit
  Scenario: Files owned by two components are reported once for the pair
    Given "audit" owns "crates/billing/src/**" as "billing" owns "crates/billing/**"
    When lint runs
    Then it reports "shared_ownership" for "audit, billing", naming how many files and one of them
    And without the overlap it reports none

  @id:whole-component-judgment @unit
  Scenario: A judgment with no evidence pattern rests on its whole component
    Given a judged scenario with no "@evidence" pattern and one with "@evidence:shots/*.png"
    When lint runs
    Then it reports "whole_component_judgment" for the first, at its line, and nothing for the second

  @id:whole-document @unit
  Scenario: A long document a component rests on whole is reported
    Given "billing" names "docs/billing.md" in its inputs
    When the document has more lines than the limit
    Then lint reports "whole_document" for it at the line of "inputs"
    And with as many lines as the limit it reports nothing

  @id:whole-component-dependency @unit
  Scenario: A dependency rests on the whole of the other component
    Given "billing" depends on "accounts"
    When lint runs
    Then it reports "whole_component_dependency" for "billing -> accounts" with the number of files "accounts" owns
    And a component that depends on nothing gets no such finding

  @id:undeclared-global-input @unit
  Scenario: A file many components name as an input is a global input
    Given "shared/settings.toml" is an input of three components
    When lint runs with a limit of 3
    Then it reports "undeclared_global_input" for "shared/settings.toml" naming the three
    And with only two of them naming it, it reports nothing

  @id:same-command @unit
  Scenario: Suites with exactly the same command are reported once for the group
    Given "billing/unit" and "accounts/unit" both run "bazelisk test //shared:test", and "billing/contract" runs "bazelisk test //shared:test //billing:contract"
    When lint runs
    Then it reports "same_command" for "accounts/unit, billing/unit" at the line of the id of "accounts/unit", naming the command
    And it reports no "same_command" for "billing/contract"

  @id:line-reference @unit
  Scenario: A document a validation reads must not cite a line of a file
    # N and M stand for numbers, so that these examples are not citations themselves.
    Given "docs/billing.md" cites "src/refunds.rs:N" on its line 7 and "src/refunds.rs:N-M" on its line 9, and is an input of "billing"
    And "specs/billing/refunds.feature" cites "src/refunds.rs:N" on its line 3
    And "docs/notes.md", which no component owns or names as an input, cites "src/refunds.rs:N"
    When lint runs
    Then it reports "line_reference" for "docs/billing.md" at line 7 and at line 9, and for "specs/billing/refunds.feature" at line 3, each naming the cited file and number
    And it reports nothing for "docs/notes.md", for a cited file and symbol with no number, nor for a host and port such as "example.com:443"
