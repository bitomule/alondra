@spec:worktree-volume.existing-worktrees
@decision:a-worktree-moves-while-no-agent-has-it
Feature: The worktrees open tasks already had outside the configured folder move into it
  When a worktree folder is configured, every worktree of an open task that Alondra keeps
  elsewhere, inside the repository or in an earlier configured folder, moves into it: the task's
  own and those of its subagents. A worktree moves only while no agent process has the task. When
  the turn of a task ends, Alondra closes its resting agent process and moves the worktree, and
  the task's next message resumes the same conversation in the new folder. A move copies
  everything, checks the copy, points git and the task at it, and only then deletes the original,
  with no link left behind. A move that fails leaves the original as it was and is tried again when
  something in the task changes, never on a timer. A folder of the user's is never moved.

  @id:moves-when-the-turn-ends @unit
  Scenario: The worktree of a task at work moves once its turn ends
    Given a configured worktree folder and open task "t1" at work in "repo/.claude/worktrees/t1"
    When Alondra looks for worktrees to move
    Then the worktree of "t1" stays in "repo/.claude/worktrees/t1" while the turn runs
    And once the turn ends its agent process closes and the worktree is at "repo/t1" of the configured folder
    And "repo/.claude/worktrees/t1" does not exist, not even as a link

  @id:conversation-goes-on-there @unit
  Scenario: The next message resumes the same conversation in the new folder
    Given open task "t1" with session "s1" whose worktree moved to the configured folder
    When the task gets its next message
    Then its agent resumes session "s1" in the new folder
    And the first message it reads there names the old folder and the new one
    And the messages after it do not repeat that
    And the user has no new card

  @id:message-during-the-move-waits @unit
  Scenario: A message that arrives while the worktree moves waits for the move to end
    Given open task "t1" whose worktree is being copied to the configured folder
    When a message for "t1" arrives
    Then no agent process of "t1" starts before the move ends
    And the message reaches its agent in the new folder

  @id:conversation-files-follow @unit
  Scenario Outline: Claude Code's files of the conversation follow the worktree
    Given session "s1" of task "t1", written from "repo/.claude/worktrees/t1", with its transcript and the files of its subagents
    When the worktree moves to a folder whose path has <length>
    Then the transcript and the files of the subagents are in the project folder Claude Code names after the new path
    And they are no longer in the one of the old path
    And the files of other sessions stay where they were

    Examples:
      | length                      |
      | 200 characters or fewer     |
      | more than 200 characters    |

  @id:trust-follows @unit
  Scenario: Claude Code's trust in the old folder is given to the new one
    Given Claude Code trusts "repo/.claude/worktrees/t1" and not its repository
    When the worktree of "t1" moves to the configured folder
    Then Claude Code trusts the new folder

  @id:everything-arrives @unit
  Scenario: Unsaved work and ignored files arrive as they were
    Given a worktree with a staged change, a change not staged, a deleted file, an untracked file, an ignored folder, a link, an executable file, a read-only folder and a commit no remote has
    When it moves to the configured folder
    Then the new folder holds the same files with the same content, permissions and modification times
    And "git status", the branch and the commit checked out are the same as before
    And "git worktree list" names the new folder and not the old one
    And the worktree is still locked for its open task

  @id:failed-copy-keeps-the-original @unit
  Scenario Outline: A move that fails leaves the original intact
    Given a worktree with changes not committed
    When its move to the configured folder fails because <failure>
    Then the original holds every file it had and "git status" in it is the same as before
    And the task still names the original
    And nothing of the copy is left in the configured folder

    Examples:
      | failure                                         |
      | a file cannot be copied halfway through         |
      | a file of the original changes during the copy  |
      | the task's new path cannot be recorded          |

  @id:tried-again-on-the-next-change @unit
  Scenario: A failed move is tried again when its task changes
    Given open task "t1" whose worktree could not be moved
    When Alondra looks again and nothing of "t1" changed
    Then no copy starts
    When "t1" changes
    Then its worktree moves

  @id:restart-in-the-middle @unit
  Scenario Outline: A daemon that stops halfway loses nothing
    Given the daemon stopped <moment> of the move of the worktree of "t1"
    When the daemon starts again and looks for worktrees to move
    Then the worktree of "t1" is in the configured folder with every file it had
    And the old folder does not exist

    Examples:
      | moment                                                  |
      | during the copy                                         |
      | after pointing git at the copy, before recording it     |
      | after recording the new path, before deleting the original |

  @id:subagent-worktrees-move @unit
  Scenario: The worktrees of a task's subagents move with it
    Given open task "t1" with its worktree and a subagent's worktree "repo/.claude/worktrees/agent-a1" outside the configured folder
    When Alondra moves the worktrees of "t1"
    Then the subagent's worktree is at "repo/t1--agent-a1" of the configured folder and is still recorded as a subagent's
    And a subagent's worktree whose folder is already gone is recorded as removed

  @id:room-is-checked-first @unit
  Scenario: A worktree that does not fit is not copied
    Given a worktree of 3 GB and a configured folder on a volume that would be low on space after taking them
    When Alondra looks for worktrees to move
    Then nothing is copied and the original stays

  @id:one-at-a-time @unit
  Scenario: Worktrees move one at a time
    Given three open tasks with no agent process whose worktrees are outside the configured folder
    When Alondra looks for worktrees to move
    Then the copy of each starts only after the one before it ended
    And the three worktrees are in the configured folder

  @id:released-worktree-comes-back-inside @unit
  Scenario: A worktree released while its task waits comes back in the configured folder
    Given open task "t1" whose worktree "repo/.claude/worktrees/t1" was released while idle on branch "worktree-t1"
    When Alondra looks for worktrees to move
    Then nothing is copied and "t1" names "repo/t1" of the configured folder
    And before its next message its worktree is made there on branch "worktree-t1" and the same session resumes

  @id:left-where-it-is @unit
  Scenario Outline: What is not Alondra's to move, or cannot move now, stays
    Given a configured worktree folder and open task "t1" whose worktree is <worktree>
    When Alondra looks for worktrees to move
    Then the worktree stays where it is

    Examples:
      | worktree                                                             |
      | a linked worktree the user made in a folder of their own             |
      | outside the folder, with a command its agent handed to Alondra running in it |
      | outside the folder, and also the worktree of another open task       |
      | already in the configured folder                                     |

  @id:nothing-moves-without-a-folder @unit
  Scenario: Without a configured folder nothing moves
    Given no worktree folder is configured
    When Alondra looks for worktrees to move
    Then the worktree of every open task stays in ".claude/worktrees" of its repository
