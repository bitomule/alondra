@spec:edit-notice.detail
@decision:the-daemon-tells-an-agent-the-rules-once
Feature: Asking for the detail of a file or a rule
  The tool "spec_rules" gives an agent everything the specs say about one file or one rule, as the
  worktree holds it now, uncommitted changes included. For each rule: its reference, title, steps,
  examples, how it is proven and its state; then the decisions with their text and the checks a
  change re-opens. A long answer comes in pages. It reads and changes nothing.

  @id:file @unit
  Scenario: A file gives the rules of its parts
    Given "src/refunds.rs", which implements "refunds" and names its rule "refunds/limit"
    When a node of the task calls "spec_rules" with that file
    Then the answer holds every rule of "refunds" with its reference, title, steps, examples, methods and state, "refunds/limit" first
    And it holds the decisions they rest on, with their text, and each check a change to the file re-opens

  @id:rule @unit
  Scenario: A rule gives that rule alone
    When a node calls "spec_rules" with the rule "refunds/limit"
    Then the answer holds that one rule and the decisions it rests on

  @id:pages @unit
  Scenario: A long answer comes in pages
    Given a file whose detail takes 1100000 bytes
    When a node calls "spec_rules" with it and then again with the "next" of each answer until there is none
    Then each answer takes at most 32768 bytes
    And the pages put together are the whole detail, with every rule exactly once

  @id:changed-between-pages @unit
  Scenario: Specs that change between two pages start again
    Given a node that got the first page of a file's detail
    And the specs of the worktree changed since
    When it asks for the next page
    Then the call is refused with the code "specs_changed" and says to ask again from the first page

  @id:uncovered @unit
  Scenario: A file no spec covers says so
    When a node calls "spec_rules" with "README.md", which no spec covers
    Then the answer has an empty list of rules and says that no spec covers the file

  @id:refusals @unit
  Scenario Outline: A question it cannot answer is refused with its reason
    When a node calls "spec_rules" with <question>
    Then the call is refused with the code "<code>" and what to send instead

    Examples:
      | question                                              | code             |
      | the rule "refunds/none", which does not exist         | unknown_rule     |
      | both a file and a rule                                | invalid_input    |
      | neither a file nor a rule                             | invalid_input    |
      | a file outside the worktrees of its task              | outside_worktree |
      | a file of a project whose specs Probata does not read | specs_off        |

  @id:does-not-count @unit
  Scenario: Asking for the detail does not replace the notice
    Given an agent that called "spec_rules" with "src/refunds.rs" and got no notice yet
    When it changes "src/refunds.rs"
    Then it gets the notice of "refunds"
