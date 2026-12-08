@spec:session-recovery.lost-conversation
@decision:a-session-resumes-only-on-proof-of-its-conversation
Feature: A task whose saved conversation is gone goes on in a new session
  A node's session is resumed only when its provider proves that the saved conversation is still
  there. When the provider answers that it is gone, no host is started to resume it: the task goes
  on at once in a new session of the same provider, account and model, in the same worktree, on
  the same branch and with the same pull requests. The new session starts from what Alondra
  writes: the request and the mission, the approved plan and the task's record in files of the
  task's folder, the last message of the node, the worktree, branch and pull requests, and the
  instruction to look at the uncommitted work before anything else. Then it gets the input the
  task was going on with. Nothing in the worktree is touched. The user sees no card and gets no
  notification for it.
  If the provider cannot tell, the session is resumed as before, and a host that fails while
  the conversation is there is replaced as before, ending on the card that says Alondra could not
  resume its session. A new session that does not start is tried once more after a wait; only
  when that one does not start either does the task wait for the user on that card, and trying
  again from it starts another new session, never the lost one.
  Out of scope: the orchestrator's own session, a task whose session never started, and a change
  of account or model, which keep their own paths.

  @id:lost-starts-new-session
  Scenario Outline: A conversation its provider says is gone goes on in a new session
    Given task "t-a" on <provider> whose node worked in its worktree on branch "worktree-t-a" with the open pull request "example/repo#7"
    And <gone>
    And the task goes on with the input "Run the failing test again"
    When Alondra takes the task over
    Then no request to resume the session reaches <provider>
    And a new session of <provider> with the same account and model starts in the same worktree on branch "worktree-t-a"
    And its first input names the files "files/tasks/t-a/task-records.md" and "files/tasks/t-a/approved-plan.md" in Alondra's home, the branch "worktree-t-a" and "https://github.com/example/repo/pull/7"
    And its first input tells it to look at the uncommitted work of the worktree before anything else
    And the input "Run the failing test again" reaches the new session once
    And no card is raised for "t-a" and no notification is sent

    Examples:
      | provider    | gone                                                                   |
      | Claude      | Claude Code's saved transcript of the session is gone from its profile |
      | Codex       | Codex answers that it holds no saved rollout of the session's thread   |
      | Antigravity | agy, asked for the sessions it keeps, does not list the session        |

  @id:antigravity-without-listing
  Scenario: An agy that cannot list its sessions refuses the resume and the task goes on in a new session
    Given task "t-a" on Antigravity whose agy offers no listing of its sessions
    And agy refuses to resume the session because it does not know it
    When Alondra takes the task over with the input "Run the failing test again"
    Then a new agy session starts in the same worktree from the same first input as a lost conversation's
    And the input "Run the failing test again" reaches the new session once
    And no card is raised for "t-a"

  @id:no-host-resumes-a-lost-conversation
  Scenario: A lost conversation starts no host that resumes it
    Given task "t-a" on Claude whose saved transcript is gone
    When Alondra takes the task over after a restart
    Then the number of hosts started to resume the session of "t-a" is 0
    And the number of new sessions started for "t-a" is 1

  @id:refused-input-reaches-new-session
  Scenario: The input the old host refused is what the new session goes on with
    Given task "t-a" on Claude whose host refused the user's answer "Use cents, not floats" before offering it
    And Claude Code's saved transcript of the session is gone
    When Alondra takes the task over
    Then the new session gets "Use cents, not floats" exactly once
    And the old session gets no input

  @id:worktree-kept
  Scenario: The worktree is kept as it was
    Given task "t-a" on Claude whose worktree holds the uncommitted file "notes.txt" with "draft" and the commit "a1b2c3d" not pushed on branch "worktree-t-a"
    And Claude Code's saved transcript of the session is gone
    When the task goes on in a new session
    Then the new session runs in the same worktree path
    And "notes.txt" still holds "draft"
    And the head of branch "worktree-t-a" is still "a1b2c3d"

  @id:staged-task-keeps-role
  Scenario: A task in stages keeps the role it was in
    Given task in stages "t-a" whose implementer is working and whose saved conversation is gone
    When the task goes on in a new session
    Then the new session runs as the implementer of "t-a"
    And no author or validator starts for "t-a"

  @id:present-conversation-retries-as-before
  Scenario: A host that fails while the conversation is there is replaced as before
    Given task "t-a" titled "Fix the flaky tests" on Claude whose saved transcript is there
    And every new host of "t-a" ends before its session opens
    When Alondra takes the task over
    Then 4 hosts in a row try to resume the same session
    And then "t-a" waits for the user on the card titled "“Fix the flaky tests” stopped: Alondra could not resume its session"
    And no new session is started for "t-a"

  @id:unknown-resumes-as-before
  Scenario: A provider that cannot tell leaves the session to resume as before
    Given task "t-a" on Codex whose thread Alondra cannot ask Codex about because Codex does not answer
    When Alondra takes the task over
    Then a host resumes the same thread of "t-a"
    And no new session is started for "t-a"

  @id:second-start-after-a-wait
  Scenario: A new session that does not start is tried once more after a wait
    Given task "t-a" on Claude whose saved transcript is gone
    And the first new session of "t-a" does not start and the second one does
    When Alondra handles both
    Then the second new session started no sooner than 10 seconds after the first failed
    And no card is raised for "t-a"

  @id:card-after-two-failed-starts
  Scenario: Two new sessions that do not start leave the task on one card
    Given task "t-a" titled "Fix the flaky tests" on Claude whose saved transcript is gone
    And neither of two new sessions of "t-a" starts, the last because "its new host could not start"
    When Alondra handles the second failure
    Then "t-a" waits for the user on one card titled "“Fix the flaky tests” stopped: Alondra could not resume its session"
    And its body says "Its saved conversation was gone and two new sessions did not start: its new host could not start"
    And in Spanish its body says "Su conversación guardada ya no existía y dos sesiones nuevas no arrancaron: its new host could not start"
    And no third new session starts for "t-a" while the card is open

  @id:try-again-starts-new-session
  Scenario: Trying again from the card starts a new session, never the lost one
    Given task "t-a" waiting for the user on the card that says Alondra could not resume its session
    And its saved conversation is gone
    When the user presses "Try again" on that card
    Then a new session of "t-a" starts from the same first input as a lost conversation's
    And no request to resume the lost session is made
    And the card is closed once the new session takes its input

  @id:stored-card-try-again
  Scenario: A card an earlier version left open starts a new session when tried again
    Given the state stored by the version before this one holds task "t-a" waiting on its card that says Alondra could not resume its session
    And the input "Run the failing test again" still waits for "t-a"
    And Claude Code's saved transcript of the session of "t-a" is gone
    When Alondra reads that state and the user presses "Try again" on that card
    Then a new session of "t-a" starts and gets "Run the failing test again" once
    And no host resumes the lost session

  @id:restart-midway-one-session
  Scenario: A restart while the new session is being started leaves exactly one
    Given task "t-a" on Claude whose saved transcript is gone and whose new session Alondra decided to start
    When the daemon restarts before the new session took its first input
    Then after the restart exactly 1 new session of "t-a" runs
    And the input the task goes on with reaches it once

  @id:two-takeovers-one-session
  Scenario: Two takeovers at once start one new session
    Given task "t-a" on Claude whose saved transcript is gone
    When the replacement of its ended host and the gate's takeover of "t-a" come at the same time
    Then exactly 1 new session of "t-a" starts
    And the input the task goes on with reaches it once

  @id:lost-again-later
  Scenario: A new session that worked and later loses its conversation goes on in another
    Given task "t-a" whose new session took its first input and worked
    And later the saved conversation of that new session is gone too
    When Alondra takes the task over again
    Then another new session of "t-a" starts with no card
