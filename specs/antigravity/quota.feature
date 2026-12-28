@spec:antigravity-usage.quota
@decision:antigravity-quota-holds-its-group
@decision:antigravity/antigravity-reaches-google-through-agy
Feature: A turn a used-up quota ends waits for the reset
  agy reports a used-up quota during a turn as the turn's text and ends the
  prompt "end_turn", like any other turn, but such a turn carries no usage of
  the model: its prompt's answer has no "usage" and the turn sends no
  "usage_update" of its own, while every turn whose model answered has both.
  agy also keeps a log of each session on disk, a SQLite file
  "conversations/<session id>.db" in its application folder, where the turn
  ends with an error step that holds Google's error as JSON:
  "google.rpc.ErrorInfo" with the reason "QUOTA_EXHAUSTED" and the reset
  time "quotaResetTimeStamp". After a turn without usage, the host reads only
  the steps that turn added to that file, read only, and never calls Google.
  A used-up quota ends the turn as a rate limit with that reset time: the task
  waits until then and goes on by itself with the same input, and a Gemini
  Enterprise account, which has no usage reading and one pool for every
  model, takes no new node until then. A turn without usage whose log holds
  no such error ends as a rate limit with no reset, and the task tries again
  30 minutes later; so does a task on an account billed per use, which has no
  usage reading either, while a Google-signed-in one waits for its next usage
  reading (antigravity.usage). Nothing here reads the text of a turn.

  @id:used-up-quota-ends-the-turn-rate-limited @unit
  Scenario: A turn the quota cut ends as a rate limit with its reset time
    Given a node on the Gemini Enterprise account "default" whose agy session is "11111111-2222-4333-8444-555555555555"
    And agy ends the prompt "end_turn" with no "usage", after a message and no "usage_update" of its own
    And the session's log holds, after the steps it held when the prompt started, an error step whose ErrorInfo has the reason "QUOTA_EXHAUSTED" and "quotaResetTimeStamp" "2030-01-01T11:51:28Z"
    When the turn ends
    Then the turn ends "ApiFailed(rate_limit, status=429, resets=1893498688)" and its session is reusable
    And the turn is not completed

  @id:used-up-quota-holds-the-task-and-the-account @unit
  Scenario: A used-up quota holds the task and the account until the reset, then the task goes on
    Given a task whose turn on the Gemini Enterprise account "default" ended because the quota ran out until "2030-01-01T11:51:28Z"
    When it is "2030-01-01T11:00:00Z"
    Then the task waits, saying Antigravity's quota is used up until "2030-01-01T11:51:28Z"
    And the account starts no new node
    And at "2030-01-01T11:51:28Z" the task offers the same input again and the account takes nodes again

  @id:turn-without-usage-and-no-quota-error-tries-again @unit
  Scenario: A turn without usage whose log names no used-up quota is tried again 30 minutes later
    Given a node on the Gemini Enterprise account "default"
    And agy ends the prompt "end_turn" with no usage of the model
    And the turn's steps in the session's log hold no error step, or an error step whose ErrorInfo has another reason, or the session log cannot be read
    When the turn ends
    Then the turn ends "ApiFailed(rate_limit, status=429, resets=none)"
    And the task offers the same input again 30 minutes after the turn ended

  @id:billed-per-use-tries-again @unit
  Scenario Outline: A task billed per use whose limit names no reset is tried again 30 minutes later
    Given a task whose turn on an account with access "<access>" ended "ApiFailed(rate_limit, status=429, resets=none)" at 10:00
    When no usage reading of the account arrives
    Then the task waits until 10:30 and then offers the same input again

    Examples:
      | access        |
      | api_key       |
      | cloud_project |

  @id:turn-with-usage-is-completed @unit
  Scenario: A turn whose model answered is completed and its log is never read
    Given a node whose agy ends the prompt "end_turn" with "usage" in its answer and a "usage_update" of its own
    When the turn ends
    Then the turn ends "Completed" and its session is reusable
    And the session's log is not opened

  @id:only-this-turns-steps-are-read @unit
  Scenario: Only the steps the current prompt added are read, from the session's own file
    Given a session whose log already held an error step with the reason "QUOTA_EXHAUSTED" before the prompt started
    When a prompt ends "end_turn" with no usage and adds no error step
    Then the turn ends "ApiFailed(rate_limit, status=429, resets=none)"
    And a session log that is a link to another file, or is not a regular file of the user, is not read and counts as one that cannot be read

  @id:billed-per-use-is-never-held @unit
  Scenario: An account billed per use is never held for quota
    Given a node on an "api_key" account whose turn ended because the quota ran out until "2030-01-01T11:51:28Z"
    When the account is asked whether it takes new nodes
    Then it does
