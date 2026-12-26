@spec:github-reads.deliveries
Feature: A delivery reads each pull request from GitHub once
  A node's delivery or validation call checks its pull requests in several steps: that they are
  up to date, that they can merge, their required checks, their base branch and whether they are
  drafts. The steps of one call share what that call read. They never use anything read before
  the call started, so no call decides on an older answer than its own. A step that waits for
  GitHub to change its answer reads again.

  @id:one-call-reads-once @unit
  Scenario Outline: The steps of one call share one grouped read of a repository
    Given a task with the open pull requests "owner/site#7" and "owner/site#8" at the commits GitHub reports, both mergeable with green checks
    When the node <call>
    Then the call makes exactly 1 grouped read of "owner/site"
    And the default branch and the draft state of the pull requests make no call of their own

    Examples:
      | call                                |
      | presents them as its final delivery |
      | hands them to be validated          |

  @id:nothing-older-than-the-call @unit
  Scenario: A call never decides on what was read before it started
    Given the daemon read "owner/site#7" with green checks
    And a required check of "owner/site#7" has failed since, without GitHub having announced it
    When the node presents "owner/site#7" as its final delivery
    Then the delivery reads "owner/site" again
    And it is refused because the required check fails

  @id:a-step-that-waits-reads-again @unit
  Scenario Outline: A step waiting for GitHub to answer something else reads again
    Given GitHub <first answer> to the first read of a delivery and <second answer> to the next
    When the node presents "owner/site#7" as its final delivery
    Then the delivery reads "owner/site" a second time and goes on with the second answer

    Examples:
      | first answer                             | second answer             |
      | still reports the commit before the push | reports the pushed commit |
      | has not computed whether it can merge    | says it can merge         |
