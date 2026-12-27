@spec:fake-hosts.real-hosts
@decision:fake-hosts-pass-the-real-hosts-contract
Feature: No test runs an agent on a real host and a real model
  The tests that ran the whole engine on real agent hosts, or killed and restarted a real daemon, were
  slow, stayed out of the whole run and broke unseen. They are gone, and each case they ran is kept
  on a fake host or in the Node tests of the host's own code. The daemon's and the orchestrator's
  behaviour is tested inside the test's process. A test may still start a real host when its native
  agent is a scripted stand-in, as the host contract does. A few checks still run the built
  programs themselves, such as the command line against a daemon on an empty home, and none of them
  reaches a real model. The sandbox journeys start a whole Alondra with a scripted agent and are
  tools a person launches.

  @unit
  Scenario: The tests on real hosts do not come back
    Given every test target of the repository, those tagged "manual" included
    When they are listed
    Then none is "//crates/engine-sdk:engine_sdk_host_test", "//crates/daemon-server:daemon_server_host_test" or "//crates/alondrad:codex_adoption_process_test"
    And the only targets the release's own test command names are "//deploy/brew/..." and "//tools:test_wrapper_test"

  @unit
  Scenario: No case of the removed tests is lost
    Given the pinned list of the 44 cases the three removed targets ran
    When it is compared with the list that pairs each case with the test that replaces it
    Then both hold the same 44 cases, each paired once
    And each replacement exists in the sources of a target of "bazelisk test //...", under the same name or the one listed beside it

  @unit
  Scenario: The sandbox journeys are tools
    Given the 7 programs "allow_always", "demo_world", "doc_review", "journeys", "scenarios", "sdk_journey" and "seed" of "//tests/sandbox"
    When their targets are read
    Then each is an executable that "bazelisk run //tests/sandbox:<name>" starts and none is a test
    And the Makefile and the documents that say how to start one say "bazelisk run"
