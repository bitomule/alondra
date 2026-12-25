@spec:session-recovery.launch-check
@decision:a-session-is-resumed-only-when-it-can-open
Feature: A session is resumed only when its folder and its transcript are there
  Before any host launches for a task that has a session, Alondra checks two facts: the task's
  work folder exists, and Claude Code's transcript of that session is where Claude looks for it
  (a transcript of that session whose working folder is the task's folder). Only when both hold
  does the host resume the session. A missing folder is recreated from the task's branch, or
  from its base when the branch is gone, and the task goes on in a new session with a handover.
  A missing transcript also means a new session with a handover. The handover carries the
  approved plan, the branch, the open pull requests and the file of the task's records, which
  holds the mission, as a new session after a lost history already does. A new session runs the
  task's model and effort as its account offers them at that moment, however many times the
  account's catalog of models was read since they were chosen. The check runs on every
  launch: the first one, a retake, a replacement of an ended host and the takeover after a
  restart. No card reaches the user for any of this.

  @id:both-present-resumes @unit
  Scenario: A task whose folder and transcript are there resumes its session
    Given task "t1" with session "s1", its folder "repo/.claude/worktrees/t1" on disk and the transcript of "s1" written from that folder
    When a host launches for "t1"
    Then the host resumes session "s1" in "repo/.claude/worktrees/t1"
    And the task records no new session

  @id:folder-missing-recreated-from-branch @unit
  Scenario: A deleted folder is recreated from the task's branch and the task goes on in a new session
    Given task "t1" with session "s1", branch "worktree-t1" holding commit "c2" and pull request #7 open
    And its folder "repo/.claude/worktrees/t1" was deleted with "git worktree remove --force --force"
    When a host launches for "t1"
    Then the folder "repo/.claude/worktrees/t1" exists with branch "worktree-t1" checked out at "c2"
    And the host starts a session other than "s1" in that folder
    And its first input names the approved plan, branch "worktree-t1", pull request #7 and the file of the task's records, which holds the mission
    And the task reads "Sesión nueva: su carpeta de trabajo se borró y Alondra la recreó desde su rama" in Spanish and "New session: its work folder was deleted and Alondra recreated it from its branch" in English
    And the user has no new card

  @id:folder-missing-branch-only-on-remote @unit
  Scenario: A deleted folder whose branch only exists on the remote is recreated from the remote branch
    Given task "t1" whose folder was deleted and whose branch "worktree-t1" exists only as "origin/worktree-t1" at commit "c2"
    When a host launches for "t1"
    Then the folder "repo/.claude/worktrees/t1" exists with a local branch "worktree-t1" at "c2"
    And the host starts a new session in that folder and the user has no new card

  @id:folder-missing-no-branch-uses-base @unit
  Scenario: A deleted folder whose branch is gone everywhere is recreated from the task's base
    Given task "t1" with base "main" whose folder was deleted and whose branch exists neither locally nor on the remote
    When a host launches for "t1"
    Then the folder "repo/.claude/worktrees/t1" exists on a new branch "worktree-t1" made from "origin/main"
    And the task reads "Sesión nueva: su carpeta de trabajo y su rama se borraron; Alondra la recreó desde main" in Spanish and "New session: its work folder and its branch were deleted; Alondra recreated it from main" in English
    And the host starts a new session in that folder and the user has no new card

  @id:folder-missing-transcript-missing @unit
  Scenario: A task whose folder and transcript are both gone goes on in one new session
    Given task "t1" with session "s1" whose folder was deleted and whose transcript of "s1" was deleted
    When a host launches for "t1"
    Then exactly one folder is recreated and exactly one new session starts
    And the task reads the line about its recreated folder
    And the user has no new card

  @id:transcript-missing-new-session @unit
  Scenario: A task whose folder is there but whose transcript is not goes on in a new session
    Given task "t1" with session "s1" whose folder is on disk and whose transcript of "s1" is missing
    When a host launches for "t1"
    Then the host starts a session other than "s1" in the task's folder with the handover as its first input
    And the task reads "Sesión nueva: el historial de la anterior se borró" in Spanish and "New session: the history of the earlier one was deleted" in English
    And the user has no new card

  @id:catalog-read-again-keeps-model @unit
  Scenario: A catalog read again since the model was chosen does not stop the new session
    Given task "t1" resting with model "m1" at effort "high", chosen from reading "r1" of its account's catalog
    And the account's catalog was read again as "r2", which offers "m1" at effort "high", and the transcript of its session is missing
    When the user tells "t1" "Now the changelog."
    Then a new session starts with the handover and that text, running "m1" at effort "high" from reading "r2"
    And "t1" is not in the state "cannot_start" and the user has no new card

  @id:catalog-read-while-preparing @unit
  Scenario: A catalog read again while the new session is prepared does not stop it
    Given task "t1" whose new session is already requested and has not started yet
    When the account's catalog is read again offering its model, before the new session starts
    Then the new session starts with that model from the latest reading
    And the user has no new card

  @id:transcript-of-another-folder @unit
  Scenario: A transcript written from another folder does not count as the task's transcript
    Given task "t1" with session "s1" whose folder is on disk
    And the only transcript of "s1" was written from the folder "repo/.claude/worktrees/other"
    When a host launches for "t1"
    Then the host starts a session other than "s1" and the user has no new card

  @id:never-resumes-blind @unit
  Scenario Outline: When a new session cannot be recorded, no host resumes a session that cannot open
    Given task "t1" with session "s1" whose transcript of "s1" is missing
    And <situation>
    When a host launches for "t1"
    Then no host is launched to resume "s1"
    And <outcome>

    Examples:
      | situation                                         | outcome                                                                                          |
      | "t1" never finished a turn                        | the host starts a new session that starts from the handover, whose records file holds the mission |
      | a change of "t1"'s session is already under way   | the host launches only once that change ends, in the session it leaves                           |
      | an earlier new session of "t1" was aborted        | the host starts a new session with the handover                                                  |

  @id:every-launch-checks @unit
  Scenario Outline: Every way a host launches runs the check
    Given task "t1" whose folder was deleted
    When <launch>
    Then the folder is recreated before the host starts and the host starts a new session

    Examples:
      | launch                                                   |
      | "t1" leaves the gate for its first host                  |
      | the host of "t1" ended and its owner replaces it         |
      | the daemon restarts and takes "t1" over                  |
      | the user answers "Try again" on a card of "t1"           |

  @id:two-launches-one-recovery @unit
  Scenario: Two launches for the same task at once recreate one folder and start one new session
    Given task "t1" whose folder was deleted
    When the user answers "Try again" on its card while its owner replaces its ended host
    Then the folder is recreated once and exactly one new session starts
    And exactly one host runs for "t1"

  @id:restart-mid-recovery @unit
  Scenario: A restart after the new session is requested and before it starts starts one new session
    Given task "t1" whose folder Alondra recreated and whose new session is already requested and has not started yet
    When the daemon restarts
    Then the folder is not recreated again and exactly one new session starts for "t1"

  @id:recovery-records-read-back @unit
  Scenario: The causes of a new session read back as written
    Given a lifecycle journal holding a new session for each cause: transcript deleted, folder recreated from its branch, folder recreated from its base, and resumed session never started
    When each record is written and read again
    Then each record reads back equal to what was written
    And a journal written by the previous version, with only "transcript deleted", reads back unchanged
