@spec:ci.forbidden-methods
@decision:clippy-is-its-own-check
Feature: Forbidden methods are checked once per round, not on every test
  "clippy.toml" lists the methods this repository forbids. An ordinary "bazel build" or "bazel test"
  compiles without clippy, the Rust lint tool. One check of the spec ledger builds every Rust target
  with clippy in one pass, so a validation round pays for it once, and Bazel's cache leaves only the
  crates that changed and those above them to look at again. The check, like a release and continuous
  integration, requires one lint: "clippy::disallowed_methods". It does not require the rest of
  clippy nor a build without rustc warnings; "--config=clippy" reports those and nothing requires it.

  @id:no-forbidden-method-in-the-tree @lint
  Scenario: No Rust target uses a forbidden method
    Given every Rust target under "crates", "tools" and "bazel"
    When the check runs "bazelisk build --config=lint" over them
    Then the build ends with 0

  @id:a-forbidden-method-fails-the-check @unit
  Scenario: A build that fails records no pass
    Given the check's one build of "//crates/...", "//tools/..." and "//bazel/..." with "--config=lint"
    When Bazel ends with 1
    Then every rule of the check fails
    And when Bazel ends with any other code than 0 and 1, nothing is recorded

  @id:only-the-forbidden-methods-are-required @unit
  Scenario: The required lint is the forbidden methods alone
    Given the repository's ".bazelrc"
    When the flags of "--config=lint" are read
    Then clippy runs with "-Aclippy::all,-Dclippy::disallowed_methods" and the list of "clippy.toml"

  @id:a-build-and-a-test-run-no-clippy @unit
  Scenario: An ordinary build or test compiles without clippy
    Given the repository's ".bazelrc"
    When the lines of "build" and "test" without a configuration are read
    Then none adds clippy's aspect or its output group

  @id:ci-and-release-still-refuse-it @unit
  Scenario: Continuous integration and a release still fail on a forbidden method
    Given the repository's ".bazelrc"
    When the configurations "ci" and "release" are read
    Then each includes "--config=lint"

  @id:the-full-lint-stays-informative @unit
  Scenario: The full lint reports every warning and is required nowhere
    Given the repository's ".bazelrc"
    When "--config=clippy" is read
    Then it includes "--config=lint" and makes every clippy group and rustc warning an error
    And neither "ci" nor "release" nor the check includes "--config=clippy"
