@spec:task-close.undone-points
@decision:a-point-left-undone-is-the-users-decision @bazel
Feature: A merged task closes with a point undone only when the user says so
  A task whose delivery the user accepted and whose pull requests are merged may still hold a
  point of its approved plan without evidence, such as repeating a measurement two weeks later.
  Its agent, whatever its role, names each of those points with the reason it will not be done
  in this task when it says its cleanup is done. Alondra asks the user on one card. A point left
  undone is recorded and shown as not done, never as completed. An agent may still prove the
  point and present its result, and the orchestrator may still give the point to another task of
  the same request while the user has not answered.

  Scenario: The agent names the undone point and the user gets one card
    Given task "t-a" whose accepted delivery "example/repo#7" is merged and whose approved plan has 8 points, all proved but point 8 "Repeat the count two weeks after the release"
    When its agent calls "cleanup_done" naming point 8 as not done because "It is scheduled for 15 January"
    Then the user gets one card that holds "Repeat the count two weeks after the release" and "It is scheduled for 15 January"
    And the card offers "Close without doing it" and "Go on with the task"
    And "t-a" waits for the user and its worktrees are kept

  Scenario: The card reads in the language of whoever reads it
    Given the card about point 8 of "t-a", which its agent will not do
    When it is read in Spanish
    Then its title is "Su trabajo está fusionado, pero queda un punto sin hacer"
    And its buttons are "Cerrar sin hacerlo" and "Seguir con la tarea"
    And in English its title is "Its work is merged, but one point is not done"

  Scenario Outline: The user's answer closes the task or sends it back to work
    Given the card about point 8 of "t-a", which its agent will not do
    When the user answers "<answer>"
    Then <outcome>

    Examples:
      | answer                 | outcome                                                                                                            |
      | Close without doing it | "t-a" is done with its accepted delivery, its worktrees are released and point 8 is recorded as not done with its reason |
      | Go on with the task    | "t-a" is running and its agent is told that the user wants point 8 done, with what the user wrote on the card            |

  Scenario Outline: A cleanup that does not account for the undone points is refused
    Given task "t-a" whose accepted delivery is merged and whose approved plan has points 7 and 8 without evidence
    When its agent calls "cleanup_done" <call>
    Then it is refused with "<code>" naming <named>
    And the user gets no card

    Examples:
      | call                                          | code                   | named                                                        |
      | naming no point                               | checklist_incomplete   | points 7 and 8 and how to name them as not done              |
      | naming only point 8 as not done               | checklist_incomplete   | point 7                                                      |
      | naming points 1, 7 and 8 as not done          | checklist_already_done | point 1                                                      |
      | naming points 7, 8 and 9 as not done          | checklist_unknown_item | point 9                                                      |
      | naming points 7 and 8 as not done, 8 without a reason | invalid_input  | point 8                                                      |

  Scenario: A plan presented after the acceptance is answered with the way out
    Given task "t-a" whose accepted delivery is merged and whose approved plan has point 8 without evidence
    When its agent presents a plan without point 8
    Then the plan is denied with no card
    And what the agent is told says to call "cleanup_done" naming point 8 as not done with its reason

  Scenario: The same call sent again keeps the one card
    Given the card about point 8 of "t-a", which its agent will not do
    When its agent calls "cleanup_done" again naming point 8 with the same reason
    Then the same card is the only one open about "t-a"

  Scenario: The card leaves when the point is proved
    Given the card about point 8 of "t-a", which its agent will not do
    When its agent presents a final result with evidence for its 8 points
    Then the card is withdrawn

  Scenario: The card leaves when another task takes the point
    Given the card about point 8 of "t-a", which its agent will not do
    When the orchestrator creates task "t-b" of the same request with point 8 of the approved plan of "t-a"
    Then point 8 is in the approved plan of "t-b" and "t-a" keeps points 1 to 7
    And the card is withdrawn
    And the agent of "t-a" is told that another task has taken the point

  Scenario: The user can be asked again after going on
    Given task "t-a" whose user answered "Go on with the task" on the card about point 8
    When its agent calls "cleanup_done" naming point 8 as not done because "The release was withdrawn"
    Then the user gets a new card with "The release was withdrawn"

  Scenario: A closed task shows its undone point as not done
    Given task "t-a" closed by the user with point 8 not done
    When its accepted delivery is read
    Then its approved plan reads 7 of 8 done
    And point 8 reads "Not done" with its reason, and "Pending after merge" is not shown

  Scenario: A paused task closed with unproven points records them as not done
    Given the card about points 2 and 3 of paused task "t-b", whose only pull request is merged and whose approved plan has no evidence for them
    When the user answers "Close the task"
    Then "t-b" is done
    And points 2 and 3 are recorded as not done

  Scenario: The undone point survives a restart
    Given task "t-a" closed by the user with point 8 not done
    When the daemon restarts
    Then point 8 of "t-a" is recorded as not done with its reason

  Scenario: A reopened task owes the point again
    Given task "t-a" closed by the user with point 8 not done
    When the user reopens "t-a"
    Then a final result without evidence for point 8 is refused with "checklist_incomplete"
