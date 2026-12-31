@spec:task-close.idle-worktree-release
@decision:a-waiting-task-frees-its-published-worktree @bazel
Feature: A task with no node to work holds no worktree without work of its own
  A task's worktree is made when the task gets a node to work, never when it is created or while
  it waits in the queue for a free slot. An open task that comes to wait with no agent process
  running (for another task, the user, a free slot or a pause) loses its worktree folder, and
  keeps its branch, if the worktree holds no work of its own. Work of its own is an uncommitted
  or untracked file, or a commit that neither the default branch nor any branch of a remote has.
  Before the agent of the task starts again, Alondra makes the folder again at the same path on
  the branch it was on. A worktree with work of its own stays on disk untouched. So does one
  another program has locked, with its record as it was, and one where specs the user approved are
  still to be written. Commands a node
  handed to Alondra run in its worktree with no agent process: the folder stays while one of them
  runs and until the node was told how they ended, because their output is kept in it. It stays
  too while Alondra works on the task's pull request in it: from the moment an update of its branch
  is recorded until GitHub reports the updated head, also across a restart of the daemon, and while
  the tests that update left expired run. Each start of the daemon applies the same rule to every
  waiting task. The daemon's log names every worktree released, its task and why.

  @id:made-when-node-starts
  Scenario: A launch with no free slot makes no worktree until the task is admitted
    Given open task "t1" that never started and has no worktree
    And no slot is free
    When the orchestrator launches "t1"
    Then "t1" waits in the queue
    And the folder "repo/.claude/worktrees/t1" does not exist
    And "t1" records no worktree

  @id:made-when-node-starts-2
  Scenario: A launch with no free slot makes no worktree until the task is admitted (2)
    Given open task "t1" that never started and has no worktree
    And no slot is free
    And the orchestrator launches "t1"
    And "t1" waits in the queue
    And the folder "repo/.claude/worktrees/t1" does not exist
    And "t1" records no worktree
    When a slot frees and "t1" is admitted
    Then the folder "repo/.claude/worktrees/t1" exists with branch "worktree-t1" checked out at the tip of "origin/main"
    And the node of "t1" starts in that folder

  @id:failed-start-keeps-no-worktree
  Scenario Outline: A start that fails after its worktree was made leaves no worktree behind
    Given open task "t1" that never started and has no worktree
    When "t1" is admitted and <failure>
    Then the folder "repo/.claude/worktrees/t1" does not exist
    And the record of that worktree in "t1" reads "released while idle"
    And "t1" is still open and never started

    Examples:
      | failure                                  |
      | no Agent SDK host is available           |
      | the host of its node fails to start      |

  @id:clean-released-when-back-in-queue
  Scenario Outline: A worktree without work of its own is removed when the task stops to wait
    Given open task "t1" with its worktree "repo/.claude/worktrees/t1" on branch "worktree-t1" at the tip of "origin/main", with no uncommitted or untracked files
    When <stop>
    Then the folder "repo/.claude/worktrees/t1" does not exist
    And "git worktree list" of "repo" does not list it
    And branch "worktree-t1" still exists
    And the record of that worktree in "t1" reads "released while idle"
    And "t1" is still open in the same state

    Examples:
      | stop                                                        |
      | the user pauses "t1"                                        |
      | Alondra pauses "t1" for memory                              |
      | "t1" starts waiting for another task and its agent stops    |
      | the agent process of "t1", waiting for the user, is stopped |

  Scenario Outline: A started task that comes to wait for a free slot gives up its clean worktree while the daemon runs
    Given open task "t1" that started, with its worktree "repo/.claude/worktrees/t1" on branch "worktree-t1" holding no work of its own
    And no slot is free
    When <wait>
    Then the folder "repo/.claude/worktrees/t1" does not exist
    And branch "worktree-t1" still exists
    And the record of that worktree in "t1" reads "released while idle"

    Examples:
      | wait                                                                                     |
      | the node of "t1" is closed and "t1" goes back to the queue                               |
      | the host of "t1" has ended and what its node is told next waits for a slot               |

  @id:own-work-kept
  Scenario Outline: A worktree with work of its own stays as it is
    Given open task "t1" with its worktree "repo/.claude/worktrees/t1" holding <work>
    When the user pauses "t1"
    Then the folder "repo/.claude/worktrees/t1" exists with every file it had
    And the record of that worktree in "t1" is unchanged

    Examples:
      | work                                                                       |
      | the modified file "src/a.rs"                                               |
      | the untracked file "notes.md"                                              |
      | commit "c3" over "origin/main" that no remote has                          |
      | a detached HEAD with no uncommitted file                                   |
      | the ignored folder ".scratch/p1", a worktree with the untracked file "x"   |

  @id:published-commits-released
  Scenario: Commits a remote already has do not keep the folder
    Given open task "t1" with its worktree on branch "worktree-t1", clean, holding commit "c3" over "origin/main" pushed to "origin/worktree-t1"
    When the user pauses "t1"
    Then the folder "repo/.claude/worktrees/t1" does not exist
    And branch "worktree-t1" still points at "c3"

  @id:locked-by-another-kept
  Scenario Outline: A worktree another program locked stays while its task waits
    Given open task "t1" with its worktree "repo/.claude/worktrees/t1" holding no work of its own, which another program locked with the reason "release running"
    When <moment>
    Then the folder "repo/.claude/worktrees/t1" exists with every file it had, locked with "release running"
    And the record of that worktree in "t1" is unchanged
    And the user has no new card

    Examples:
      | moment                                                         |
      | the user pauses "t1"                                           |
      | "t1" starts waiting for another task and its agent stops       |
      | the daemon starts while "t1" waits with no agent process       |

  @id:lock-gone-released
  Scenario: A worktree kept for another program's lock is released at the next start once the lock is gone
    Given open task "t1" that waits with no agent process, whose worktree "repo/.claude/worktrees/t1", with no work of its own, stayed because another program had it locked
    And the other program has taken its lock off
    When the daemon starts
    Then the folder "repo/.claude/worktrees/t1" does not exist
    And the record of that worktree in "t1" reads "released while idle"

  @id:approved-specs-keep-folder
  Scenario: A worktree where approved specs are still to be written stays
    Given open task "t1" that waits with no agent process, with its worktree "repo/.claude/worktrees/t1" holding no work of its own
    And the user approved a change of its specs with "specs/billing/partial.feature", which is not written in that worktree yet
    When Alondra releases the worktrees of waiting tasks
    Then the folder "repo/.claude/worktrees/t1" exists
    And the record of that worktree in "t1" is unchanged

  @id:running-never-released
  Scenario: A worktree whose agent is running is never removed
    Given open task "t1" whose agent process is running in "repo/.claude/worktrees/t1" with no work of its own
    When the turn of that agent ends
    Then the folder "repo/.claude/worktrees/t1" exists

  @id:running-commands-keep-folder
  Scenario Outline: A worktree where a command of its node runs stays until the node was told its outcome
    Given open task "t1" with its worktree "repo/.claude/worktrees/t1" holding no work of its own
    And the node of "t1" handed Alondra the command "bazelisk test //app:tests", which <state>
    When <stop>
    Then the folder "repo/.claude/worktrees/t1" exists
    And the record of that worktree in "t1" is unchanged

    Examples:
      | state                                            | stop                                                   |
      | runs                                             | the turn of "t1" ends and its agent process is stopped |
      | runs                                             | the user pauses "t1"                                   |
      | ended, and the node was not told its outcome yet | the user pauses "t1"                                   |

  @id:released-once-commands-are-told
  Scenario: A worktree kept for a command is released the next time its task waits
    Given open task "t1" whose worktree, with no work of its own, stayed because a command of its node ran in it
    When the command ends, the node is told its outcome, and "t1" waits again with no agent process
    Then the folder "repo/.claude/worktrees/t1" does not exist
    And the record of that worktree in "t1" reads "released while idle"

  @id:branch-update-keeps-folder
  Scenario Outline: A worktree where Alondra is bringing a pull request up to date stays until it ends
    Given open task "t1" that waits with no agent process, whose worktree "repo/.claude/worktrees/t1" holds no work of its own
    And <work>
    When Alondra looks for the worktrees of waiting tasks to release
    Then the folder "repo/.claude/worktrees/t1" exists
    And once <end> and Alondra looks again, the folder does not exist

    Examples:
      | work                                                                                                      | end                             |
      | Alondra is building the update of the pull request of "t1" in that worktree                               | the update ended                |
      | Alondra pushed the update of the pull request of "t1" and GitHub still reports the head before it         | GitHub reports the updated head |
      | the daemon started again after it stopped between recording the update of the pull request and settling it | the update ended                |
      | Alondra runs in that worktree the tests that the update of the pull request left expired                  | those tests ended               |

  @id:release-is-logged
  Scenario: The log names each worktree released, its task and why
    Given open task "t1" that waits with no agent process, whose worktree "repo/.claude/worktrees/t1" on branch "worktree-t1" holds no work of its own
    When Alondra releases that worktree
    Then the daemon's log has one line with the path of the worktree, "of t1", "it waits with no agent or command running and holds no work of its own", "worktree-t1" and the space it freed

  @id:deletion-cut-short
  Scenario Outline: A deletion that could not finish neither keeps the task's record open nor stops a later one
    Given open task "t1" that waits with no agent process and no work of its own in "repo/.claude/worktrees/t1"
    And <obstacle>
    When Alondra releases that worktree
    Then the folder "repo/.claude/worktrees/t1" does not exist
    And "git worktree list" of "repo" does not list it
    And the record of that worktree in "t1" reads "released while idle"

    Examples:
      | obstacle                                                                 |
      | an earlier deletion left files in "repo/.claude/worktrees/.t1.removing"  |
      | one file of the worktree cannot be deleted once the folder was set aside |

  @id:relaunch-recreates-and-resumes
  Scenario: The task's next turn recreates the folder and resumes the same session
    Given open task "t1" with session "s1" paused by the user, whose worktree "repo/.claude/worktrees/t1" was released while idle with branch "worktree-t1" at commit "c2"
    When the user resumes "t1"
    Then the folder "repo/.claude/worktrees/t1" exists with branch "worktree-t1" checked out at "c2" before its agent starts
    And the agent resumes session "s1" in that folder
    And the task records no new session
    And the user has no new card

  @id:released-folder-of-a-closing-task-comes-back
  Scenario: What a closing task is told after its folder was released resumes its session
    Given open task "t1" with session "s1", whose worktree "repo/.claude/worktrees/t1" was released while idle on branch "worktree-t1" at commit "c2"
    And the delivery of "t1" was accepted and Alondra asked its node to finish what remains
    When Alondra tells "t1" what the node still owes
    Then the folder "repo/.claude/worktrees/t1" exists with branch "worktree-t1" checked out at "c2" before its agent starts
    And the agent resumes session "s1" in that folder
    And "t1" is never left with no host and nothing waiting for a slot
    And the user has no new card

  @id:recreated-on-the-branch-it-had
  Scenario: A worktree released on another branch comes back on that branch
    Given open task "t1" whose worktree "repo/.claude/worktrees/t1" was released while idle on branch "port-x" at commit "c5"
    When the user resumes "t1"
    Then the folder "repo/.claude/worktrees/t1" exists with branch "port-x" checked out at "c5"

  @id:vanished-folder-recreated
  Scenario: A folder deleted outside Alondra is made again before the next turn
    Given open task "t1" whose locked worktree "repo/.claude/worktrees/t1" on branch "worktree-t1" was deleted from disk outside Alondra
    When the next input of "t1" is delivered
    Then the folder "repo/.claude/worktrees/t1" exists with branch "worktree-t1" checked out before its agent starts

  @id:end-after-idle-release
  Scenario: A task that ends while its worktree is released ends without a worktree to remove
    Given open task "t1" whose worktree was released while idle
    When "t1" is cancelled
    Then "t1" ends with no card about worktrees
    And the record of that worktree in "t1" ends as "removed"

  @id:never-started-released-at-start
  Scenario: The daemon's start removes the clean worktrees of waiting tasks, once
    Given open task "t1" that never started, with a worktree of 950 MB with no work of its own
    And open task "t2" that never started, with a worktree holding the untracked file "notes.md"
    And open task "t3" that started and waits for another task with no agent process, with a worktree of 950 MB with no work of its own
    When the daemon starts
    Then the folders of "t1" and "t3" do not exist and their records read "released while idle"
    And the folder of "t2" exists with every file it had
    And the daemon's log has the line "released the worktrees of 2 waiting tasks: 1.9 GB freed"

  @id:never-started-released-at-start-2
  Scenario: The daemon's start removes the clean worktrees of waiting tasks, once (2)
    Given open task "t1" that never started, with a worktree of 950 MB with no work of its own
    And open task "t2" that never started, with a worktree holding the untracked file "notes.md"
    And open task "t3" that started and waits for another task with no agent process, with a worktree of 950 MB with no work of its own
    And the daemon starts
    And the folders of "t1" and "t3" do not exist and their records read "released while idle"
    And the folder of "t2" exists with every file it had
    And the daemon's log has the line "released the worktrees of 2 waiting tasks: 1.9 GB freed"
    When the daemon starts again
    Then no folder is removed
    And the daemon's log has no new line about waiting tasks

  @id:launching-task-kept-at-start
  Scenario: The start never removes the worktree of a task being launched
    Given open task "t1" that never started, with a worktree with no work of its own
    And the launch of "t1" is under way
    When the daemon's start removes the worktrees of waiting tasks
    Then the folder of "t1" exists
    And the node of "t1" starts in it
