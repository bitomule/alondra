@spec:legacy.all-tests
@decision:the-rest-runs-every-test
@decision:every-test-runs-in-a-suite
Feature: The rest runs every test of the repository
  The suite "all-tests" of "legacy" is one Bazel command over the whole repository:
  "bazelisk test //...". No target is listed or left out by hand in the suite. A test that must
  not run there (it needs a real native CLI or a long build fixture) carries the tag "manual" in its
  BUILD file, which Bazel leaves out of "//...". The tests tagged "manual" are pinned in a list kept
  beside the test that checks it, so tagging one more test shows up in the pull request that does it.
  The optimized builds of a test (targets ending in "_at_opt") are tagged "manual" only so they do not
  run by themselves: a wrapper test of "//..." with the same name without the suffix already runs
  each one, so they are not on the list.
  The suite "opt-in" of "legacy" runs every test on that list, so a test tagged "manual" still runs
  before each merge: "legacy" depends on every component, so any change asks for both of its suites.

  @id:runs-every-test
  Scenario: The suite is the whole repository
    Given the boundary of "legacy"
    When its suite "all-tests" is read
    Then its command is exactly "bazelisk", "test", "//..."
    And it names no other target, no pattern and no target to leave out

  @id:manual-tests-are-listed
  Scenario: The tests left out are the listed ones
    Given the test targets of "//..." whose BUILD gives them the tag "manual", except the optimized builds that a wrapper test of "//..." already runs (targets ending in "_at_opt")
    When they are compared with the list kept beside the test
    Then both hold the same 6 targets: "//agent-host:codex_native_cells_test", "//agent-host:codex_native_test", "//bazel/incremental/tests:test_fixture", "//tests/native/claude:accounts_test", "//tests/native/claude:mcp_sign_in_test" and "//tests/native/claude:text_roundtrip_test"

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

  @id:opt-in-suite-runs-the-list
  Scenario: The suite "opt-in" runs every listed test
    Given the boundary of "legacy" and the list of manual tests, which leaves out the optimized builds ending in "_at_opt"
    When its suite "opt-in" is read
    Then its command is "bazelisk", "test" followed by the 6 listed targets in the list's order, and nothing else
    And it names no target ending in "_at_opt"

  @id:no-real-host-test-is-left
  Scenario: No test starts a real daemon or a host that reaches a real model
    Given the test targets of "//..." including those tagged "manual"
    When they are listed
    Then none is "//crates/engine-sdk:engine_sdk_host_test", "//crates/alondrad:codex_adoption_process_test" or "//apple/Mermaid:AlondraMermaidSignposts"
    And no target under "//tests/sandbox" is a test
    And the release script names no test of its own outside "//crates/..." and "//deploy/brew/..."

  @id:sandbox-journeys-are-tools
  Scenario: The sandbox journeys run as tools
    Given the 7 sandbox programs "allow_always", "demo_world", "doc_review", "journeys", "scenarios", "sdk_journey" and "seed" under "//tests/sandbox"
    When each is started with "bazelisk run //tests/sandbox:<name>"
    Then it is an executable target, and every Makefile target and document that started it with "bazelisk test" starts it with "bazelisk run"
