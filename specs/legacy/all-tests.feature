@spec:legacy.all-tests
@decision:each-bazel-package-is-a-component
Feature: Every test runs in the suite of its own package, and the ones left out are listed
  No suite runs the whole repository at once any more: each generated component runs
  "bazelisk test //<package>:all" for its own package, and "legacy" runs only its own checks.
  ":all" leaves out every test tagged "manual" in its BUILD file. That tag is for a test that
  needs a real machine, an account or a release. The tests tagged "manual" are pinned in a list
  kept beside the test that checks it, so tagging one more test shows up in the pull request that
  does it.

  @id:runs-every-test
  Scenario: No suite runs the whole repository
    Given the boundaries under "specs"
    When their suites are read
    Then no suite runs "//..."
    And every suite of a boundary with generated = "make spec-components" names only targets of the packages that component owns

  @id:manual-tests-are-listed
  Scenario: The tests left out are the listed ones
    Given the test targets of the repository whose BUILD gives them the tag "manual"
    When they are compared with the list kept beside the test
    Then both hold the same targets, 16 of them today, among them "//crates/alondrad:codex_adoption_process_test" and "//crates/engine-sdk:engine_sdk_host_test"

  @id:a-new-manual-test-is-reported
  Scenario: A test tagged manual that the list does not name
    Given a list without "//tools:example_test" and a repository where "//tools:example_test" has the tag "manual"
    When they are compared
    Then the check fails naming "//tools:example_test" as tagged "manual" and missing from the list

  @id:a-listed-test-that-runs-is-reported
  Scenario: A listed test that is no longer tagged manual
    Given a list with "//tools:example_test" and a repository where "//tools:example_test" has no tag "manual"
    When they are compared
    Then the check fails naming "//tools:example_test" as listed but not tagged "manual"
