@spec:turn-permit.turn-permit
@decision:a-turn-permit-names-who-carries-it @bazel
Feature: A turn the gate lets go on always has someone carrying it to the node
  The admission gate lets a waiting turn go on by giving it a permit, and a permit exists only with
  the one that carries it: the owner of the task's host, or the takeover that starts one. When
  something else holds the task's execution (its worktree moves, its session or its account changes,
  or a card waits for the user), no permit is given: the turn keeps waiting and the gate looks again
  when that ends. A carrier that ends before the node reads the input gives the turn back to the
  wait. No elapsed time takes part. When a task owns, lends or frees its slot is the subject of
  `kept-slot.kept-slot` and does not change here.

  Scenario Outline: A turn whose execution is held gets no permit and goes on when the hold ends
    Given task "t-a" resting with no host, which owns its slot, with the message "Run the suites again" pending
    And <hold>
    When the gate decides, and then <end>
    Then "t-a" has no permit while the hold lasts and no host starts for it
    And the gate decides again because the hold ended, and one host starts for "t-a"
    And that host is handed "Run the suites again" exactly once

    Examples:
      | hold                                                      | end                                     |
      | its worktree is being moved                               | the move ends                           |
      | its worktree is being moved                               | the move fails                          |
      | its session is being changed for a new one                | the change is given up                  |
      | its account is being changed                              | the change is undone                    |
      | the card that asks the user to sign in to its account is open | the user signs in and the card is settled |

  Scenario: A carrier that ends before handing the input gives the turn back
    Given task "t-a" whose turn has a permit carried by a takeover, with the message "Run the suites again" pending
    When that takeover ends with no host and "t-a" can still start
    Then "t-a" has no permit and its turn waits again
    And the next decision of the gate gives the permit to a new takeover, whose host is handed "Run the suites again" exactly once

  Scenario: A restart of Alondra starts with no permits and loses no input
    Given task "t-a" whose turn had a permit when Alondra stopped, with the message "Run the suites again" pending
    When Alondra starts
    Then the turn of "t-a" waits until the gate gives it a permit with its carrier
    And its host is handed "Run the suites again" exactly once

  Scenario: No history leaves a turn let go on with nobody carrying it
    Given histories generated with messages to resting nodes, worktrees that move and fail to move, sign-in cards, changes of session and of account that end or are given up, hosts that exit before taking their input, pauses, full disks and restarts of Alondra
    When each step of each history is applied
    Then after every step each permit names an owner or a takeover that is still running
    And once each history rests with no hold left and room for a host, every pending input was read exactly once by its node
    And every input still pending belongs to a task that waits for the user, for another task, for its turn or for room on the Mac
