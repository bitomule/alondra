@spec:spec-cli.lint
Feature: The spec commands warn where validations collide
  "alondra spec lint" reads the specs of the checkout and prints each warning of the engine's lint as
  "path:line: rule: subject: message", then how many there are. "--max-owned-files",
  "--max-document-lines" and "--max-shared-inputs" set its limits. Warnings never fail it: it ends
  with 0 whatever it finds, and with 2 only when the specs cannot be read. It runs nothing and
  writes nothing.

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

  @id:unreadable-specs
  Scenario: Specs it cannot read end it with 2
    Given a boundary file that is not valid
    When lint runs
    Then it prints why the specs cannot be read, no warnings, and exits with 2
