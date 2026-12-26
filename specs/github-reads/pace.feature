@spec:github-reads.pace
@decision:a-press-goes-first-and-github-sets-the-pace
Feature: What the user pressed reads GitHub first, and a read that fails is not repeated at once
  The background work that keeps screens up to date (the PR watcher, the rounds of the merge
  verdicts, the change signal, the details the apps show, the pull request sizes and the open-PR
  sweep) asks GitHub one call at a time, as GitHub advises. What the user presses always goes ahead
  of it, however many calls the account has left. A background read GitHub answers with an error is
  asked again after growing waits instead of at every round, and two parts of the daemon that need
  the same read at the same moment share it. Rate limits are waited out as "github-reads.rate-limit"
  says, a press included.

  @id:a-press-overtakes-the-background @unit
  Scenario: A press reads GitHub without waiting for the background reads
    Given one background read is running and 3 more wait their turn
    When the user presses merge on "owner/site#7" and the press needs to read GitHub
    Then the read of the press starts while the first background read is still running
    And the 3 background reads start after it

  @id:a-press-is-first-after-a-limit @unit
  Scenario: The first call after a rate limit is the one the user waits for
    Given GitHub's rate limit holds every call for 10 minutes, 4 repositories wait to be read again and the user pressed merge on "owner/site#7" during it
    When the time GitHub gave comes
    Then no "gh" started before that time
    And the first call after it is about "owner/site#7"

  @id:background-one-at-a-time @unit
  Scenario: Background reads go one at a time
    Given 4 repositories whose pull requests all changed at the same moment
    When the background reads them
    Then at no moment are two background calls to GitHub running
    And each of the 4 repositories is read

  @id:failed-read-waits-longer-each-time @unit
  Scenario Outline: A background read GitHub answers with an error is repeated after growing waits
    Given GitHub answers every grouped read of "owner/site" with <error> and no rate limit
    When one hour passes with nothing else changing in "owner/site"
    Then the background reads "owner/site" again 1, 2, 4, 8 and 16 minutes after each failure, and every 16 minutes from then on
    And "owner/app", which GitHub does answer, is read at its usual pace

    Examples:
      | error    |
      | HTTP 502 |
      | HTTP 404 |

  @id:a-press-does-not-wait-for-a-failed-read @unit
  Scenario: A press asks GitHub at once although the background waits after a failure
    Given the background waits 16 minutes to read "owner/site" again after HTTP 502
    When the user presses merge on "owner/site#7" and GitHub answers again
    Then "owner/site" is read with no wait after the press
    And the background goes back to its usual pace for "owner/site"

  @id:same-read-is-shared @unit
  Scenario: Two parts that need the same read at the same moment share one call
    Given nothing current is kept of "owner/site"
    When the PR watcher and the merge verdicts ask for its pull requests before GitHub answers either
    Then exactly 1 grouped read of "owner/site" is made
    And both get its answer
