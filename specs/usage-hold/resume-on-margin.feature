@spec:usage-hold.resume-on-margin
@decision:a-usage-hold-moves-when-waiting-loses-the-cache @bazel
Feature: A task held by its account's usage limit goes on when that account's meter shows room
  A task that runs through the Agent SDK on any provider with a usage meter (Claude, Codex,
  Antigravity) and that its provider refuses because its account reached a usage limit waits on
  that account. It goes on only on an event: the reset time the provider gave passes, a usage
  reading of that same account measured after the refusal shows room, or the user presses Try
  now on its card. No clock sends it back while the limit stands, so no host starts just to be
  refused again. Of the tasks one account holds, the oldest goes on first; the rest follow once
  the provider answers it. Room on an account of another provider does not move a held task. Room
  on another account of the same provider moves it only as `usage-hold.move-to-another-account`
  says: in the same conversation, and only when waiting would lose its prompt cache anyway.

  @id:no-host-while-limit-stands
  Scenario: While the limit stands no host starts for the held task
    Given a task on the Claude account "Personal" that Claude refused at 10:00 for its usage limit with no reset time
    When 6 hours pass and every usage reading of "Personal" in them shows 100 % used
    Then no host starts for that task in those 6 hours
    And the task still waits on the usage limit of "Personal"

  @id:no-host-while-limit-stands-on-another-provider
  Scenario: While a Codex limit stands no host starts for the held task
    Given a task on the Codex account "Personal" that Codex refused at 10:00 for its usage limit with no reset time
    When 6 hours pass and every usage reading of that Codex account in them shows 100 % used
    Then no host starts for that task in those 6 hours
    And the task still waits on the usage limit of that Codex account

  @id:reading-with-room-resumes
  Scenario: A reading with room after the refusal sends the task on
    Given a task on the Claude account "Personal" that Claude refused at 10:00 for its usage limit with no reset time
    When a usage reading of "Personal" measured at 10:40 shows 20 % used
    Then exactly one host starts for that task, at 10:40

  @id:codex-reading-with-room-resumes
  Scenario: A Codex reading with room after the refusal sends the Codex task on
    Given a task on the Codex account "Personal" that Codex refused at 10:00 for its usage limit with no reset time
    When a usage reading of that Codex account measured at 10:40 shows 20 % used
    Then exactly one host starts for that task, at 10:40

  @id:antigravity-reading-with-room-resumes
  Scenario: An Antigravity reading with a group of models with room sends the Antigravity task on
    Given a task on the Antigravity account "Personal" that Antigravity refused at 10:00 for its usage limit with no reset time
    When a usage reading of that Antigravity account measured at 10:40 shows a group of models with room
    Then exactly one host starts for that task, at 10:40

  @id:older-reading-ignored
  Scenario: A reading measured before the refusal does not send the task on
    Given a task on the Claude account "Personal" that Claude refused at 10:00 for its usage limit with no reset time
    When a usage reading of "Personal" measured at 09:55 that shows 20 % used is recorded at 10:05
    Then no host starts for that task
    And the task still waits on the usage limit of "Personal"

  @id:refused-again-waits-for-newer-reading
  Scenario: A task the provider refuses again waits for a reading newer than that refusal
    Given a task on the Codex account "Personal" that went on at 10:40 after a reading with room
    And Codex refused it again at 10:41 for its usage limit with no reset time
    When the usage readings of that Codex account recorded until 12:44 were all measured before 10:41 or show 100 % used
    And a usage reading of that Codex account measured at 12:45 shows 10 % used
    Then no host starts for that task between 10:41 and 12:45
    And exactly one host starts for that task at 12:45

  @id:known-reset-resumes-once
  Scenario: A reset time the provider gave sends the task on once
    Given a task on the Claude account "Personal" that Claude refused at 10:00 for its usage limit with reset time 12:00
    When the clock reaches 12:00
    Then exactly one host starts for that task, at 12:00
    And when Claude refuses it again at 12:01 with no reset time, no other host starts for it until a reading of "Personal" measured after 12:01 shows room

  @id:other-provider-room-keeps-hold
  Scenario: Room on an account of another provider leaves the held task waiting
    Given a task on the Claude account "Personal" that Claude refused at 10:00 for its usage limit with no reset time
    And a Codex account "Personal"
    When a usage reading of that Codex account measured at 10:30 shows 10 % used
    Then no host starts for that task
    And the task still waits on the usage limit of the Claude account "Personal"

  @id:oldest-goes-first
  Scenario: Of the tasks one account holds the oldest goes on first and the rest follow its answer
    Given the tasks "t1", "t2" and "t3" on the Claude account "Personal", refused for its usage limit in that order with no reset time
    When a usage reading of "Personal" measured after the three refusals shows 20 % used
    Then exactly one host starts, for "t1"
    And when Claude answers "t1", one host starts for "t2" and one for "t3"

  @id:oldest-refused-keeps-the-rest
  Scenario: When the first task is refused again the rest keep waiting without a host
    Given the tasks "t1", "t2" and "t3" on the Claude account "Personal", refused for its usage limit in that order with no reset time
    And a reading with room sent "t1" on
    When Claude refuses "t1" again for its usage limit with no reset time
    Then no host starts for "t2" or "t3"
    And the three tasks wait on the usage limit of "Personal"

  @id:same-reading-twice
  Scenario: The same room reported twice sends the task on once
    Given a task on the Claude account "Personal" that Claude refused at 10:00 for its usage limit with no reset time
    When the meter and a running task of "Personal" both record a reading measured at 10:40 that shows 20 % used
    Then exactly one host starts for that task

  @id:try-now-goes-on-at-once
  Scenario: Try now sends the task on whatever the readings say
    Given a task on the Claude account "Personal" that Claude refused at 10:00 for its usage limit with no reset time
    And every usage reading of "Personal" since shows 100 % used
    When the user presses "Try now" on its card at 10:20
    Then exactly one host starts for that task, at 10:20

  @id:restart-keeps-waiting-for-a-reading
  Scenario: After a daemon restart the held task goes on with the first reading with room
    Given a task on the Claude account "Personal" that Claude refused at 10:00 for its usage limit with no reset time, stored by the earlier version of the daemon
    When the daemon restarts at 11:00 and its first usage reading of "Personal", measured at 11:00, shows 20 % used
    Then exactly one host starts for that task, at 11:00
    And no host starts for it between 10:00 and 11:00

  @id:antigravity-every-group-used-up-waits
  Scenario: An Antigravity reading with every group of models used up leaves the task waiting
    Given a task on the Antigravity account "Personal" that Antigravity refused at 10:00 for its usage limit with no reset time
    When a usage reading of that account measured at 10:20 shows every group of models used up
    Then no host starts for that task
    And the task still waits on the usage limit of that account
