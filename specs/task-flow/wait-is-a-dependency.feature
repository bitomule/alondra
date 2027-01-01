@spec:task-waits.wait-is-a-dependency
@decision:a-nodes-wait-is-a-dependency @bazel
Feature: A wait a node declares is a dependency of its task
  wait_for_tasks records the tasks it names in the same list of dependencies the orchestrator
  sets, so the wait is seen wherever the dependencies of the task are seen, and set_dependencies
  can take it out. A node only adds to that list: Alondra releases the wait when the other task
  lands, and only the orchestrator or the user removes one before that. A dependency never holds back
  a merge, so changing the list takes back nothing the user accepted.

  @id:recorded-as-dependency
  Scenario: A declared wait is a dependency of the task
    Given started task "t-a" with no dependency and task "t-b" titled "Fix B" not finished
    When the node of "t-a" declares with wait_for_tasks that it waits for "t-b"
    Then the dependencies of "t-a" are "t-b"
    And "t-a" reads as waiting for "Fix B"

  @id:second-wait-adds
  Scenario: A node cannot drop its own wait by naming another task
    Given started task "t-a" whose node waits for task "t-b", not finished
    And task "t-c" is done
    When the node of "t-a" calls wait_for_tasks naming only "t-c"
    Then "t-b" is still a dependency of "t-a"
    And "t-a" still waits

  @id:orchestrator-removes-it
  Scenario: The orchestrator removes a declared wait and the plan is accepted
    Given started task "t-a" whose node waits for task "t-b" titled "Fix B" through wait_for_tasks
    And the plan its node presents is refused
    When the orchestrator sets the dependencies of "t-a" to none with the reason "It is already on main"
    Then the node of "t-a" is told "The orchestrator changed what your task waits for: it no longer waits for “Fix B”. Why: It is already on main."
    And the plan its node presents next is held for the user to review

  @id:accepted-merge-stands
  Scenario: A dependency added after the user accepted the merge leaves the acceptance standing
    Given started task "t-a" whose pull request the user accepted and that is not merged yet
    When the orchestrator adds "t-b" to the dependencies of "t-a"
    Then "t-b" is a dependency of "t-a"
    And the merge the user accepted still stands

  @id:refusal-names-the-way-out
  Scenario: The refusal of a plan names what its readers can do
    Given started task "t-a" whose node waits for task "t-b" titled "Fix B" through wait_for_tasks
    When the node of "t-a" presents a plan
    Then the plan is refused with "Your task waits for “Fix B” to be done, so this plan is not reviewed: do not go on with it. If that wait is no longer needed, ask the orchestrator (ask with recipient kind orchestrator) to take it out of your task's dependencies with set_dependencies, naming the fact that proves it (for example the pull request that is already on the default branch). Once your task is running again, present the plan."

  @id:released-when-it-lands
  Scenario: Alondra releases the wait when the other task's pull request merges
    Given started task "t-a" whose node's turn ended waiting for task "t-b" titled "Fix B" through wait_for_tasks
    When the pull request of "t-b" merges and "t-b" has no work left after the merge
    Then "t-a" no longer waits
    And the node of "t-a" is told once that what it waited for is over

  @id:stored-wait-becomes-dependency
  Scenario: An open wait stored by an earlier version becomes a dependency
    Given the database of version 0.3.109 holds started task "t-a" with no dependency and an open declared wait for task "t-b"
    When Alondra opens that database
    Then the dependencies of "t-a" are "t-b"
    And "t-a" still waits for "t-b"
    And a second restart reads the same dependencies

  @id:no-unseen-or-finished-wait
  Scenario: No history leaves a task waiting for what is over or not in its state
    Given the machine model generates histories of tasks that declare waits, are given and lose dependencies, finish, are cancelled, merge pull requests and restart
    When each history runs step by step
    Then after every step each task a waiting task waits for is one of its dependencies, delivered dependencies or its stack base
    And after every step no waiting task waits only for tasks that are over
