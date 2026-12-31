@spec:usage-hold.move-to-another-account
@decision:a-usage-hold-moves-when-waiting-loses-the-cache @bazel
Feature: A held task goes on in the same conversation on another account when waiting would lose its cache
  A task that its account's usage limit holds, or that the user resumed while its account is out
  of usage, goes on by itself on another account of the same provider that has room, without the
  user moving it, when the user turned on "Move a node when its account runs out" in Settings.
  That option is off unless the user turns it on; while it is off the task waits on its own
  account, and moving a task by hand does not depend on it. It resumes the same native
  conversation there: the execution on its account stops and one on the other account resumes
  that session, with no summary and no new conversation. It moves only when its prompt cache
  would be gone by the time its account's limit resets, so the move loses nothing that waiting
  would keep: the cache expires one cache lifetime after the conversation's last request. A cache
  that already expired, an unknown last request and an unknown reset time count as gone. If the
  cache would outlive the wait, the task waits on its own account. The user's pinned account or
  model and the distribution between accounts decide where it may go; a task whose conversation
  cannot be resumed on another account waits.
  In every scenario the option is on, the Claude accounts read the same conversations and Claude's
  adapter resumes a session under another of its accounts, unless the scenario says otherwise, and
  a cache lasts one hour after the last request.

  @id:moves-when-the-cache-expires-before-the-reset
  Scenario: A cache that expires long before the reset lets the task go on on the other account
    Given a task on the Claude account "Personal" whose conversation's last request was at 09:58
    And Claude refused it at 10:00 for the weekly limit of "Personal", which resets in 3 days
    And a second Claude account "Work" whose usage reading measured at 10:00 shows 10 % used
    When the refusal is recorded
    Then exactly one host starts for the task, at 10:00, on "Work"
    And that host resumes the native session the task ran on "Personal", with no summary of the task in its first input
    And no host runs the task on "Personal"
    And the task's account reads "Work"
    And no card about the task is open for the user

  @id:waits-when-the-cache-outlives-the-wait
  Scenario: A cache that would still be alive at the reset keeps the task on its account
    Given a task on the Claude account "Personal" whose conversation's last request was at 09:59
    And Claude refused it at 10:00 for the 5-hour limit of "Personal", which resets at 10:30
    And a second Claude account "Work" whose usage reading measured at 10:00 shows 10 % used
    When the clock reaches 10:29
    Then no host has started for the task since 10:00
    And the task still waits on the usage limit of "Personal"
    And when the clock reaches 10:30 exactly one host starts for the task, on "Personal"

  @id:expired-cache-moves-even-before-a-near-reset
  Scenario: A cache that already expired lets the task move even when the reset is near
    Given a task on the Claude account "Personal" whose conversation's last request was at 08:00
    And Claude refused it at 10:00 for the 5-hour limit of "Personal", which resets at 10:30
    And a second Claude account "Work" whose usage reading measured at 10:00 shows 10 % used
    When the refusal is recorded
    Then exactly one host starts for the task, at 10:00, on "Work", resuming the same native session

  @id:unknown-reset-moves
  Scenario: A limit with no reset time lets the task move
    Given a task on the Claude account "Personal" whose conversation's last request was at 09:59
    And Claude refused it at 10:00 for the usage limit of "Personal" with no reset time
    And a second Claude account "Work" whose usage reading measured at 10:00 shows 10 % used
    When the refusal is recorded
    Then exactly one host starts for the task, at 10:00, on "Work", resuming the same native session

  @id:unknown-last-request-moves
  Scenario: A conversation whose last request is unknown lets the task move even when the reset is near
    Given a task on the Claude account "Personal" whose conversation's last request is unknown
    And Claude refused it at 10:00 for the 5-hour limit of "Personal", which resets at 10:30
    And a second Claude account "Work" whose usage reading measured at 10:00 shows 10 % used
    When the refusal is recorded
    Then exactly one host starts for the task, at 10:00, on "Work", resuming the same native session

  @id:resumed-task-moves
  Scenario: A task the user resumes while its account is out of usage goes on on the other account
    Given a paused task on the Claude account "Personal" whose conversation's last request was 2 days ago
    And a usage reading of "Personal" measured at 10:00 shows its weekly limit 100 % used, resetting in 3 days
    And a second Claude account "Work" whose usage reading measured at 10:00 shows 10 % used
    When the user resumes the task at 10:05
    Then exactly one host starts for the task, at 10:05, on "Work", resuming the same native session
    And the task never reads "Límite de Claude (Personal)" after 10:05

  @id:room-later-moves-on-the-reading
  Scenario: With no other account with room the task waits until a reading shows one
    Given a task on the Claude account "Personal" whose conversation's last request was at 09:58
    And Claude refused it at 10:00 for the weekly limit of "Personal", which resets in 3 days
    And a second Claude account "Work" whose usage reading measured at 10:00 shows 100 % used
    When a usage reading of "Work" measured at 13:00 shows 15 % used
    Then no host starts for the task between 10:00 and 13:00
    And exactly one host starts for the task, at 13:00, on "Work", resuming the same native session

  @id:distribution-chooses-the-account
  Scenario: Among several accounts with room the distribution between accounts chooses
    Given the default distribution between accounts
    And a task on the Claude account "Personal" that Claude refused at 10:00 for its weekly limit, which resets in 3 days, with its last request at 09:58
    And the Claude accounts "Work" at 70 % used and "Spare" at 20 % used, both measured at 10:00 and with the same reset times
    When the refusal is recorded
    Then exactly one host starts for the task, on "Spare"

  @id:pinned-account-waits
  Scenario: A task whose account the user pinned waits on that account
    Given a task the user pinned to the Claude account "Personal", whose conversation's last request was at 09:58
    And Claude refused it at 10:00 for the weekly limit of "Personal", which resets in 3 days
    And a second Claude account "Work" whose usage reading measured at 10:00 shows 10 % used
    When 6 hours pass
    Then no host starts for the task in those 6 hours
    And the task still waits on the usage limit of "Personal"

  @id:pinned-model-not-offered-waits
  Scenario: A task whose pinned model the other account does not offer waits
    Given a task on the Claude account "Personal" with the model "opus" pinned by the user, whose conversation's last request was at 09:58
    And Claude refused it at 10:00 for the weekly limit of "Personal", which resets in 3 days
    And a second Claude account "Work" with room that does not offer "opus"
    When 6 hours pass
    Then no host starts for the task in those 6 hours
    And the task still waits on the usage limit of "Personal"

  @id:separate-conversations-wait
  Scenario: Accounts that do not read the same conversations leave the task waiting
    Given a task on the Claude account "Personal" whose conversation's last request was at 09:58
    And Claude refused it at 10:00 for the weekly limit of "Personal", which resets in 3 days
    And a second Claude account "Work" with room whose folder does not read the conversations of "Personal"
    When 6 hours pass
    Then no host starts for the task in those 6 hours
    And no new conversation is started for it from a summary

  @id:restart-in-the-middle-starts-once
  Scenario: A daemon that stops in the middle of the move starts the task once on the other account
    Given a held task whose move to the Claude account "Work" stopped its host on "Personal"
    When the daemon restarts before a host started on "Work"
    Then exactly one host starts for the task after the restart, on "Work", resuming the same native session
    And no host starts for it on "Personal"

  @id:moving-off-waits
  Scenario: With the option to move a node off the held task waits on its own account
    Given the user has not turned on "Move a node when its account runs out"
    And a task on the Claude account "Personal" whose conversation's last request was at 09:58
    And Claude refused it at 10:00 for the weekly limit of "Personal", which resets in 3 days
    And a second Claude account "Work" whose usage reading measured at 10:00 shows 10 % used
    When 6 hours pass
    Then no host starts for the task in those 6 hours
    And the task still waits on the usage limit of "Personal"

  @id:moving-off-resumed-waits
  Scenario: With the option to move a node off a task the user resumes while its account is out of usage waits
    Given the user has not turned on "Move a node when its account runs out"
    And a paused task on the Claude account "Personal" whose conversation's last request was 2 days ago
    And a usage reading of "Personal" measured at 10:00 shows its weekly limit 100 % used, resetting in 3 days
    And a second Claude account "Work" whose usage reading measured at 10:00 shows 10 % used
    When the user resumes the task at 10:05
    Then no host starts for the task on "Work"
    And the task waits on the usage limit of "Personal"

  @id:moving-off-by-hand-moves
  Scenario: With the option to move a node off the user can still move a held task by hand
    Given the user has not turned on "Move a node when its account runs out"
    And a task on the Claude account "Personal" that Claude refused at 10:00 for its weekly limit, which resets in 3 days
    And a second Claude account "Work" whose usage reading measured at 10:00 shows 10 % used
    When the user moves the task to "Work" at 10:05
    Then exactly one host starts for the task, on "Work", and none on "Personal"
    And the task's account reads "Work"
