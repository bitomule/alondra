@spec:edit-notice.never-holds
@decision:the-daemon-tells-an-agent-the-rules-once @bazel
Feature: The notice never holds back an agent
  An edit or a command is never refused, undone or changed because of the notice. Alondra waits for
  it at most 3 seconds. Past that the agent goes on without it, the log says so, the reading goes on
  by itself and the notice comes with that agent's next change of the same part. A file whose answer
  is known is not looked up again, so only the first change of a file can wait.

  @id:slow
  Scenario: A notice that takes longer than 3 seconds is left for later
    Given a reading of the specs that takes longer than 3 seconds
    When an agent changes "src/refunds.rs"
    Then the change stands and the agent goes on at 3 seconds with the outcome of its call alone
    And the log gets one line with the session, the file and that the notice timed out

  @id:slow-comes-later
  Scenario: A late notice comes with the next change of that part
    Given an agent whose notice of "refunds" timed out and whose reading has ended since
    When it changes a file of "refunds" twice
    Then the first of the two changes adds the notice of "refunds" and the second adds nothing

  @id:fails
  Scenario Outline: A notice that cannot be made is logged and the change stands
    Given <failure>
    When an agent changes "src/refunds.rs"
    Then the change stands and the agent goes on with the outcome of its call alone
    And one line of the log names the session, the file and the reason

    Examples:
      | failure                        |
      | specs that Probata cannot read |
      | a git command that fails       |
      | a daemon that does not answer  |

  @id:tries-again
  Scenario: A notice that failed is tried again
    Given an agent whose notice of "refunds" failed because Probata could not read the specs
    And the specs were fixed since
    When it changes a file of "refunds"
    Then it gets the notice of "refunds"

  @id:known-files
  Scenario: Changing a file again reads no specs
    Given an agent that changed "src/refunds.rs" and "README.md", which no spec covers
    When it changes each of them 20 more times without touching the lines that say what they implement or test
    Then Probata reads the specs 0 more times

  @id:one-reading
  Scenario: Agents that change the same checkout at once share one reading
    Given 4 subagents in the same worktree
    When each changes "src/refunds.rs" at the same time
    Then Probata reads the specs once and each subagent gets its notice

  @id:read-only
  Scenario: Making a notice changes nothing in the project
    When an agent gets a notice
    Then every file, the index and the refs of its checkout are the same as before it was made, but for the cache Probata keeps inside ".git"
    And the only programs started for it are git commands that read the checkout
