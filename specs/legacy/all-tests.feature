@spec:legacy.all-tests
@decision:the-rest-runs-every-test
Feature: The rest runs every test of the repository
  The suite "all-tests" of "legacy" is one Bazel command over the whole repository:
  "bazelisk test //...". No target is listed or left out by hand in the suite. A test that must
  not run there (it needs a real machine, an account or a release) carries the tag "manual" in its
  BUILD file, which Bazel leaves out of "//...". The tests tagged "manual" are pinned in a list kept
  beside the test that checks it, so tagging one more test shows up in the pull request that does it.

  @id:runs-every-test @all-tests
  Scenario: The suite is the whole repository
    Given the boundary of "legacy"
    When its suite "all-tests" is read
    Then its command is exactly "bazelisk", "test", "//..."
    And it names no other target, no pattern and no target to leave out

  @id:manual-tests-are-listed @all-tests
  Scenario: The tests left out are the listed ones
    Given the test targets of "//..." whose BUILD gives them the tag "manual"
    When they are compared with the list kept beside the test
    Then both hold the same targets, among them "//crates/alondrad:codex_adoption_process_test" and "//crates/engine-sdk:engine_sdk_host_test"

  @id:a-new-manual-test-is-reported @all-tests
  Scenario: A test tagged manual that the list does not name
    Given a list without "//tools:example_test" and a repository where "//tools:example_test" has the tag "manual"
    When they are compared
    Then the check fails naming "//tools:example_test" as tagged "manual" and missing from the list

  @id:a-listed-test-that-runs-is-reported @all-tests
  Scenario: A listed test that is no longer tagged manual
    Given a list with "//tools:example_test" and a repository where "//tools:example_test" has no tag "manual"
    When they are compared
    Then the check fails naming "//tools:example_test" as listed but not tagged "manual"
