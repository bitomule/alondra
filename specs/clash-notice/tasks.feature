@spec:clash-notice.tasks
@decision:an-agent-reads-of-a-clash-with-its-own-change @bazel
Feature: Which tasks are compared and who is told
  The work of an agent is compared with every other task of the same repository until that task's
  work is merged or the task is cancelled, whether its agent works or not. Both agents are told,
  each with the outcome of its own next change or command. The notice is all there is: no task
  waits, no agent is woken or interrupted, and the user gets no card.

  Background:
    Given tasks "t1" and "t2" of the same repository, where "t1" changed line 50 of "src/refunds.rs"

  Scenario Outline: A task counts until its work is merged
    Given <state>
    When the agent of "t2" changes line 50 of "src/refunds.rs" to something else
    Then it gets a notice that names "t1" and "src/refunds.rs"

    Examples:
      | state                                                                              |
      | "t1" works                                                                         |
      | "t1" is paused                                                                     |
      | "t1" waits for an answer of the user                                               |
      | "t1" delivered its pull request, which is open                                     |
      | "t1" delivered its pull request, which is open, and its idle worktree was released |

  Scenario Outline: A task whose work ended does not count
    Given <state>
    When the agent of "t2" changes line 50 of "src/refunds.rs" to something else
    Then the outcome of the call is the same as without the notice

    Examples:
      | state                                                       |
      | the pull request of "t1" merged and "t1" is not closed yet  |
      | "t1" was cancelled and its worktree is still there          |

  Scenario: Work that builds on the other is not compared with it
    Given "t2" is stacked on the pull request of "t1"
    When the agent of "t2" changes line 50 of "src/refunds.rs" to something else
    Then the outcome of the call is the same as without the notice

  Scenario: The worktrees of one task are not compared with each other
    Given a subagent of "t1" that works in a worktree of its own
    When it changes line 50 of "src/refunds.rs" to something else
    Then the outcome of the call is the same as without the notice

  Scenario: The same path in another repository is no clash
    Given task "t3" of another repository that also has "src/refunds.rs"
    When the agent of "t3" changes line 50 of its "src/refunds.rs"
    Then the outcome of the call is the same as without the notice

  Scenario: Each of the two agents is told once and nothing else happens
    Given the agents of "t1" and "t2" both work
    When the agent of "t2" changes line 50 of "src/refunds.rs" to something else, and then each agent runs 3 shell commands that change nothing
    Then the agent of "t2" got 1 notice, which names "t1", with the outcome of its change
    And the agent of "t1" got 1 notice, which names "t2", with the outcome of its first command
    And no card was created, neither task depends on the other and both still work

  Scenario: An agent at rest is not woken
    Given the agent of "t1" ended its turn and waits for an answer of the user
    When the agent of "t2" changes line 50 of "src/refunds.rs" to something else
    Then the agent of "t1" gets no message and starts no turn
    And once the user answers, the first change or command of "t1" adds the notice that names "t2"

  Scenario: Two changes at the same time are seen by one side at least
    Given "t2" and "t3" have changed nothing yet
    When their agents change line 80 of "src/refunds.rs" to different things at the same time
    Then at least one of the two calls adds a notice that names the other task
    And after one more command of each agent both have exactly 1 notice of the other
