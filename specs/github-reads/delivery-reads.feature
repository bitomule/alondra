@spec:github-reads.delivery-reads
Feature: A delivery reads its pull requests from GitHub once, for every check it makes
  A final result is judged on what GitHub says of the task's open pull requests: where each one is,
  whether it merges, the commit of its base branch, whether it is a draft, its description, which its
  captures are checked against, and the default branch of its repository. The delivery asks for all of
  it in the grouped read of each repository, the one every part of the daemon shares, and each check
  takes its part from that answer.

  The answer counts for one presentation only. What was read before the node presented never
  counts, and presenting again reads GitHub anew. Within the presentation, a check asks GitHub again
  whenever the shared answer does not settle it: the read failed, GitHub was still computing whether
  the pull request merges, or something changed in the repository since. So no check decides on less
  than it did when each one asked for itself. A branch rule that GitHub says does not exist, or that
  the repository's plan does not have, is an answer like any other; a refusal for a rate limit is
  not. An image of the description that its branch did not have is looked for again when the node
  presents again. Finding the open pull request of each branch the task works on, and the review of
  public content, keep reads of their own.

  @id:one-read-for-every-check @unit
  Scenario: Two pull requests of one repository are checked with one read
    Given a task whose open pull requests "owner/site#7" and "owner/site#8" merge cleanly into "main"
    When its node presents both as its final result
    Then the delivery spends exactly 1 call on GitHub for the state, the commit, the base branch and its commit, the draft mark, the mergeability and the description of both, and for the default branch of "owner/site"
    And the result is stored with the commit that call reported for each pull request

  @id:branch-rules-asked-once @unit
  Scenario: The rules of the base branch are asked once in a delivery
    Given an open pull request "owner/site#7" into "main" whose merge GitHub blocks while a required check runs, with one ruleset that requires the check and a review
    When its node presents it as its final result
    Then the delivery asks GitHub exactly once for the rules of "main", once for its classic protection and once for that ruleset

  @id:rule-the-plan-lacks-asked-once @unit
  Scenario: A rule the repository's plan does not have is asked once in a delivery
    Given an open pull request "owner/site#7" into "main" whose merge GitHub blocks while a required check runs
    And GitHub answers 403 for the classic protection of "main", which the plan of "owner/site" does not have
    When its node presents it as its final result
    Then the delivery asks GitHub exactly once for the classic protection of "main"
    And a 403 for a rate limit is never kept as the answer

  @id:nothing-read-before-counts @unit
  Scenario: What was read before the node presented never counts
    Given the PR watcher read "owner/site#7" at commit "a1" and the node then pushed commit "b2" to it
    When the node presents its final result, and presents it again after a refusal
    Then each presentation reads "owner/site#7" from GitHub anew
    And both are judged on commit "b2"

  @id:earlier-merge-answer-never-counts @unit
  Scenario: A merge answer read shortly before the node presented never counts
    Given Alondra read 20 seconds ago that "owner/site#7" merges cleanly into "main" at commit "b2"
    And "main" has changed since, so that "owner/site#7" now conflicts with it at the same commit
    When the node presents "owner/site#7" at "b2" as its final result
    Then the delivery asks GitHub whether it merges and refuses the result for the conflict

  @id:an-unsettled-answer-is-asked-again @unit
  Scenario Outline: A check asks GitHub again when the shared answer does not settle it
    Given a delivery of "owner/site#7" whose first read of GitHub <answer>
    When the next check of the same delivery needs to know whether "owner/site#7" merges
    Then that check reads "owner/site#7" from GitHub again and decides on the new answer

    Examples:
      | answer                                                                 |
      | failed for "owner/site#7"                                              |
      | said GitHub was still computing whether it merges                      |
      | was good, and afterwards GitHub said something changed in "owner/site" |

  @id:missing-image-looked-for-again @unit
  Scenario: An image its branch did not have is looked for again when the node presents again
    Given the description of "owner/site#7" shows an image of the branch "captures" that the branch does not have
    And the node's final result was refused for that missing image
    When the branch "captures" gets the image and the node presents again at the same commit
    Then the image is found and the result is not refused for it

  @id:commits-read-alongside @unit
  Scenario: The commits are read while GitHub is asked whether the pull request merges
    Given a delivery of "owner/site#7" whose pull request GitHub already reported
    When GitHub has not answered yet whether "owner/site#7" merges
    Then the commits of the delivery are already being read
    And when GitHub then answers that "owner/site#7" conflicts with its base, the result is refused for the conflict, whatever the commits said, and no reading of the commits is recorded
