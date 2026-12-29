@spec:task-waits.task-wait
@decision:a-wait-always-has-something-that-ends-it
Feature: A node that waits for another task is always told when that wait ends
  A task waits for another only through the domain: a dependency the orchestrator sets, or a
  wait its node declares with wait_for_tasks. Whatever ends that wait (the other task done,
  cancelled, continued by another task, or taken out of what the task waits for), the node of a
  task that already started is told in the same step what happened. A cancelled task never stays
  as a wait of a started task: Alondra takes it out by itself and tells the node, or moves the
  wait to the task that continues it. A turn that ended waiting for tasks that no longer hold
  anything able to end that wait is an empty turn, and the node is woken as for any node that
  stops. Alondra never reads what a node wrote to learn what it waits for. A task that has not
  started keeps waiting for a cancelled dependency until the orchestrator re-plans it, as before.

  @id:cancelled-dependency-removed @bazel
  Scenario: A cancelled task is taken out of the waits of a started task and its node is told
    Given started task "t-a" whose node's turn ended waiting for task "t-b" titled "Fix B"
    And "t-b" is a dependency of "t-a" and a wait its node declared with wait_for_tasks
    When the orchestrator cancels "t-b" with the reason "Replaced by a smaller fix"
    Then "t-b" is neither a dependency of "t-a" nor a wait of its node
    And in that same step the node of "t-a" is told a message whose first line is "What you were waiting for is over: “Fix B”."
    And that message holds the lines "### “Fix B”" and "It was cancelled: Replaced by a smaller fix. Nothing of it landed."
    And that message holds "Alondra took it out of what your task waits for: go on without it, or ask the orchestrator for what replaces it."
    And "t-a" reads as in progress
    And the orchestrator gets no notice to re-plan "t-a"

  @id:cancelled-without-reason @bazel
  Scenario: A task cancelled with no reason
    Given started task "t-a" whose node waits for task "t-b" titled "Fix B" through wait_for_tasks
    When the user cancels "t-b" without a reason
    Then the node of "t-a" is told a message that holds the line "It was cancelled, with no reason given. Nothing of it landed."

  @id:cancelled-with-merged-pr @bazel
  Scenario: A cancelled task whose pull request merged says what landed
    Given started task "t-a" whose node waits for task "t-b" titled "Fix B", a dependency of "t-a"
    And the pull request "example/repo#9" of "t-b" merged
    When "t-b" is cancelled with the reason "Closed by hand"
    Then the node of "t-a" is told a message that holds the line "It was cancelled: Closed by hand. Its pull request https://github.com/example/repo/pull/9 merged: what it changed is on the default branch."
    And that message does not hold "Nothing of it landed"

  @id:other-waits-remain @bazel
  Scenario: A cancelled task among several the task waits for
    Given started task "t-a" whose node's turn ended waiting for tasks "t-b" titled "Fix B" and "t-c" titled "Fix C", both dependencies of "t-a"
    When "t-b" is cancelled with the reason "Not needed"
    Then "t-b" is no longer a dependency of "t-a" and "t-c" still is
    And "t-a" still waits for "t-c" and its node is told nothing

  @id:other-waits-remain-2 @bazel
  Scenario: A cancelled task among several the task waits for (2)
    Given started task "t-a" whose node's turn ended waiting for tasks "t-b" titled "Fix B" and "t-c" titled "Fix C", both dependencies of "t-a"
    And "t-b" is cancelled with the reason "Not needed"
    And "t-b" is no longer a dependency of "t-a" and "t-c" still is
    And "t-a" still waits for "t-c" and its node is told nothing
    When "t-c" is done with the final result "Fixed C"
    Then the node of "t-a" is told one message that holds both "### “Fix C”" with "Fixed C" and "### “Fix B”" with "It was cancelled: Not needed. Nothing of it landed."

  @id:continuation-takes-the-wait @bazel
  Scenario: The wait moves to the task that continues the cancelled one
    Given started task "t-a" whose node's turn ended waiting for task "t-b" titled "Fix B", a dependency of "t-a" and a wait its node declared
    And task "t-d" titled "Fix B again" continues "t-b" and is not finished
    When "t-b" is cancelled
    Then "t-d" is a dependency of "t-a" and a wait of its node, and "t-b" is neither
    And "t-a" still waits
    And the node of "t-a" is told "“Fix B” was cancelled and “Fix B again” continues it: your task now waits for “Fix B again”. End your turn; Alondra tells you when that wait is over."

  @id:continuation-takes-the-wait-2 @bazel
  Scenario: The wait moves to the task that continues the cancelled one (2)
    Given started task "t-a" whose node's turn ended waiting for task "t-b" titled "Fix B", a dependency of "t-a" and a wait its node declared
    And task "t-d" titled "Fix B again" continues "t-b" and is not finished
    And "t-b" is cancelled
    And "t-d" is a dependency of "t-a" and a wait of its node, and "t-b" is neither
    And "t-a" still waits
    And the node of "t-a" is told "“Fix B” was cancelled and “Fix B again” continues it: your task now waits for “Fix B again”. End your turn; Alondra tells you when that wait is over."
    When "t-d" is done with the final result "Fixed B"
    Then the node of "t-a" is told a message whose first line is "What you were waiting for is over: “Fix B again”." and that holds "Fixed B"

  @id:continuation-already-done @bazel
  Scenario: The task that continues the cancelled one has already finished
    Given started task "t-a" whose node waits for task "t-b" titled "Fix B", a dependency of "t-a"
    And task "t-d" titled "Fix B again" continues "t-b" and is done with the final result "Fixed B"
    When "t-b" is cancelled
    Then "t-a" waits for neither "t-b" nor "t-d"
    And the node of "t-a" is told a message whose first line is "What you were waiting for is over: “Fix B again”." and that holds "Fixed B"

  @id:not-started-waits-for-replan @bazel
  Scenario: A task that has not started keeps waiting for the orchestrator's re-plan
    Given task "t-e" that has not started and depends on task "t-b" titled "Fix B"
    When "t-b" is cancelled
    Then "t-b" is still a dependency of "t-e" and "t-e" does not start
    And the orchestrator is told that "t-e" waits for "t-b", which was cancelled, and to re-plan it

  @id:dependencies-changed-tell-the-node @bazel
  Scenario Outline: A change of a started task's dependencies reaches its node with the orchestrator's reason
    Given started task "t-a" whose node's turn ended waiting for task "t-b" titled "Fix B", its only dependency
    And task "t-c" titled "Fix C" is not finished
    When the orchestrator sets the dependencies of "t-a" to <dependencies> with the reason "Its fix is already on main"
    Then in that same step the node of "t-a" is told "The orchestrator changed what your task waits for: <change>. Why: Its fix is already on main."
    And that message ends with "<next>"

    Examples:
      | dependencies | change                                                         | next                                                          |
      | none         | it no longer waits for “Fix B”                                 | Go on with your task.                                         |
      | "t-c"        | it no longer waits for “Fix B”; it now waits for “Fix C”       | End your turn; Alondra tells you when that wait is over.      |
      | "t-b", "t-c" | it now also waits for “Fix C”                                  | End your turn; Alondra tells you when that wait is over.      |

  @id:dependencies-changed-without-reason @bazel
  Scenario: A change of dependencies with no reason
    Given started task "t-a" whose node's turn ended waiting for task "t-b" titled "Fix B", its only dependency
    When the orchestrator sets the dependencies of "t-a" to none without a reason
    Then the node of "t-a" is told "The orchestrator changed what your task waits for: it no longer waits for “Fix B”. It gave no reason."
    And that message ends with "Go on with your task."

  @id:wait-nothing-ends-is-empty @bazel
  Scenario Outline: A turn that waits for what nothing can end is an empty turn
    Given started task "t-a" whose node's turn ended waiting for task "t-b" titled "Fix B"
    And <state>, and the node was told nothing of it
    When Alondra handles the end of that wait
    Then the node of "t-a" is woken with the line "Your turn ended waiting for “Fix B”, and nothing holds that wait any more: <why>. Go on with your task, or wait again with wait_for_tasks naming what you need."
    And the wake counts as one stop of "t-a", as for a turn that ends empty

    Examples:
      | state                                                                                        | why                                          |
      | "t-b" is cancelled and its wait declared with wait_for_tasks is recorded as ended             | “Fix B” was cancelled                        |
      | "t-b" is done and its wait declared with wait_for_tasks is recorded as ended                  | “Fix B” is over                              |
      | "t-b" is open and is neither a dependency of "t-a" nor a wait its node declared               | “Fix B” is no longer something your task waits for |

  @id:wait-nothing-ends-past-limit @bazel
  Scenario: A node that keeps stopping on such a wait goes to the orchestrator
    Given started task "t-a" whose node was woken as many times in a row as the limit of wakes allows, the last time because nothing held its wait for "t-b"
    When the turn of its node ends again with no result, no question and nothing it waits on
    Then a stall case of "t-a" is opened for the orchestrator
    And "t-a" is not cancelled

  @id:open-wait-holds-the-turn @bazel
  Scenario: A wait something can still end holds the turn
    Given started task "t-a" whose node's turn ended waiting for task "t-b" titled "Fix B"
    And "t-b" is open and a dependency of "t-a"
    When Alondra handles the end of that turn
    Then the node of "t-a" is not woken and no stall case is opened
    And "t-a" reads as waiting for "Fix B"

  @id:prose-is-never-a-wait @bazel
  Scenario: A wait the node only wrote is no wait
    Given started task "t-a" with no dependency and no wait declared with wait_for_tasks
    And whose node's last message says it waits for task "t-b"
    When the turn of its node ends with nothing of its own running
    Then "t-a" has no dependency and its node no declared wait
    And the node of "t-a" is woken as for any turn that ends empty

  @bazel
  Scenario: The terminal has no command to report a wait
    Given the environment of a node's session
    When "alondra report-wait 'the deployment'" of this build runs there
    Then it ends with 2 saying that the command is unknown
    And the line of "alondra help" that lists the other commands ends with "orchestrator · report · spec      (alondra help more)"

  @bazel
  Scenario: A wait an earlier version left in a file shows nowhere
    Given a working task whose host folder holds a "wait.json" that an earlier version wrote with "what" "the deployment"
    And its node runs the command "make test"
    When the task's row is shown
    Then the row shows "make test" as what the node does

  @id:stored-ended-wait-woken @bazel
  Scenario: A node a stored state left waiting for nothing is woken after the update
    Given the state stored by version 0.3.81 holds started task "t-a", in progress, with no dependency
    And whose node's turn ended waiting for task "t-b" titled "Fix B", cancelled, whose wait declared with wait_for_tasks is recorded as ended
    And the node was told nothing since
    When Alondra reads that state and handles its next command
    Then the node of "t-a" is woken with the line "Your turn ended waiting for “Fix B”, and nothing holds that wait any more: “Fix B” was cancelled. Go on with your task, or wait again with wait_for_tasks naming what you need."

  @id:stored-cancelled-dependency-removed @bazel
  Scenario: A started task a stored state left depending on a cancelled task
    Given the state stored by version 0.3.81 holds started task "t-a", waiting for its dependency "t-b" titled "Fix B", which is cancelled
    When Alondra reads that state and handles its next command
    Then "t-b" is no longer a dependency of "t-a"
    And the node of "t-a" is told a message whose first line is "What you were waiting for is over: “Fix B”."

  @id:told-once @bazel
  Scenario: The node is told once, also across a restart
    Given started task "t-a" whose node's turn ended waiting for task "t-b" titled "Fix B", a dependency of "t-a" and a wait its node declared
    When "t-b" is cancelled
    And Alondra restarts before the message reaches the node
    Then after the restart the node of "t-a" gets the message about "Fix B" once
    And a second cancel of "t-b" is refused with "task_not_active" and the node is told nothing more

  @id:rules-name-the-domain-wait @agent
  Scenario: The agents' rules say a wait lives in the domain and how it ends
    Criteria: the node's skill says the only waits Alondra keeps are wait_for_tasks and post_merge_work with waits_for, that a text never holds or ends one, and that Alondra tells the node when its wait ends however it ends
    Criteria: the orchestrator's skill says that Alondra takes a cancelled task out of the waits of a started task by itself, or moves them to the task that continues it, and tells its node
    Criteria: the orchestrator's skill says to re-plan only the tasks that have not started, and that the reason it gives set_dependencies reaches the node of a started task
    Given the skill of a node and the skill of the orchestrator
    When they say how a task waits for another
    Then the node's skill says the only waits Alondra keeps are wait_for_tasks and post_merge_work with waits_for, that a text never holds or ends one, and that Alondra tells the node when its wait ends however it ends
    And the orchestrator's skill says that Alondra takes a cancelled task out of the waits of a started task by itself, or moves them to the task that continues it, and tells its node
    And the orchestrator's skill says to re-plan only the tasks that have not started, and that the reason it gives set_dependencies reaches the node of a started task
