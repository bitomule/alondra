@spec:spec-engine-ledger-merge.repository-check
@decision:spec-engine/suites-pass-before-validation
Feature: The repository's check of its own specs fails only on what an implementer can fix
  A test of "bazelisk test //..." loads this repository's specs with the branch's own engine. It
  fails when the specs or the ledger do not load, when a ledger file matches nothing, when a suite
  has no pass at its current fingerprint, when a judgment is recorded unmet at its current
  fingerprint, or when a document a validation reads cites a line of a file. A judgment with no
  record at its current fingerprint does not fail it: only the validator records judgments, and a
  delivery is refused without them. So the whole repository's suite can pass before validation.

  @id:missing-judgment-passes @unit
  Scenario: Judgments not recorded yet do not fail the check
    Given the specs of a repository where every suite holds a pass at its current fingerprint
    And the adequacy of "billing.refunds/full" and the reference section "billing.overview" have no record at their current fingerprint
    When the repository's check runs
    Then it passes

  @id:stale-suite-fails @unit
  Scenario: A suite without a pass fails the check
    Given the specs of a repository whose suite "billing/unit" holds no pass at its current fingerprint
    When the repository's check runs
    Then it fails naming "billing/unit"

  @id:unmet-judgment-fails @unit
  Scenario: A judgment recorded unmet fails the check
    Given the specs of a repository whose adequacy of "billing.refunds/full" is recorded "unmet" at its current fingerprint
    When the repository's check runs
    Then it fails naming "billing.refunds/full"

  @id:unreadable-ledger-fails @unit
  Scenario: A ledger the branch cannot read fails the check
    Given the specs of a repository with a ledger file that is not valid TOML
    When the repository's check runs
    Then it fails saying the specs do not load and naming that file

  @id:leftover-fails @unit
  Scenario: A ledger file of nothing fails the check
    Given the specs of a repository with a ledger file for the scenario "billing.refunds/gone" and no such scenario
    When the repository's check runs
    Then it fails naming that file

  @id:line-reference-fails @unit
  Scenario: A document that cites a line of a file fails the check
    Given the specs of a repository where a document the component "billing" owns cites "src/refunds.rs:N"
    When the repository's check runs
    Then it fails naming that document, its line and the citation
    And it fails the same when the component is one the check leaves out of the whole tree

  @id:untested-scenario-fails @unit
  Scenario: A scenario no test declares fails the check
    Given the specs of a repository where a scenario of the component "billing" has no test with its "spec:" mark
    When the repository's check runs
    Then it fails naming that scenario

  @id:test-outside-its-suite-fails @unit
  Scenario: A scenario whose test no suite of its component runs fails the check
    Given the specs of a repository where the test that declares a scenario of "billing" is in no suite of that component
    When the repository's check runs
    Then it fails naming that scenario
