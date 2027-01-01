@spec:spec-cli.lint @bazel
Feature: The spec commands warn where validations collide
  "alondra spec lint" reads the specs of the checkout and prints each finding of the engine's lint as
  "path:line: rule: subject: message", then how many there are. "--max-owned-files",
  "--max-document-lines" and "--max-shared-inputs" set its limits. Findings are warnings: it ends
  with 0 whatever it finds, except a "line_reference", a document that cites a line of a file,
  which ends it with 1. It ends with 2 when the specs cannot be read. It runs no suite and writes
  no file of the checkout.

  @id:warnings-with-their-place
  Scenario: Each warning names its file, line, rule and subject
    Given a component that owns two files and a judged scenario with no evidence pattern
    When lint runs with a limit of one owned file
    Then it prints a catch-all suite warning at the line of the suite's id and a whole-component judgment at the scenario's line
    And it ends with "2 warnings" and exits with 0
    And with a limit of two owned files the catch-all warning is gone

  @id:warnings-as-json
  Scenario: With --json it prints the limits and each finding
    Given the same checkout
    When lint runs with "--json"
    Then it prints the limits it used and each finding's rule, path, line, subject and message

  @id:limits-of-documents-and-inputs
  Scenario Outline: The limits of document lines and of shared inputs are set apart
    Given a checkout whose document "docs/billing.md" has 4 lines and is an input of 3 components
    When lint runs with "--json" and "<option> 3", and again with "--json" and "<option> 4"
    Then the first prints "<limit>" as 3 and a "<rule>" finding for "docs/billing.md", and the second prints "<limit>" as 4 and no "<rule>" finding
    And the other limits are the same in both, and every file of the checkout keeps its bytes

    Examples:
      | option               | limit          | rule                    |
      | --max-document-lines | document_lines | whole_document          |
      | --max-shared-inputs  | shared_inputs  | undeclared_global_input |

  Scenario: Reading the specs runs none of their suites
    Given a component that owns two files, whose suite "billing/unit" is not recorded and writes a line to "calls" each time it runs
    When lint runs with a limit of one owned file
    Then it prints the catch-all warning of "billing/unit" and exits with 0
    And "calls" has no line and nothing is recorded for the suite

  @id:unreadable-specs
  Scenario: Specs it cannot read end it with 2
    Given a boundary file that is not valid
    When lint runs
    Then it prints why the specs cannot be read, no warnings, and exits with 2

  @id:line-reference-ends-with-1
  Scenario: A cited line of a file ends it with 1
    Given a document that is an input of a component and cites "src/refunds.rs:N"
    When lint runs
    Then it prints a "line_reference" finding at the line of the citation and exits with 1
    And with the citation changed to the file and a symbol it exits with 0
