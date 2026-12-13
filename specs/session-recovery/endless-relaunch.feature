@spec:session-recovery.endless-relaunch
@decision:relaunches-end-without-progress
Feature: No task relaunches its host without end or holds a node slot without working
  A task whose hosts keep ending without progress gets a bounded number of hosts. A finished turn,
  a host Alondra stopped on purpose, or the user's answer give the task its hosts back; a takeover
  Alondra starts by itself (a daemon restart, an owner that ended, a message to the task) never
  does. When the hosts run out, the task first goes on in a new session that inherits its mission,
  approved plan, branch and pull requests; when that session runs out too, the task stops on one
  card that names the cause and offers to move it to another account or cancel it, never to try
  the same thing again. A task stopped on that card holds no slot of the gate. A task Alondra is
  starting holds a slot and reads as starting, never as not started: the slot and the state the
  task shows come from the same reading of its lifecycle.

  @id:never-opened-silent-hosts-go-anew
  Scenario: A session Claude never opened goes on in a new session after 4 silent hosts
    Given task "t1" launched for the first time, whose session never opened
    And Claude never says anything in a host of "t1"
    When 4 hosts in a row of "t1" end before Claude said anything
    Then the lifecycle records the fact "session_never_opened" for "t1"
    And the next host starts a new session whose first input holds the task's mission
    And the user has no card about "t1"

  @id:never-opened-new-session-card
  Scenario: A new session that never opens either stops the task on one card without "Try again"
    Given task "t1" titled "Publicar la versión" launched for the first time on the Claude account "Work"
    And Claude never says anything in a host of "t1"
    When 4 hosts of its first session and then 4 hosts of its new session end before Claude said anything
    Then exactly one card about "t1" is open for the user
    And in Spanish its title is "«Publicar la versión» se paró: Claude no arranca ni en una sesión nueva"
    And its options include "Cancelar la tarea" and none is "Reintentar" or "Try again"
    And no more than 9 hosts of "t1" were started in total

  @id:resumes-out-go-anew
  Scenario: Hosts that end 10 times without progress move the task to a new session
    Given task "t1" whose session opened and ran a turn
    When 10 hosts in a row of "t1" end with no turn finished in between
    Then the task goes on in a new session with the handover of its mission, plan, branch and pull requests
    And no host resumes the earlier session again
    And the user has no card about "t1"

  @id:resumes-out-in-new-session-card
  Scenario: A new session whose hosts also end 10 times without progress stops the task on a card
    Given task "t1" titled "Publicar la versión" already in a new session Alondra started for it
    When 10 hosts in a row of that new session end with no turn finished in between
    Then exactly one card about "t1" is open for the user, naming that its session kept ending before a turn could finish
    And its options include "Cancelar la tarea" and none is "Reintentar" or "Try again"
    And no host of "t1" starts until the user answers that card

  @id:automatic-takeover-keeps-count
  Scenario Outline: A takeover Alondra starts by itself does not give the task its hosts back
    Given task "t1" whose last 9 hosts ended with no turn finished in between
    When <takeover>
    And the next host of "t1" ends with no turn finished
    Then the task's hosts are counted as run out

    Examples:
      | takeover                                            |
      | the daemon restarts and takes "t1" over             |
      | the owner of "t1" ends and a new owner takes it over |
      | the user's message to "t1" takes its execution over |

  @id:progress-or-user-resets
  Scenario Outline: Progress or the user's answer give the task its hosts back
    Given task "t1" whose last 9 hosts ended with no turn finished in between
    When <reset>
    Then 9 more hosts of "t1" may end without progress before its hosts run out

    Examples:
      | reset                                                |
      | a turn of "t1" finishes                              |
      | Alondra stops the host of "t1" on purpose            |
      | the user answers the card of "t1" by moving it to another account |

  @id:stopped-task-not-retaken
  Scenario Outline: A task stopped on that card is not taken over again by anything automatic
    Given task "t1" stopped on the card that says its hosts ran out
    When <event>
    Then no host of "t1" starts and the card stays open

    Examples:
      | event                                   |
      | the daemon restarts                     |
      | the owner of "t1" ends                  |
      | the gate looks for a task to start      |
      | the orchestrator tells "t1" a message   |

  @id:contradiction-cycle-bounded
  Scenario: A host whose lifecycle contradicts it every time is replaced a bounded number of times
    Given task "t1" whose session never opened
    And every host of "t1" ends with exit code 0 before Claude says anything, so its lifecycle contradicts the host each time
    When hosts of "t1" keep replacing each other
    Then no more than 9 hosts of "t1" are started in total before the task stops on its card

  @id:starting-holds-slot-and-reads-starting
  Scenario: A task Alondra is starting holds a slot and reads as starting
    Given the gate has 3 slots and lets task "t1" start
    When the host of "t1" runs and its session has not opened yet
    Then "t1" is counted among the 3 working slots
    And "t1" reads as "running" in the task list, with the line "Arrancando" in Spanish and "Starting" in English, and never as "not started"

  @id:not-started-holds-no-slot
  Scenario: A task that does not run holds no slot
    Given task "t1" that the gate has not let start, and task "t2" stopped on the card that says its hosts ran out
    Then neither "t1" nor "t2" is counted among the working slots
    And for every task, it is counted among the working slots exactly when it reads as running and not as waiting for the user
