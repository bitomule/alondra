@spec:antigravity-usage.usage
@decision:antigravity-quota-holds-its-group
Feature: The usage of an Antigravity account
  Alondra reads an account's usage by asking agy itself for its "/usage"
  report, never by calling Google. The report groups quota pools; each pool
  is one window named "antigravity:<group>:<pool>". One pool that runs out
  leaves the others working: the account stops taking work only when every
  pool ran out, and is back at the soonest reset. Accounts billed per use
  (access "api_key" or "cloud_project") read no usage.
  Each window also names the models its pool covers, so a used-up quota during
  a turn holds only the tasks whose model draws on that pool: the others keep
  starting and running on the account. The return time comes from Google's
  typed reset or from a later reading, never from the text of a turn.

  @id:usage-read-through-agy @unit
  Scenario: The usage reading asks agy for its report and tells a refusal apart
    Given a signed-in Google account
    When its usage is read
    Then agy is run with the arguments "-p", "/usage", "--output-format", "json"
    And a report with status "SUCCESS" and three buckets in two pools reads as two windows, complete
    And a report with status "ERROR" reads as refused, not as a failure
    And a report agy ends with exit code 2 and no data fails

  @id:one-window-per-pool @unit
  Scenario: Each pool is one window
    Given a report whose group "All Models" holds "gemini-4-neon-high" and "gemini-4-neon-low" with 0.25 left until "2030-01-01T00:00:00Z", and "claude-opus-5.5-max" with nothing left until "2030-01-02T00:00:00Z"
    When it is read
    Then the windows are "antigravity:all-models:gemini-4-neon-high", 75% used and resetting at "2030-01-01T00:00:00Z", and "antigravity:all-models:claude-opus-5.5-max", run out
    And a reset at "1970-01-01T00:00:00Z" means no reset is pending

  @id:colliding-pool-names @unit
  Scenario: Pools whose names collide keep a window each
    Given a group holding "claude-opus-4-5-thinking-max" with half left and "claude-opus-4-5-thinking-low" with nothing left
    When it is read
    Then it reads as two windows, one of them run out

  @id:account-stops-when-every-pool-ran-out @unit
  Scenario: The account stops only once every pool ran out, and is back at the soonest reset
    Given a reading where one pool has room and another ran out
    When the account is asked whether it has room
    Then it has room and no return time is given
    And once every pool ran out it has none, and it is back at "2030-01-01T00:00:00Z", the soonest reset

  @id:reset-passed-has-room @unit
  Scenario: A pool whose reset passed has room again
    Given a pool of Gemini with room left that resets at "2030-01-01T00:00:00Z" and a pool of Claude that ran out until "2030-01-02T00:00:00Z"
    When the account is asked at "2030-01-01T12:00:00Z" whether it has room
    Then it has room

  @id:utc-times @unit
  Scenario Outline: Reset times are UTC instants read to the millisecond
    Given the time "<text>"
    When it is read
    Then it is <result>

    Examples:
      | text                           | result        |
      | 1970-01-01T00:00:00Z           | 0             |
      | 2026-11-22T10:00:00.5Z         | 1795341600500 |
      | 2026-11-22T10:00:00.5+00:00    | 1795341600500 |
      | 2026-13-01T00:00:00Z           | refused       |
      | 2026-11-22 10:00:00            | refused       |
      | 2026-11-22T-1:00:00Z           | refused       |
      | 99999999999999-01-01T00:00:00Z | refused       |
      | 1969-12-31T23:59:59Z           | refused       |

  @id:checked-account-records-its-usage @unit
  Scenario: A checked Google account records one window per pool, and an API key account none
    Given a signed-in default account whose usage has a pool with room and a pool that ran out, and a named "api_key" account with a key
    When the accounts are checked
    Then the default account's usage has two windows and still has room
    And the "api_key" account has no usage reading

  @id:account-with-room-keeps-the-mac-working @unit
  Scenario: Antigravity accounts with room keep the Mac working while Claude waits
    Given a signed-in Claude account at its limit for an hour, a signed-in default Antigravity account and a named one billed per use
    When the Mac decides whether to pause for usage
    Then it does not pause: the Antigravity accounts take the work

  @id:usage-gauge-shows-antigravity @unit
  Scenario: Antigravity drives the usage gauge with the other providers
    Given Claude, Codex and Antigravity accounts
    When the usage gauge is built
    Then it shows Claude, Codex and Antigravity, in that order

  @id:usage-read-while-nodes-run @unit
  Scenario: Usage is read again while nodes run on the account
    Given a Google-signed-in Antigravity account whose usage was read at 10:00
    And a node that ran a turn on that account after 10:00
    When the next usage poll of the Mac's accounts comes, at the cadence Codex accounts are polled
    Then "agy -p /usage" runs for that account and its windows are recorded again
    And an account on which no node ran since its last reading is read only with its daily check

  @id:used-up-quota-holds-the-group @unit
  Scenario: A turn cut by a used-up quota waits for its group's reset
    Given a Google-signed-in Antigravity account whose last reading shows room in the pool of "gemini-4" and in the pool of "gemini-3.8"
    And a task whose node runs on the model "gemini-4"
    When agy ends the node's turn because the quota ran out until 14:00
    Then the turn does not end completed and its input is not consumed
    And the task's state reads "Antigravity (gemini-4) limit until 14:00", and "Límite de Antigravity (gemini-4) hasta las 14:00" in Spanish
    And at 14:00 the task offers the same input again
    And before 14:00 a new task on "gemini-3.8" starts on the account, and a new task on "gemini-4" does not

  @id:used-up-quota-without-a-reset-waits-for-a-reading @unit
  Scenario: A used-up quota with no known reset waits for the next usage reading
    Given a task on "gemini-4" on a Google-signed-in Antigravity account
    When agy ends the node's turn at 10:00 because its quota ran out and gives no reset time
    Then the task's state reads "Antigravity (gemini-4) limit · goes on when the account has room"
    And the account's usage is read again at the cadence of an account whose nodes run, while the task waits
    And a reading measured after 10:00 with room only in the pool of "gemini-3.8" leaves the task waiting
    And a reading measured after 10:00 with room in the pool of "gemini-4" makes the task offer the same input again

  @id:reading-gives-the-reset @unit
  Scenario: A reading that shows the group run out gives the time the task waits for
    Given a task on "gemini-4" that waits since 10:00 for a used-up quota with no known reset
    When a reading measured at 10:10 shows the pool of "gemini-4" run out until 15:00 and the pool of "gemini-3.8" with room until 11:00
    Then the task's state reads "Antigravity (gemini-4) limit until 15:00"
    And the task offers the same input again at 15:00

  @id:one-spent-group-never-holds-the-account @unit
  Scenario: Only the group that ran out is held
    Given a Google-signed-in Antigravity account whose "gemini-4" quota ran out during a turn
    When the account's capacity is read
    Then the account is not out of quota as a whole, and only tasks on "gemini-4" wait
    And an "api_key" or "cloud_project" account whose turn Google cuts for quota is never held for quota

  @id:an-answer-frees-only-its-group @unit
  Scenario: A turn answered on one group leaves the tasks of another group waiting
    Given a Google-signed-in Antigravity account with a task on "gemini-4" that waits until 14:00 and a task on "gemini-3.8" that runs
    When the model answers the turn of the task on "gemini-3.8" at 12:00
    Then the task on "gemini-4" still waits until 14:00
    And when the model answers a turn on "gemini-4" at 14:01, every other task on "gemini-4" that waited goes on

  @id:model-no-pool-names @unit
  Scenario: A task whose model no pool names waits as the whole account did
    Given a Google-signed-in Antigravity account whose reading was stored before windows named their models, or names no pool for the task's model
    When agy ends the task's turn because the quota ran out and gives no reset time
    Then the task's state reads "Antigravity limit · goes on when the account has room"
    And a later reading with room in any pool makes the task offer the same input again
