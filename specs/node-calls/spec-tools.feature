@spec:node-calls.spec-tools
Feature: An agent checks and runs the specs with Alondra's tools
  An agent asks what is left to validate with spec_validate, which reads the worktree and answers in
  the same call, and runs the tests that are pending with spec_run, which works like run_command:
  Alondra runs them and wakes the agent once. Both do what "alondra spec validate" and "alondra spec
  run" do for a person, with the same ledger. They work in the task's worktree, or in another worktree
  registered for the task when the call names it in "worktree".

  Background:
    Given a task whose worktree is a Probata project with the component "billing" and its rule "Refund what is left" tagged "@unit"

  @unit
  Scenario: spec_validate lists what is left
    Given nothing is recorded for "billing/refund-what-is-left"
    When the agent calls "spec_validate"
    Then the answer has "status" "pending", "total" 1 and one item with "subject" "billing/refund-what-is-left", "method" "unit" and "state" "missing"
    And no test ran and "refs/probata/ledger" is as it was

  @unit
  Scenario: spec_validate on a worktree with everything validated
    Given "billing/refund-what-is-left" is recorded "met" at its current fingerprint
    When the agent calls "spec_validate"
    Then the answer has "status" "clean", "total" 0 and no items

  @unit
  Scenario: spec_validate keeps a long list short
    Given 250 checks are left to validate
    When the agent calls "spec_validate"
    Then the answer has "total" 250 and its first 100 items, in the order "alondra spec validate --json" lists them
    And it says that 150 more are left and that "component" narrows the list

  @unit
  Scenario: spec_validate narrowed to a component
    Given checks of "billing" and of "shipping" are left to validate
    When the agent calls "spec_validate" with "component" "billing"
    Then every item of the answer is of "billing"
    And "total" counts only those of "billing"

  @unit
  Scenario: spec_validate names what it cannot read
    Given "specs/billing/billing.feature" holds a scenario with a "When" and no "Then"
    When the agent calls "spec_validate"
    Then the answer has "status" "unreadable" and a problem with "path" "specs/billing/billing.feature" and its line

  @unit
  Scenario: spec_validate carries the warnings of Alondra's own engine
    Given the task's worktree is instead a project of Alondra's own engine where "alondra spec lint" prints 2 warnings
    When the agent calls "spec_validate"
    Then the answer has those 2 warnings under "lint"

  @unit
  Scenario: spec_run records what the command line records
    Given nothing is recorded for "billing/refund-what-is-left" and its test passes
    When the agent calls "spec_run" and ends its turn
    Then the agent is woken once with a message that names "alondra spec run" and "exit 0"
    And "billing/methods/refund-what-is-left/unit.json" in "refs/probata/ledger", here and in "origin", equals the entry "alondra spec run" writes for the same commit, apart from its time

  @unit
  Scenario: spec_run narrowed to a component
    Given checks of "billing" and of "shipping" are pending and their tests pass
    When the agent calls "spec_run" with "component" "billing" and ends its turn
    Then "refs/probata/ledger" holds the pass of "billing/refund-what-is-left" and nothing of "shipping"

  @unit
  Scenario: spec_run tells the agent what failed
    Given the test of "billing/refund-what-is-left" fails
    When the agent calls "spec_run" and ends its turn
    Then the agent is woken once with "exit 1", the last lines of the output and the path of the whole output

  @unit
  Scenario: spec_run counts among the commands of its task
    Given the task has 4 commands running
    When the agent calls "spec_run"
    Then the call is refused with code "invalid_input" saying "a task runs at most 4 commands at once"
    And nothing starts

  @unit
  Scenario: The author of a task in stages runs no tests
    Given the agent is the author of a task in stages
    When it calls "spec_run"
    Then the call is refused with code "role_forbids_tool"
    And nothing starts

  @unit
  Scenario Outline: The spec tools work in another worktree of the task
    Given the task registered a pull request of another repository with the worktree "/Users/ana/work/site"
    When the agent calls "<tool>" with "worktree" "/Users/ana/work/site"
    Then it works on the specs of "/Users/ana/work/site"

    Examples:
      | tool          |
      | spec_validate |
      | spec_run      |

  @unit
  Scenario Outline: The spec tools refuse a folder that is not of the task
    Given the folder "/Users/ana/work/other" is no worktree of the task
    When the agent calls "<tool>" with "worktree" "/Users/ana/work/other"
    Then the call is refused with code "unknown_worktree" on field "worktree"
    And nothing starts

    Examples:
      | tool          |
      | spec_validate |
      | spec_run      |

  @unit
  Scenario: The tools an agent loads stay within their size
    When a node's MCP server lists its tools
    Then their definitions take at most 77000 bytes as compact JSON
