@spec:edit-notice.once
@decision:the-daemon-tells-an-agent-the-rules-once
Feature: Who gets the notice and when it is repeated
  The agent of a task and each of its subagents get the notice of a part once, because a subagent
  does not see what the main agent read. An agent whose conversation was compacted (summed up to
  make room) may have lost it, so it gets the notice again the next time it changes that part.
  Pausing, resuming or restarting anything does not repeat it.

  @id:same-part-once @unit
  Scenario: A second change of the same part says nothing
    Given an agent that got the notice of "refunds" when it changed "src/refunds.rs"
    When it changes "src/refunds.rs" again and then "src/refund_limits.rs", another file of "refunds"
    Then only the first change of the three has a notice

  @id:another-part @unit
  Scenario: Another part has its own notice
    Given an agent that got the notice of "refunds"
    When it changes a file that names rules of "refunds" and of "invoices"
    Then it gets a notice of "invoices" alone

  @id:two-at-once @unit
  Scenario: Two changes at the same time give one notice
    Given an agent that makes two changes to files of "refunds" in the same step
    When both changes end, in either order
    Then exactly one of them adds the notice of "refunds"

  @id:each-subagent @unit
  Scenario Outline: A subagent gets its own notice
    Given a <provider> task whose main agent got the notice of "refunds"
    When its subagent "a" changes a file of "refunds", then its subagent "b" does, and then "a" does again
    Then "a" got the notice once, "b" got it once and the main agent still has one

    Examples:
      | provider |
      | Claude   |
      | Codex    |

  @id:after-compaction @unit
  Scenario Outline: An agent whose conversation was compacted gets it again
    Given a <provider> agent that got the notice of "refunds"
    And its conversation was compacted
    When it changes a file of "refunds" twice
    Then the first of the two changes adds the notice and the second adds nothing

    Examples:
      | provider |
      | Claude   |
      | Codex    |

  @id:after-resume @unit
  Scenario Outline: Resuming a session does not repeat it
    Given an agent that got the notice of "refunds" once
    And <event>
    When the agent changes a file of "refunds" again
    Then it still has that one notice and no other

    Examples:
      | event                              |
      | its session was paused and resumed |
      | a new host resumed its session     |
      | the daemon restarted               |

  @id:next-stage @unit
  Scenario: The agent of the next stage gets its own
    Given a task whose first agent got the notice of "refunds" and handed the task over
    When the next agent, in a new session, changes a file of "refunds"
    Then it gets the notice of "refunds"
