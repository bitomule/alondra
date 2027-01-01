@spec:spec-engine-lint.replay
@decision:spec-engine/engine-reads-through-its-caller @bazel
Feature: Two versions of a project say which validations a change re-opened and why
  For two versions of a project, the engine lists every validation whose fingerprint differs
  and the inputs behind it that differ: a file, with the component it came through, a scenario,
  a test function, a section. A re-open is direct when the change touched what the validation is
  about: a suite's command or the files its tests match; a scenario's text, background or pictures
  or a test function that declares it; a judgment's scenario, pictures or evidence; a section's
  text or what it explains. Anything else is collateral. A test function is the marked
  declaration and its body, told from indentation so that any language reads the same; a marker
  above no test the engine can name stands for its whole file.

  @id:suite-test-file-is-direct
  Scenario: Editing a file a suite's tests match re-opens the suite directly
    Given the suite "billing/unit" whose tests are "crates/billing/tests/**/*.rs"
    When "crates/billing/tests/full.rs" changes
    Then "billing/unit" is re-opened, direct, naming "crates/billing/tests/full.rs" as a changed suite test

  @id:suite-definition-is-direct
  Scenario Outline: Editing how a suite runs or which tests it matches re-opens it directly
    Given the suite "billing/unit" with its command and the pattern of its tests "crates/billing/tests/**/*.rs"
    When <edit>
    Then "billing/unit" is re-opened, direct, naming <input>

    Examples:
      | edit                                                         | input                            |
      | an argument is added to its command                          | that argument as a suite command |
      | the pattern "crates/billing/more/*.rs" is added to its tests | that pattern as a suite pattern  |

  @id:owned-file-is-collateral
  Scenario: Editing a file the component owns that no test pattern matches re-opens its suites collaterally
    Given the suite "billing/unit" and its component that owns "crates/billing/**"
    When "crates/billing/src/lib.rs" changes
    Then "billing/unit" is re-opened, collateral, naming "crates/billing/src/lib.rs" as an owned file through "billing"

  @id:dependency-is-collateral
  Scenario: Editing a file of a component it depends on re-opens collaterally through that component
    Given "billing" depends on "accounts", which depends on "money"
    When "crates/money/src/lib.rs" changes
    Then "billing/unit" is re-opened, collateral, naming "crates/money/src/lib.rs" as a dependency through "money"

  @id:test-function-is-direct
  Scenario: Editing the test that declares a scenario re-opens its adequacy directly
    Given a test file with the test of "billing.refunds/full" and the test of "billing.refunds/partial"
    When only the body of the test of "billing.refunds/full" changes
    Then the adequacy of "billing.refunds/full" is re-opened, direct, naming that test
    And the adequacy of "billing.refunds/partial" is not re-opened

  @id:unnamed-test-file-is-direct
  Scenario: Editing the file of a test the engine cannot name re-opens its adequacy directly
    Given a marker of "billing.refunds/stands-alone" above no test the engine can name
    When that file changes
    Then the adequacy of "billing.refunds/stands-alone" is re-opened, direct, naming the whole test file

  @id:scenario-text-is-direct
  Scenario: Editing a scenario re-opens its adequacy directly and its neighbours not at all
    Given the spec "billing.refunds" with the scenarios "full" and "partial"
    When a step of "full" changes
    Then the adequacy of "billing.refunds/full" is re-opened, direct
    And nothing of "billing.refunds/partial" is re-opened

  @id:background-and-picture-are-direct
  Scenario Outline: Editing the background or a picture of a scenario re-opens its adequacy directly
    Given the spec "billing.refunds" with a "Background", whose scenario "full" cites a mockup of its own
    When <edit>
    Then the adequacy of "billing.refunds/full" is re-opened, direct, naming <input>

    Examples:
      | edit                             | input                                 |
      | a step of the background changes | the background of "billing.refunds"   |
      | the image of that mockup changes | that mockup as a part of the scenario |

  @id:spec-title-is-collateral
  Scenario: Editing the title of a spec re-opens the adequacy of its scenarios collaterally
    Given the spec "billing.refunds"
    When its title changes
    Then the adequacy of each of its declared scenarios is re-opened, collateral, naming the spec header

  @id:judgment-without-evidence-is-collateral
  Scenario: A judgment with no evidence pattern is re-opened collaterally by any file of its component
    Given a judged scenario with no "@evidence" pattern in "billing"
    When "crates/billing/src/lib.rs" changes
    Then its judgment is re-opened, collateral

  @id:evidence-is-direct
  Scenario: A judgment is re-opened directly by a change of its evidence
    Given a judged scenario whose evidence is "shots/*.png"
    When "shots/receipt.png" changes
    Then its judgment is re-opened, direct, naming "shots/receipt.png" as evidence

  @id:judged-scenario-is-direct
  Scenario Outline: A judgment is re-opened directly by the text and the pictures of its scenario
    Given a judged scenario that cites a mockup of its own
    When <edit>
    Then its judgment is re-opened, direct, naming <input>

    Examples:
      | edit                             | input                                 |
      | a step of the scenario changes   | the scenario                          |
      | the image of that mockup changes | that mockup as a part of the scenario |

  @id:section-is-direct
  Scenario: A reference section is re-opened directly by its text and by what it explains
    Given the section "billing.overview" that explains the boundary of "billing"
    When its text changes, or the boundary of "billing" changes
    Then "billing.overview" is re-opened, direct

  @id:passes-follow-their-suites
  Scenario: Whether a scenario passes is re-opened with the suite that holds its test
    Given the suite "billing/unit" holds the tests of "full", "partial" and "stands-alone"
    When "crates/billing/src/lib.rs" changes, or "crates/billing/tests/full.rs" changes
    Then whether each of them passes is re-opened, collateral for the first and direct for the second, with no input of its own

  @id:nothing-missed
  Scenario: Every validation whose fingerprint changed is listed with at least one changed input
    Given any edits to the files of a project
    When the two versions are compared
    Then the validations listed, besides whether scenarios pass, are exactly those whose fingerprint differs
    And each names at least one changed input, and is direct exactly when one of them is of a direct kind

  @id:merge-against-each-side
  Scenario: A merge re-opens what neither side's validation covers
    Given a base where one test file holds the tests of "full" and "partial", ours changing the first and theirs the second
    When ours and theirs are merged
    Then neither scenario's adequacy is re-opened, since each side holds its test as merged
    And the suite "billing/unit", whose file differs from both sides, is re-opened, direct against each
    And when both sides change the test of "full", its adequacy is re-opened, direct

  @id:why-names-the-input
  Scenario: The engine names the inputs of a validation that differ from an earlier version
    Given an earlier version of the project and the current one, where "crates/billing/src/lib.rs" changed
    When the engine is asked why "billing/unit" differs
    Then it names "crates/billing/src/lib.rs", owned, changed, through "billing", and nothing else
