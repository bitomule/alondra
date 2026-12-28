@spec:github-reads.rate-limit
@decision:a-github-limit-holds-its-own-budget
@decision:a-press-goes-first-and-github-sets-the-pace
Feature: A GitHub rate limit pauses the calls of its budget until the time GitHub gives
  GitHub refuses calls for two kinds of limit: the account's hourly budgets (the primary limits)
  and bursts (the secondary limits). Both are passing: the same call works once GitHub lets it
  through again. GitHub keeps a separate hourly budget for the REST API, for the GraphQL API and
  for search, and names the one each answer counted against in "X-Ratelimit-Resource"; its
  secondary limits are shared by all of them. The daemon recognises a limit from the status and
  headers GitHub answers with. A primary limit holds the calls of its own budget until the time
  GitHub gave, and the calls of the other budgets go on; a secondary limit holds every call. An
  answer that worked but says no call is left in its budget holds that budget the same way, so the
  daemon does not send a call GitHub would refuse. A refusal that gives no time holds the calls
  too, for GitHub's minute, doubled while it repeats; a call that works in between does not start
  it again, only a whole wait without a refusal does. A delivery is confirmed over REST while the
  GraphQL calls are held, since REST has a budget of its own. It never asks GitHub's rate limit
  endpoint, which can report another counter than the one that refused.

  @id:graphql-budget-spent @unit
  Scenario: A GraphQL answer with no points left is the primary limit until GitHub's reset
    Given GitHub answers a read with HTTP 200, the header "Date: Tue, 01 Dec 2026 15:18:11 GMT", "X-Ratelimit-Remaining: 0", "X-Ratelimit-Reset" at 15:20:17 GMT and the error "API rate limit already exceeded for user ID 1."
    When the daemon reads that answer
    Then the read is refused for the primary limit
    And every GraphQL call to GitHub is held for 126 seconds, counted from GitHub's "Date", whatever the Mac's clock says

  @id:rest-budget-spent @unit
  Scenario: A REST answer 403 with no requests left is the primary limit until its reset
    Given GitHub answers a call with HTTP 403, "X-Ratelimit-Remaining: 0", "X-Ratelimit-Resource: core" and "X-Ratelimit-Reset" 300 seconds after its "Date"
    When the daemon reads that answer
    Then the call is refused for the primary limit
    And every REST call to GitHub is held for 300 seconds

  @id:last-call-holds-its-budget @unit
  Scenario: An answer that worked with the last call of its budget holds that budget until its reset
    Given GitHub answers a grouped read with HTTP 200, the data of the pull requests, no error, "X-Ratelimit-Resource: graphql", "X-Ratelimit-Remaining: 0" and "X-Ratelimit-Reset" 300 seconds after its "Date"
    When the daemon reads that answer
    Then the pull requests are recorded as GitHub reported them
    And every GraphQL call to GitHub is held for 300 seconds and REST calls go on

  @id:secondary-with-retry-after @unit
  Scenario: A secondary limit waits the seconds of its Retry-After
    Given GitHub answers a call with HTTP 403, "Retry-After: 30", "X-Ratelimit-Remaining: 4200" and the message "You have exceeded a secondary rate limit"
    When the daemon reads that answer
    Then the call is refused for a secondary limit
    And every call to GitHub, REST, GraphQL and search, is held for 30 seconds

  @id:secondary-without-a-time @unit
  Scenario: A secondary limit without a time follows GitHub's guidance and doubles while it repeats
    Given GitHub refuses six calls in a row for a secondary limit with no "Retry-After" and no reset
    When the daemon reads each refusal
    Then it holds every call to GitHub for 1, 2, 4, 8, 16 and 16 minutes
    And after GitHub goes a whole wait without refusing, the next secondary limit without a time holds them for 1 minute

  @id:refused-only-in-words @unit
  Scenario: A call gh refuses only in words holds the calls of its budget for GitHub's minute, doubled while it repeats
    Given "gh pr close" exits 1 printing "GraphQL: API rate limit already exceeded for user ID 1."
    When the daemon reads that failure
    Then the close is refused for the primary limit
    And it counts as no failure of the pull request
    And every GraphQL call to GitHub is held for 1 minute
    And if the first call after that minute is refused the same way, every GraphQL call is held for 2 minutes, then 4, 8 and at most 16

  @id:an-unrelated-answer-keeps-the-backoff @unit
  Scenario: A call that works does not restart the wait of a read GitHub keeps refusing
    Given "gh repo view" exits 1 printing "GraphQL: API rate limit already exceeded for user ID 1." each time it runs
    And another GraphQL call works at the end of every wait
    When the daemon runs "gh repo view" again at the end of each wait, four times
    Then every GraphQL call is held for 1, 2, 4 and 8 minutes

  @id:other-refusals-are-not-limits @unit
  Scenario Outline: A refusal that is not a rate limit stays what it is
    Given GitHub answers a call with <answer>
    When the daemon reads that answer
    Then the call is not refused for a rate limit
    And no call to GitHub is held

    Examples:
      | answer                                                                                            |
      | HTTP 403, "X-Ratelimit-Remaining: 4999" and "Must have admin rights to the rate limit settings"    |
      | HTTP 200, "X-Ratelimit-Remaining: 3000" and an error of type "NOT_FOUND"                          |

  @id:no-call-while-held @unit
  Scenario: No gh starts while the calls of its budget are held, and the first one starts at the reset
    Given GitHub refused a GraphQL read at 15:18:11 for the primary limit with its reset at 15:20:17
    When the PR watcher, the merger and the PR details of the apps try to read GitHub through GraphQL until 15:20:16
    Then no "gh" process starts before 15:20:17
    And the PR watcher reads GitHub again at 15:20:17

  @id:verdicts-wait-for-the-reset @unit
  Scenario: A merge verdict refused for the limit asks GitHub nothing more until the reset
    Given 3 presented pull requests in "owner/site", each with GitHub's verdict for its head
    And GitHub refuses the read of their merge verdicts at 15:18:11 for the primary limit, with its reset at 15:20:17
    When the domain changes every 2 seconds until 15:21:00
    Then no "gh" process starts between 15:18:11 and 15:20:17
    And the 3 pull requests keep the verdict they had before the refusal
    And the first change of the domain after 15:20:17 reads the 3 pull requests again, in one call

  @id:budgets-held-apart @unit
  Scenario: A spent REST budget does not hold the GraphQL read of a delivery
    Given GitHub refused a REST call at 15:18:11 with HTTP 403, "X-Ratelimit-Remaining: 0", "X-Ratelimit-Resource: core" and its reset 858 seconds later
    And GitHub's GraphQL budget has 3426 points left
    When a node presents its pull request owner/site#7 and the daemon reads it through GraphQL at 15:18:30
    Then "gh" starts for that read and the daemon gets owner/site#7 as GitHub reports it
    And every REST call to GitHub stays held until 858 seconds after 15:18:11

  @id:one-pull-request-read-gives-the-reset @unit
  Scenario: The read of one pull request learns the time GitHub gives, not a guessed minute
    Given GitHub answers the read of one pull request owner/site#7 with HTTP 200, "X-Ratelimit-Remaining: 0", "X-Ratelimit-Resource: graphql", "X-Ratelimit-Reset" 126 seconds after its "Date" and the error "API rate limit already exceeded for user ID 1."
    When a node presents owner/site#7 and the daemon reads it
    Then every GraphQL call to GitHub is held for 126 seconds
    And the first read of owner/site#7 after those 126 seconds starts "gh"

  @id:delivery-reads-over-rest-while-graphql-is-held @unit
  Scenario: A node's delivery is confirmed over REST while the GraphQL calls are held
    Given GitHub refused a GraphQL read at 15:18:11 for the primary limit, with its reset at 15:20:17
    And GitHub's REST budget has requests left
    When a node presents a final result with its pull request owner/site#7 at 15:18:30
    Then the daemon reads owner/site#7 over REST: its state, head, base and which pull request it is
    And the result is presented, with no checks or merge details of the pull request
    And no GraphQL call starts before 15:20:17

  @id:accepted-merge-goes-through-rest-while-graphql-is-held @unit
  Scenario: A merge the user accepted is done over REST while the GraphQL calls are held
    Given the user accepted the merge of owner/site#7 and GitHub's GraphQL calls are held for two hours
    And GitHub's REST budget has requests left
    And owner/site#7 is clean and not a draft over REST
    When the merger looks at the accepted merge
    Then owner/site#7 is read and merged over REST with the head the user accepted
    And the task is closing once REST reports it merged
    And no card is raised and the delivery is not handed back
    But a pull request REST does not report as clean, or REST failing too, leaves the order waiting for GitHub
