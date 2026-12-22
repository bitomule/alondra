@spec:task-close.broken-worktree
@decision:a-broken-worktree-is-made-whole-in-place
Feature: A folder that is no longer a worktree is made whole before the task's next turn
  The folder of an open task can exist and not be a git worktree: a program that was still
  writing made it again after Alondra released it, or its ".git" file was lost. Alondra looks for
  that before an agent starts in the folder and makes it whole at the same path, with no question
  to the user. When git still has its record of the worktree, the ".git" file is written again and
  only tracked files that are missing come back, so uncommitted changes stay. When it does not,
  the worktree is made from the task's branch and every file found in the folder is kept: one the
  branch does not have goes back to its place, one equal to the branch's goes, and one that
  differs goes to "alondra-recovered/" in the worktree, where git lists it as untracked and the
  node decides. A folder that is not where Alondra keeps task worktrees is never touched.

  @id:released-folder-made-again-by-a-program @unit
  Scenario: A released folder another program made again comes back whole and resumes the same session
    Given open task "t1" with session "s1", whose worktree "repo/.claude/worktrees/t1" was released while idle on branch "worktree-t1" at commit "c2"
    And a program then wrote ".bazel-links/bazel-bin" in "repo/.claude/worktrees/t1"
    When the next input of "t1" is delivered
    Then the folder "repo/.claude/worktrees/t1" has branch "worktree-t1" checked out at "c2" before its agent starts
    And ".bazel-links/bazel-bin" is still in it
    And the agent resumes session "s1" in that folder
    And the user has no new card

  @id:open-record-starts-anew @unit
  Scenario: A broken folder Alondra never released is made whole and no card reaches the user
    Given open task "t1" with session "s1" and branch "worktree-t1" at commit "c2", whose worktree was not released
    And its folder "repo/.claude/worktrees/t1" holds only ".bazel-links/bazel-bin" and git has no record of it
    When a host launches for "t1"
    Then the folder has branch "worktree-t1" checked out at "c2" before the host starts
    And the host starts a session other than "s1" in that folder, as for a deleted folder
    And the user has no new card

  @id:found-files-are-kept @unit
  Scenario Outline: Every file found in a folder that git no longer knows is kept
    Given the folder "repo/.claude/worktrees/t1" of open task "t1" is not a worktree and git has no record of it
    And branch "worktree-t1" has "src/a.rs" with the text "committed"
    And the folder holds <found>
    When Alondra makes the worktree whole
    Then "src/a.rs" reads "committed"
    And <kept>

    Examples:
      | found                                | kept                                                                      |
      | "notes.md", which no commit has      | "notes.md" is at its place and git lists it as untracked                  |
      | "src/a.rs" with the text "edited"    | "alondra-recovered/src/a.rs" reads "edited" and git lists it as untracked |
      | "src/a.rs" with the text "committed" | git lists no changed and no untracked file                                |

  @id:lost-git-file @unit
  Scenario: A worktree that only lost its ".git" file keeps its uncommitted changes
    Given the worktree "repo/.claude/worktrees/t1" of open task "t1" with "src/a.rs" edited and not committed
    And its ".git" file and its tracked file "src/b.rs" were deleted, and git still has its record of the worktree
    When Alondra makes the worktree whole
    Then the folder has branch "worktree-t1" checked out at the commit it was on
    And "src/a.rs" holds the edit and "src/b.rs" is there again
    And the folder "alondra-recovered" does not exist

  @id:restart-mid-repair @unit
  Scenario Outline: A daemon that stops halfway goes on where it stopped
    Given the folder of open task "t1" was not a worktree, held "notes.md", and Alondra had set what it held aside
    And the daemon stopped <moment>
    When the next input of "t1" is delivered
    Then the folder has branch "worktree-t1" checked out and "notes.md" is at its place
    And nothing is left beside the folder

    Examples:
      | moment                                   |
      | before the worktree was made again       |
      | after it, before the files were put back |

  @id:other-folders-untouched @unit
  Scenario Outline: A folder that is not where Alondra keeps task worktrees is left as it is
    Given task "t1" works in <folder>
    When Alondra looks at the folder before a launch
    Then every file of it is as it was and nothing is written beside it

    Examples:
      | folder                            |
      | the main checkout of a repository |
      | a folder that is in no repository |

  @id:released-folder-full-disk-waits @unit
  Scenario: A released worktree that cannot be made again because the disk is full waits without a card
    Given open task "t1" whose worktree was released while idle and whose disk is full
    When the next input of "t1" is delivered
    Then "t1" waits for room on that disk and the user has no card about it
