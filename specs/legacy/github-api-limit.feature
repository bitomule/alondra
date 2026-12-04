@spec:legacy.github-api-limit
Feature: Alondra lives within GitHub's API limit
  GitHub gives the signed-in account 5,000 GraphQL points an hour and, apart, 5,000 REST requests.
  Alondra reads the open pull requests of its tasks every 60 seconds to see their checks, conflicts,
  merges and closes. The watcher, the details of the cards and the merge verdicts each read them in
  batches, one GraphQL query per repository per round, and each decides with what it has just read:
  no round is answered with a read another one made. A repository's merge methods are read once an
  hour. When GitHub says the GraphQL limit is spent, Alondra waits until the time GitHub says it
  resets, instead of trying again sooner. A merge or a delivery that someone is waiting for reads the
  pull request and merges it through REST meanwhile. A rate limit is never reported as GitHub being
  unreachable, and it never sends an accepted pull request back to its node.

  @id:spent-answer-is-a-limit
  Scenario: GitHub's answer to a spent GraphQL limit is read as its rate limit
    Given GitHub answers a GraphQL call with HTTP 200, the header "X-Ratelimit-Remaining: 0", the header "X-Ratelimit-Reset: 1800000000" and an error of type "RATE_LIMIT"
    When Alondra reads the answer
    Then it is GitHub's rate limit, which resets 1800000000 seconds after the Unix epoch
    And an error of type "RATE_LIMITED", and an HTTP 403 or 429 with "X-Ratelimit-Remaining: 0", are GitHub's rate limit too
    And until 1800000000 no further GraphQL call is sent to GitHub, and each answers as the rate limit at once

  @id:one-query-per-repository
  Scenario: Each round reads the open pull requests of a repository with one query of its own
    Given 12 open pull requests of tasks in "ana/site" and 3 in "ana/docs", 2 of them delivered
    When the watcher, the details of the cards and the merge verdicts each read them within the same 30 seconds
    Then GitHub gets exactly 6 GraphQL queries, one per repository for each of the three rounds, and one read of each repository's merge methods
    And the merge verdicts' queries ask only for the 2 delivered pull requests
    And the watcher's round 60 seconds later sends 2 GraphQL queries and reads no merge methods again until an hour has passed
    And a merge verdict GitHub reports as unknown is read again at most once every 60 seconds, however often anything else changes

  @id:merge-through-rest-when-graphql-is-spent
  Scenario: A merge GitHub's GraphQL limit refuses goes through REST
    Given pull request 7 of "ana/site" is accepted, to merge with squash at head "1111111111111111111111111111111111111111"
    And "gh pr merge" fails while GitHub reports its GraphQL limit spent
    And REST reports the pull request open at that head with "mergeable_state" "clean"
    When Alondra merges it
    Then it sends "PUT /repos/ana/site/pulls/7/merge" with "merge_method" "squash" and "sha" "1111111111111111111111111111111111111111"
    And when GitHub answers 200 the pull request is recorded merged, and no card reaches the user
    And when REST reports any other "mergeable_state", or answers the merge with 405 or 409, the failure of "gh pr merge" stands as it was

  @id:rate-limited-merge-waits-for-the-reset
  Scenario: Merges that both limits refuse wait for the reset
    Given 10 accepted pull requests of one repository, whose merges GitHub refuses for its rate limit until 20 minutes later
    When the 20 minutes pass
    Then no merge of them is tried again before the reset, none goes back to its node and no card reaches the user
    And after the reset each of them is merged, one after another
    And when the user presses Merge again on one whose read before the merge GitHub refused, it is looked at once, without waiting for the reset

  @id:delivery-while-the-limit-is-spent
  Scenario: A delivery while GitHub's GraphQL limit is spent
    Given a node delivers its open pull request while GitHub reports its GraphQL limit spent
    When REST answers for the pull request
    Then the delivery is checked with what REST reports, as it would be with GraphQL, and accepted
    And when REST's limit is spent too, the delivery is refused with the code "github_rate_limited", whose message names the time the limit resets in UTC, and nothing is recorded
    And neither case is refused with "github_unreachable"
