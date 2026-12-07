@spec:legacy.boundary
@decision:component-boundaries
@decision:rest-owner-names-its-dependencies
@decision:each-bazel-package-is-a-component
Feature: What the rest of the repository may reach
  "legacy" owns every file of the repository that no other component owns: once the Bazel
  packages are generated components, that is the root package, the files of every folder without
  a BUILD file of its own (the documentation, the plugins, the Makefile), and any new package until
  the generator runs again. It names no dependency. Its one suite runs only its own checks: the
  tests of the root package, the check of the pull request workflow and the list of tests tagged
  manual, and it reads the workflow and the BUILD files as inputs.

  @id:names-no-dependency @boundary:dependencies
  Scenario: The rest owner names no dependency
    Given the boundary of "legacy"
    When it is read
    Then it sets owns_rest = true, has no "owns" key and its "depends_on" list is empty

  @id:runs-only-its-own-checks
  Scenario: The rest owner runs its own checks and nothing else
    Given the boundary of "legacy"
    When its suites are read
    Then it has exactly one suite, "checks", whose command is exactly "bazelisk", "test", "//:all", "//tools:ci_test", "//tools:tools_tests_checked_test"

  @id:version-files-are-part-of-the-rest
  Scenario: Only generated files are ignored
    Given "alondra.toml"
    When its "[specs] ignore" list is read
    Then it is exactly "Cargo.lock", "MODULE.bazel.lock", "Package.resolved", "agent-host/pnpm-lock.yaml" and "web/package-lock.json"
    And neither "Cargo.toml" nor "version.bzl" is in it, so both belong to "legacy"
