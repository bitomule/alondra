@spec:clash-notice.never-holds
@decision:an-agent-reads-of-a-clash-with-its-own-change @bazel
Feature: Looking for clashes never holds back an agent
  Alondra looks when an agent changes a file or ends a command, never on a timer. The agent waits at
  most the 3 seconds it already waits for the notice of the rules, both together. What cannot be
  read is logged and left out, and looking changes nothing in any worktree.

  Scenario: A look that takes longer than 3 seconds is left for the next change
    Given a comparison that takes longer than 3 seconds
    When the agent of "t2" changes "src/refunds.rs" twice, the second time once the comparison ended
    Then the first call goes on at 3 seconds with its outcome alone and the second adds the notice of the clash
    And the log has one line with the session and that the look timed out

  Scenario: A slow reading of the specs does not hold the clash
    Given a reading of the specs that takes longer than 3 seconds
    When the agent of "t2" changes line 50 of "src/refunds.rs", which clashes with "t1"
    Then the notice of the clash is added to that call

  Scenario: A task that cannot be read does not hide the others
    Given "t1" and "t3" both clash with "t2" and git cannot read the worktree of "t1"
    When the agent of "t2" runs a shell command
    Then it gets a notice that names "t3"
    And one line of the log names "t1" and the reason

  Scenario: Nothing new compares nothing
    Given 10 tasks of the same repository with 40 changed files each, already compared with "t2"
    When the agent of "t2" runs 20 shell commands that change nothing while no other task changes anything
    Then no file is compared again
    And git is run at most as often for each command as with "t2" alone in the repository

  Scenario: Only files both tasks changed are compared
    Given "t1" changed 40 files and "t2" changed 40, 2 of them the same
    When the agent of "t2" runs a shell command
    Then 2 files are compared

  Scenario: Looking changes nothing
    When Alondra looks for the clashes of "t2" with "t1"
    Then the files, the index and the refs of both worktrees are the same as before

  Scenario: Each clash told is recorded once in its task
    Given the agent of "t2" was told that it clashes with "t1" in 2 files, and a notice about a third file never reached it
    When the records of "t2" are read
    Then there are 2, each with the other task, the file, the agent and the time
