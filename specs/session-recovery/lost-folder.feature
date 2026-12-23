@spec:session-recovery.lost-folder
@decision:a-host-never-ends-silent
Feature: A task whose folder is lost gets one back and goes on, and cancelling is never the only way out
  A task's folder may be deleted from outside Alondra. Alondra recreates it where it was from the
  task's branch, whichever task made it: a continuation that inherited the folder of the task it
  continues gets it back too. When git cannot recreate it there, the task gets a new folder on
  the worktrees volume from its branch, or from the default branch when its pull request is
  merged and its branch is gone, records it and goes on in a new session. A folder that comes
  back before the next launch is used. A message to a task whose folder is lost reaches its next
  host. No card reaches the user.

  @id:inherited-folder-recreated @unit
  Scenario: The folder a continuation inherited is recreated where it was
    Given task "t-heir" that continues task "t-old" and inherited its folder "repo/.claude/worktrees/t-old" on branch "worktree-t-old"
    And that folder was deleted
    When a host would launch for "t-heir"
    Then "repo/.claude/worktrees/t-old" is recreated from "worktree-t-old"
    And "t-heir" goes on there in a new session with the handover and the user has no card

  @id:new-folder-on-the-volume @unit
  Scenario: A folder git cannot recreate where it was is replaced by a new one on the worktrees volume
    Given task "t1" whose folder "repo/.claude/worktrees/t1" was deleted and whose branch "worktree-t1" holds its work
    And git refuses to add a worktree at "repo/.claude/worktrees/t1"
    When a host would launch for "t1"
    Then a new folder for "t1" is made under the worktrees volume from "worktree-t1"
    And "t1" records the new folder and goes on there in a new session with the handover
    And the user has no card about "t1"

  @id:merged-starts-from-default-branch @unit
  Scenario: A lost folder whose pull request is merged and whose branch is gone comes back from the default branch
    Given task "t1" whose pull request #7 is merged, whose branch was deleted everywhere and whose folder was deleted
    When a host would launch for "t1"
    Then a folder for "t1" is made from the default branch "main"
    And the handover of its new session says pull request #7 is merged

  @id:folder-back-is-used @unit
  Scenario: A folder that comes back before the next launch is used
    Given task "t1" whose folder was deleted and later made again at the same path on its branch
    When a host would launch for "t1"
    Then the host starts in that folder and no other folder is made

  @id:message-reaches-the-next-host @unit
  Scenario: A message to a task whose folder is lost reaches its next host
    Given task "t1" whose folder was deleted
    When the user tells "t1" "Termina la fase 3"
    Then the message is accepted
    And the first input of the next host of "t1" holds "Termina la fase 3"
