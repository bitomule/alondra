@spec:command-runs.run-and-wake
@decision:alondra-runs-what-a-node-waits-for
Feature: Alondra runs a command and wakes the node with its outcome
  A node that has to wait for a build or a test suite hands it to Alondra with the tool
  `run_command`: 1 to 4 commands, each a program and its arguments, without a shell, run in the
  task's worktree. The node ends its turn and spends nothing while they run. When the last of them
  ends, Alondra wakes the node once with every command's outcome: its exit code, how long it ran,
  the last lines of its output (at most 200 lines and 16 KB) and the path of its whole output under
  `.scratch/runs/` in the worktree. A task has at most 4 commands running at once. Each command
  stops at its time limit: 120 minutes unless the node gives another, at most 240.

  @id:command-passes @bazel
  Scenario: A command that ends well wakes the node with exit code 0
    Given a node of task "t-1" ran `run_command` with "bazelisk test //crates/core:alondra_core_test"
    And the node ended its turn
    When the command exits with code 0 after 14 minutes
    Then the node is woken once with a message that names the command, "exit 0", "14 min", its last lines of output and the path of its whole output
    And the node ran no turn between the call and that message

  @id:command-fails @bazel
  Scenario: A command that fails wakes the node with its exit code and the end of its output
    Given a node of task "t-1" ran `run_command` with "bazelisk test //crates/core:alondra_core_test"
    And the node ended its turn
    When the command exits with code 3 after printing 5000 lines
    Then the node is woken once with a message that names the command and "exit 3"
    And the message holds the last 200 lines of its output, cut to 16 KB
    And the whole output is in the file under `.scratch/runs/` the message names

  @id:several-wake-once @bazel
  Scenario: Several commands wake the node once, when the last one ends
    Given a node of task "t-1" ran `run_command` with 3 commands that end after 2, 9 and 20 minutes, the second with code 1
    When the third command ends
    Then the node is woken exactly once, after the third command ended
    And the message lists the three commands in the order they were given, with exit codes 0, 1 and 0

  @id:waiting-is-not-an-empty-turn @bazel
  Scenario: A turn that ends with commands running is work, not an empty turn
    Given a node of task "t-1" ran `run_command` with 1 command at 10:42
    When the node ends its turn while the command runs
    Then the TUI, the iOS app and the Mac app show the task as working, not waiting, with the command's text as given and "since 10:42"
    And Alondra sends no empty-turn wake and opens no stall card for the task

  @id:node-paused-meanwhile @bazel
  Scenario: A command keeps running while its node is paused, and its outcome waits for the node
    Given a node of task "t-1" ran `run_command` with 1 command and ended its turn
    When the node is paused for the Mac's memory
    Then the command keeps running

  @id:node-paused-meanwhile-2 @bazel
  Scenario: A command keeps running while its node is paused, and its outcome waits for the node (2)
    Given a node of task "t-1" ran `run_command` with 1 command and ended its turn
    And the node is paused for the Mac's memory
    And the command keeps running
    When the command exits with code 0 while the node is paused
    Then the node is not woken while it is paused
    And when the node is resumed, its first message holds the command's outcome

  @id:task-closed-stops-commands @bazel
  Scenario Outline: A task that ends stops its commands
    Given a node of task "t-1" ran `run_command` with 2 commands that are still running
    When the task is <ended>
    Then both commands and every process they started are stopped within 10 seconds
    And the node gets no message about them

    Examples:
      | ended     |
      | cancelled |
      | closed    |

  @id:time-limit @bazel
  Scenario: A command that reaches its time limit is stopped
    Given a node of task "t-1" ran `run_command` with 1 command and a time limit of 30 minutes
    When the command is still running after 30 minutes
    Then the command and every process it started are stopped
    And the node is woken with a message that names the command and "stopped at its time limit of 30 min"

  @id:cannot-start @bazel
  Scenario: A command that cannot start is reported, not waited for
    Given a node of task "t-1"
    When it runs `run_command` with a program that does not exist
    Then the node is woken with a message that names the command and "could not start" with the reason

  @id:limits @bazel
  Scenario Outline: A call outside the limits is refused and starts nothing
    Given a node of task "t-1" with <running> commands running
    When it runs `run_command` with <given>
    Then the call is refused with code "invalid_input" saying "<message>"
    And no new command starts

    Examples:
      | running | given                                 | message                                    |
      | 0       | 0 commands                            | commands holds 1 to 4 items                |
      | 0       | 5 commands                            | commands holds 1 to 4 items                |
      | 3       | 2 commands                            | a task runs at most 4 commands at once     |
      | 0       | 1 command with a time limit of 300    | a time limit is 1 to 240 minutes           |

  @id:sent-twice-runs-once @bazel
  Scenario: The same call sent twice runs its commands once
    Given a node of task "t-1" ran `run_command` with interaction id "t-1-run-1" and 1 command
    When it sends the same call again with interaction id "t-1-run-1"
    Then the second call is answered with the run already started
    And the command runs once

  @id:alondra-restarts @bazel
  Scenario: Commands cut by a restart of Alondra are reported
    Given a node of task "t-1" ran `run_command` with 1 command that is still running
    When Alondra restarts
    Then the command and every process it started are stopped
    And the node is woken with a message that names the command and "cut short by a restart of Alondra; run it again"

  @id:guide-hands-waits-to-alondra @agent
  Scenario: The guides tell a node to hand its builds and suites to Alondra
    Criteria: they tell it to run builds and test suites with `run_command`, and the pending tests of the specs with `spec_run`, and end its turn
    Criteria: they tell it never to wait with sleep, until, tail or repeated status checks
    Criteria: no line of them still tells it to start a long command in the background and wait for its notification
    Given the alondra skill, the spec-validation skill and the repository's AGENTS.md and docs/running-tests.md
    When a node reads them
    Then they tell it to run builds and test suites with `run_command`, and the pending tests of the specs with `spec_run`, and end its turn
    And they tell it never to wait with sleep, until, tail or repeated status checks
    And no line of them still tells it to start a long command in the background and wait for its notification
