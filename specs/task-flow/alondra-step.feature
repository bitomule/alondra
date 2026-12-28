@spec:finished-checks.alondra-step
@decision:a-task-never-stands-still-with-nobody-on-it
Feature: A step of Alondra exists only while someone is taking it
  A task reads that Alondra takes a step for it only while that step is under way and something that
  is alive takes it: the host that starts or is handed an input, the change of agent, the writing of
  its approved specs, the orchestrator that owes it an answer, the merge or the close. The step ends
  when it is done, when it fails or when what takes it is gone, and in that same step the task goes
  on: another host takes what is still owed, or its node is woken once with what the task lacks. No
  clock decides it. So a task never keeps a slot in use with nobody moving it, and an open pull
  request always belongs to a task with an agent at work, a command that runs, a step under way or a
  wait with something that ends it: the user, another task, the Mac, the usage limit, the provider's
  service, a pause, the queue or a case the orchestrator has open about it. A task whose hosts keep
  failing before they start is the subject of `session-recovery.never-starts`.

  @id:change-of-agent-nobody-takes @unit
  Scenario: A change of agent whose host closes before taking its first input gets another host
    Given task "t-a" that owns a slot, with a change of agent ready to start and 2 messages waiting for it
    When the host that was to take that change closes before it takes its first input
    Then in that same step the change of agent is owed to another host
    And exactly one host starts for "t-a", takes the 2 messages once and the change of agent ends
    And the user has no card about "t-a"

  @id:step-without-owner-wakes @unit
  Scenario Outline: A step that ends without being done wakes the node once
    Given task "t-a" that owns a slot, whose node rests and whose pull request "example/repo#7" is open and not presented
    And the only thing under way for "t-a" is <step>
    When <end>
    Then in that same step "t-a" stops reading that Alondra takes a step
    And its node is woken once with what the task lacks
    And the user has no card about "t-a"

    Examples:
      | step                              | end                                                    |
      | the writing of its approved specs | the write fails with "No space left on device"         |
      | a step taken when Alondra stopped | Alondra starts again and nothing alive takes that step |

  @id:stored-stuck-tasks-go-on @unit
  Scenario Outline: A task version 0.3.107 left with a step nobody takes goes on after the update
    Given the state stored by version 0.3.107 holds running task "t-a" with the reason "alondra_step", which owns a slot, and <left>
    When Alondra starts after the update
    Then the node of "t-a" gets one turn, <told>
    And the user has no card about "t-a"

    Examples:
      | left                                                                               | told                                            |
      | whose pull request "example/repo#7" has every check passed and is not presented    | told that the checks of "example/repo#7" passed |
      | whose pull request "example/repo#7" has the check "CI" failed and is not presented | told that "CI" failed on "example/repo#7"       |
      | whose change of agent was ready and has had no host since, with 2 messages waiting | which takes the 2 messages once                 |
      | whose approved specs were never written because its folder had been released       | told to commit the specs, written in its folder |

  @id:nobody-on-it-is-impossible @unit
  Scenario: No history leaves a task standing still with nobody on it
    Given histories generated with answers of the user whose host ends before taking them, approved specs still to write when the folder was released, checks that finish failed or passed on a pull request that is not presented, changes of agent whose host closes, validations sent back, commands that end, waits for other tasks that end, pauses, usage limits and restarts of Alondra
    When each step of each history is applied
    Then after every step each task that reads the reason "alondra_step" has exactly one step under way and what takes it is alive
    And each task with an open pull request has a turn or a command that runs, a step under way, a place in the queue, a case the orchestrator has open about it, or a wait for the user, another task, the Mac, the usage limit, the provider's service or the end of a pause
    And each task that counts as working has a turn or a command that runs or a step under way
    And once every step under way has ended, each answer of the user, approved spec and finish of checks that still holds and whose task waits for nothing has reached its node exactly once
