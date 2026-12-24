@spec:ci.forbidden-methods
@decision:clippy-runs-in-the-build
Feature: A forbidden method fails the Bazel build
  "clippy.toml" lists the methods this repository forbids. Clippy, the Rust lint tool, is part of
  every "bazel build" and "bazel test" through the aspect of rules_rust, so what uses a forbidden
  method fails where it is compiled. There is no separate check of the spec ledger for it. Clippy's
  results are ordinary cached actions: Bazel looks again only at what changed, and may take the rest
  from its disk or remote cache. The build requires one lint, "clippy::disallowed_methods". It does
  not require the rest of clippy nor a build without rustc warnings; "--config=clippy" reports those
  and nothing requires it.

  @id:a-build-runs-clippy @unit
  Scenario: An ordinary build runs clippy
    Given the repository's ".bazelrc"
    When the lines of "build" without a configuration are read
    Then they add "--aspects=@rules_rust//rust:defs.bzl%rust_clippy_aspect"
    And they add "--output_groups=+clippy_checks"

  @id:a-test-runs-clippy @unit
  Scenario: A test run keeps clippy
    Given the repository's ".bazelrc"
    When the lines of "test", with and without a configuration, are read
    Then none changes clippy's aspect, its flags or the output groups

  @id:only-the-forbidden-methods-are-required @unit
  Scenario: The required lint is the forbidden methods alone
    Given the repository's ".bazelrc"
    When the lines of "build" without a configuration are read
    Then clippy runs with "-Aclippy::all,-Dclippy::disallowed_methods" and the list of "clippy.toml"

  @id:clippy-results-are-cached @unit
  Scenario: What clippy already looked at may come from a cache
    Given the repository's ".bazelrc"
    When the settings of clippy's actions are read
    Then "--modify_execution_info" removes "no-cache" from the actions "^Clippy$"
    And no line of "build" without a configuration gives clippy incremental state

  @id:the-full-lint-stays-informative @unit
  Scenario: The full lint reports every warning and is required nowhere
    Given the repository's ".bazelrc"
    When "--config=clippy" is read
    Then it makes every clippy group and rustc warning an error
    And neither "ci" nor "release" includes "--config=clippy"
