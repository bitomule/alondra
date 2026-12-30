@spec:clash-notice.once
@decision:an-agent-reads-of-a-clash-with-its-own-change @bazel
Feature: When a clash is told again
  An agent is told of each file it clashes in with another task once. A file it was not told of
  gives another notice, with that file alone. After its conversation is compacted (summed up to make
  room) it is told once more of what still clashes. As with the notice of the rules, the main agent
  and each subagent are told apart, because one does not see what the other read.

  Background:
    Given tasks "t1" and "t2" of the same repository that clash in "src/refunds.rs", and the agent of "t2" was told

  Scenario Outline: What was told is not told again
    Given <event>
    When the agent of "t2" changes "src/refunds.rs" again and the two still clash there
    Then the outcome of the call is the same as without the notice

    Examples:
      | event                                                             |
      | nothing happened since                                            |
      | "t1" changed other lines of "src/refunds.rs" that clash too       |
      | the two stopped clashing for a while and clash again              |
      | the daemon restarted                                              |
      | the session of "t2" was paused and resumed                        |

  Scenario: Another file gives a notice with that file alone
    Given "t1" also changed line 10 of "src/invoices.rs"
    When the agent of "t2" changes line 10 of "src/invoices.rs" to something else
    Then it gets a notice that names "t1" and "src/invoices.rs" and does not name "src/refunds.rs"

  Scenario: Another task gives its own notice
    Given task "t3" of the same repository
    When "t3" changes line 50 of "src/refunds.rs" to a third thing and then the agent of "t2" runs a shell command
    Then the agent of "t2" gets a notice that names "t3" and does not name "t1"

  Scenario Outline: A compacted conversation is told once more of what still clashes
    Given the conversation of the agent of "t2", on <provider>, was compacted
    When it runs two shell commands
    Then the first adds the notice that names "t1" and "src/refunds.rs" and the second adds nothing

    Examples:
      | provider |
      | Claude   |
      | Codex    |

  Scenario: The agent of the next stage is told
    Given "t2" was handed to another agent, in a new session
    When that agent runs a shell command
    Then it gets the notice that names "t1" and "src/refunds.rs"

  Scenario: A subagent is told apart
    Given a subagent of "t2" in the same worktree
    When the subagent runs two shell commands
    Then the first adds the notice that names "t1" and "src/refunds.rs" and the second adds nothing
