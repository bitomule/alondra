@spec:antigravity.usage
@decision:antigravity-quota-holds-its-group
Feature: The usage of an Antigravity account
  Alondra reads an account's usage by asking agy itself for its "/usage"
  report, never by calling Google. The report groups quota pools; each pool
  is one window named "antigravity:<group>:<pool>". One pool that runs out
  leaves the others working: the account stops taking work only when every
  pool ran out, and is back at the soonest reset. Accounts billed per use
  (access "api_key" or "cloud_project") read no usage.

  @id:usage-read-through-agy
  Scenario: The usage reading asks agy for its report and tells a refusal apart
    Given a signed-in Google account
    When its usage is read
    Then agy is run with the arguments "-p", "/usage", "--output-format", "json"
    And a report with status "SUCCESS" and three buckets in two pools reads as two windows, complete
    And a report with status "ERROR" reads as refused, not as a failure
    And a report agy ends with exit code 2 and no data fails

  @id:one-window-per-pool
  Scenario: Each pool is one window
    Given a report whose group "All Models" holds "gemini-4-neon-high" and "gemini-4-neon-low" with 0.25 left until "2030-01-01T00:00:00Z", and "claude-opus-5.5-max" with nothing left until "2030-01-02T00:00:00Z"
    When it is read
    Then the windows are "antigravity:all-models:gemini-4-neon-high", 75% used and resetting at "2030-01-01T00:00:00Z", and "antigravity:all-models:claude-opus-5.5-max", run out
    And a reset at "1970-01-01T00:00:00Z" means no reset is pending

  @id:colliding-pool-names
  Scenario: Pools whose names collide keep a window each
    Given a group holding "claude-opus-4-5-thinking-max" with half left and "claude-opus-4-5-thinking-low" with nothing left
    When it is read
    Then it reads as two windows, one of them run out

  @id:account-stops-when-every-pool-ran-out
  Scenario: The account stops only once every pool ran out, and is back at the soonest reset
    Given a reading where one pool has room and another ran out
    When the account is asked whether it has room
    Then it has room and no return time is given
    And once every pool ran out it has none, and it is back at "2030-01-01T00:00:00Z", the soonest reset

  @id:reset-passed-has-room
  Scenario: A pool whose reset passed has room again
    Given a pool of Gemini with room left that resets at "2030-01-01T00:00:00Z" and a pool of Claude that ran out until "2030-01-02T00:00:00Z"
    When the account is asked at "2030-01-01T12:00:00Z" whether it has room
    Then it has room

  @id:utc-times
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

  @id:checked-account-records-its-usage
  Scenario: A checked Google account records one window per pool, and an API key account none
    Given a signed-in default account whose usage has a pool with room and a pool that ran out, and a named "api_key" account with a key
    When the accounts are checked
    Then the default account's usage has two windows and still has room
    And the "api_key" account has no usage reading

  @id:account-with-room-keeps-the-mac-working
  Scenario: Antigravity accounts with room keep the Mac working while Claude waits
    Given a signed-in Claude account at its limit for an hour, a signed-in default Antigravity account and a named one billed per use
    When the Mac decides whether to pause for usage
    Then it does not pause: the Antigravity accounts take the work

  @id:usage-gauge-shows-antigravity
  Scenario: Antigravity drives the usage gauge with the other providers
    Given Claude, Codex and Antigravity accounts
    When the usage gauge is built
    Then it shows Claude, Codex and Antigravity, in that order

  # Not met yet: today a Google account's usage is read only with its daily check.
  @id:usage-read-while-nodes-run
  Scenario: Usage is read again while nodes run on the account
    Given a Google-signed-in Antigravity account whose usage was read at 10:00
    And a node that ran a turn on that account after 10:00
    When the next usage poll of the Mac's accounts comes, at the cadence Codex accounts are polled
    Then "agy -p /usage" runs for that account and its windows are recorded again
    And an account on which no node ran since its last reading is read only with its daily check

  # Not met yet: today a used-up quota ends the turn completed, with Google's error as its answer.
  @id:used-up-quota-holds-the-group
  Scenario: A turn cut by a used-up quota waits for its group's reset
    Given a Google-signed-in Antigravity account with the pools "gemini-4" and "gemini-3.8"
    And a task whose node runs on a "gemini-4" model
    When agy ends the node's turn because the "gemini-4" quota ran out, resetting at 14:00
    Then the turn does not end completed and its input is not consumed
    And the task waits for capacity until 14:00 and then goes on by itself
    And a new task on a "gemini-3.8" model is still started on the account

  # Not met yet: today a used-up quota ends the turn completed, with Google's error as its answer.
  @id:used-up-quota-without-a-reset-waits-for-a-reading
  Scenario: A used-up quota with no known reset waits for the next usage reading
    Given a task on a Google-signed-in Antigravity account
    When agy ends the node's turn because its group's quota ran out and gives no reset time
    Then the task waits for capacity until a usage reading shows room in that group, and then goes on by itself

  # Not met yet: today a quota hold, when it fires at all, holds the whole account.
  @id:one-spent-group-never-holds-the-account
  Scenario: Only the group that ran out is held
    Given a Google-signed-in Antigravity account whose "gemini-4" quota ran out during a turn
    When the account's capacity is read
    Then the account is not out of quota as a whole, and only tasks on "gemini-4" models wait
    And an "api_key" or "cloud_project" account whose turn Google cuts for quota is never held for quota
