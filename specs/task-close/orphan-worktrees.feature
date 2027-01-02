@spec:task-close.orphan-worktrees
@decision:only-an-ended-tasks-worktree-is-removed @bazel
Feature: Only a worktree an ended task owned is removed, and one no task recorded is listed
  At each start of the daemon and at the end of a task, Alondra removes a worktree that a done or
  cancelled task recorded as its own when it is not locked, holds no uncommitted or untracked file
  and every commit of it is in the default branch or on a remote. Its branch stays. A worktree no
  task ever recorded is never removed, however clean: a release, a manual session or another tool
  may be using it. "alondra doctor" lists it with its path so the user can decide. The one
  exception is a subagent folder nobody owns, which task-close.orphan-subagent-worktrees covers.

  A lock another program put on a task's worktree never keeps the task from ending: the folder
  stays as it is, its record ends as "left locked" and nobody is asked. No timer watches the lock.
  Once it is gone, the next start of the daemon releases the folder with the usual rules, and the
  end of another task before that removes it if it is clean.

  @id:ended-task-worktree-removed
  Scenario Outline: A clean published worktree of an ended task is removed
    Given task "t-old" that is <end> and recorded the worktree "repo/.claude/worktrees/t-old", unlocked, clean, with every commit on a remote
    When <event>
    Then the folder does not exist
    And its branch still exists

    Examples:
      | end       | event             |
      | done      | the daemon starts |
      | cancelled | a task ends       |

  Scenario: Commits the local default branch holds do not keep the folder of an ended task
    Given done task "t-old" that recorded the clean worktree "repo/.claude/worktrees/t-old" with commit "c1", merged into the local "main" of "repo" and on no remote
    When the daemon starts
    Then the folder does not exist
    And the local "main" of "repo" still holds "c1"

  @id:unrecorded-worktree-kept-and-listed
  Scenario Outline: A worktree no task recorded stays and is listed
    Given the worktree <path>, unlocked, clean, with every commit on a remote, that no task ever recorded
    When a task ends and then the daemon starts
    Then the folder is still on disk with every file it had
    And "alondra doctor" lists <path> as a worktree no task recorded

    Examples:
      | path                                             |
      | "repo/.claude/worktrees/release-0-3-102"         |
      | the folder "release-0-3-102" on the worktrees volume |

  @id:unsafe-worktree-kept
  Scenario Outline: A worktree of an ended task with anything to lose stays
    Given done task "t-old" that recorded the worktree "repo/.claude/worktrees/t-old", <state>
    When the daemon starts
    Then the folder is still on disk with every file it had

    Examples:
      | state                                  |
      | holding the modified file "src/a.rs"   |
      | holding the untracked file "notes.md"  |
      | holding a commit that no remote has    |
      | locked by another program              |

  @id:locked-by-another-lets-the-task-end
  Scenario Outline: A task ends although another program locked its worktree
    Given task "t-a" that recorded the worktree "repo/.claude/worktrees/t-a", <content>, which another program locked with the reason "release running"
    When <end>
    Then "t-a" is <state>
    And no card is raised for "t-a"
    And the folder is still on disk with every file it had, locked with "release running"
    And the record of that worktree in "t-a" ends as "left locked"

    Examples:
      | content                               | end                                                                         | state     |
      | clean, with every commit on a remote  | the user accepts the delivery of "t-a" and its pull request is merged       | done      |
      | clean, with every commit on a remote  | the user cancels "t-a"                                                      | cancelled |
      | clean, with every commit on a remote  | "t-a" ends by itself because its work is merged, while no agent runs for it | done      |
      | holding the untracked file "notes.md" | the user cancels "t-a"                                                      | cancelled |

  @id:still-locked-stays
  Scenario: A worktree still locked at the next start stays without a card
    Given done task "t-a" whose worktree record ended as "left locked" and whose folder another program still has locked
    When the daemon starts
    Then the folder is still on disk with every file it had
    And its record still ends as "left locked"
    And no card is raised for "t-a"

  @id:lock-gone-clean-removed
  Scenario Outline: A clean worktree is removed once the other program's lock is gone
    Given done task "t-a" whose worktree record ended as "left locked"
    And the other program has taken its lock off and the folder is clean, with every commit on a remote
    When <event>
    Then the folder does not exist and its branch still exists
    And its record ends as "removed"
    And no card is raised for "t-a"

    Examples:
      | event             |
      | the daemon starts |
      | task "t-b" ends   |

  @id:lock-gone-unsaved-asks
  Scenario Outline: A worktree with unsaved work goes to the card once the lock is gone
    Given done task "t-a" whose worktree record ended as "left locked" and <history>
    And the other program has taken its lock off and the folder holds the untracked file "notes.md"
    When the daemon starts
    Then the folder is still on disk with every file it had
    And the user gets one new card naming that worktree with "1 uncommitted file", which offers "Discard the work" and "Keep the worktrees"

    Examples:
      | history                                                                                                                         |
      | no earlier card asked about that worktree                                                                                       |
      | an earlier card about that worktree was answered "Discard the work" before the user reopened "t-a" and it worked there again |

  @id:discard-waits-for-the-lock
  Scenario: Discarding the work of a worktree another program locked waits for the lock
    Given done task "t-a" with an open unsaved work card about its worktree, which another program locked after the card was raised
    When the user answers "Discard the work"
    Then the folder is still on disk with every file it had
    And once the other program has taken its lock off and the daemon has started again, the folder does not exist and its record ends as "removed"

  @id:locked-and-handed-over
  Scenario: A locked worktree another open task works in is handed over
    Given task "t-a" and open task "t-b" that both recorded the worktree "repo/.claude/worktrees/t-a", which another program locked
    When "t-a" ends
    Then the record of that worktree in "t-a" ends as "handed over"
    And the folder is still on disk with every file it had

  @id:outside-worktrees-folder-untouched
  Scenario: A worktree outside the worktree folders is never removed
    Given a clean published worktree "repo/../scratch/fix" no task holds
    When the daemon starts
    Then the folder is still on disk

  @id:held-by-open-task-kept
  Scenario: A second worktree an open task records is kept
    Given open task "t-a" with a running agent that records the clean worktree "repo/.claude/worktrees/t-a-reopened"
    When the daemon starts
    Then the folder is still on disk
