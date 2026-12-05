@spec:github-reads.rate-limit
@decision:a-github-limit-waits-for-its-reset
Feature: A GitHub rate limit pauses every call until the time GitHub gives
  GitHub refuses calls for two kinds of limit: the account's hourly budget (the primary limit)
  and bursts (the secondary limits). Both are passing: the same call works once GitHub lets it
  through again. The daemon recognises them from the status and headers GitHub answers with,
  holds every call to GitHub until the time GitHub gave, and calls again then. A refusal that
  gives no time holds the calls too, for GitHub's minute, doubled while it repeats. It never asks
  GitHub's rate limit endpoint, which can report another counter than the one that refused.

  @id:graphql-budget-spent
  Scenario: A GraphQL answer with no points left is the primary limit until GitHub's reset
    Given GitHub answers a read with HTTP 200, the header "Date: Tue, 01 Dec 2026 15:18:11 GMT", "X-Ratelimit-Remaining: 0", "X-Ratelimit-Reset" at 15:20:17 GMT and the error "API rate limit already exceeded for user ID 1."
    When the daemon reads that answer
    Then the read is refused for the primary limit
    And every call to GitHub is held for 126 seconds, counted from GitHub's "Date", whatever the Mac's clock says

  @id:rest-budget-spent
  Scenario: A REST answer 403 with no requests left is the primary limit until its reset
    Given GitHub answers a call with HTTP 403, "X-Ratelimit-Remaining: 0" and "X-Ratelimit-Reset" 300 seconds after its "Date"
    When the daemon reads that answer
    Then the call is refused for the primary limit
    And every call to GitHub is held for 300 seconds

  @id:secondary-with-retry-after
  Scenario: A secondary limit waits the seconds of its Retry-After
    Given GitHub answers a call with HTTP 403, "Retry-After: 30", "X-Ratelimit-Remaining: 4200" and the message "You have exceeded a secondary rate limit"
    When the daemon reads that answer
    Then the call is refused for a secondary limit
    And every call to GitHub is held for 30 seconds

  @id:secondary-without-a-time
  Scenario: A secondary limit without a time follows GitHub's guidance and doubles while it repeats
    Given GitHub refuses six calls in a row for a secondary limit with no "Retry-After" and no reset
    When the daemon reads each refusal
    Then it holds every call to GitHub for 1, 2, 4, 8, 16 and 16 minutes
    And after one call GitHub answers, the next secondary limit without a time holds them for 1 minute

  @id:refused-only-in-words
  Scenario: A call gh refuses only in words holds every call for GitHub's minute, doubled while it repeats
    Given "gh pr close" exits 1 printing "GraphQL: API rate limit already exceeded for user ID 1."
    When the daemon reads that failure
    Then the close is refused for the primary limit
    And it counts as no failure of the pull request
    And every call to GitHub is held for 1 minute
    And if the first call after that minute is refused the same way, every call is held for 2 minutes, then 4, 8 and at most 16

  @id:other-refusals-are-not-limits
  Scenario Outline: A refusal that is not a rate limit stays what it is
    Given GitHub answers a call with <answer>
    When the daemon reads that answer
    Then the call is not refused for a rate limit
    And no call to GitHub is held

    Examples:
      | answer                                                                                            |
      | HTTP 403, "X-Ratelimit-Remaining: 4999" and "Must have admin rights to the rate limit settings"    |
      | HTTP 200, "X-Ratelimit-Remaining: 0" and the data of the pull request, with no error               |
      | HTTP 200, "X-Ratelimit-Remaining: 3000" and an error of type "NOT_FOUND"                          |

  @id:no-call-while-held
  Scenario: No gh starts while the calls are held, and the first one starts at the reset
    Given GitHub refused a read at 15:18:11 for the primary limit with its reset at 15:20:17
    When the PR watcher, the merger and the PR details of the apps try to read GitHub until 15:20:16
    Then no "gh" process starts before 15:20:17
    And the PR watcher reads GitHub again at 15:20:17

  @id:verdicts-wait-for-the-reset
  Scenario: A merge verdict refused for the limit asks GitHub nothing more until the reset
    Given 3 presented pull requests in "owner/site", each with GitHub's verdict for its head
    And GitHub refuses the read of their merge verdicts at 15:18:11 for the primary limit, with its reset at 15:20:17
    When the domain changes every 2 seconds until 15:21:00
    Then no "gh" process starts between 15:18:11 and 15:20:17
    And the 3 pull requests keep the verdict they had before the refusal
    And the first change of the domain after 15:20:17 reads the 3 pull requests again, in one call
