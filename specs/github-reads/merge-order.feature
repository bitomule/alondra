@spec:github-reads.merge-order
@decision:a-press-never-waits-for-githubs-answer
Feature: Pressing merge is an order Alondra finishes, whatever it last read from GitHub
  After every push to a base branch GitHub works out again whether each open pull request can
  merge, and says nothing when it has finished. What Alondra last read may therefore be "not known
  yet" or out of date when the user presses merge. A press is never refused for that: the order is
  kept at the head the user saw, Alondra asks GitHub at once, and merges when GitHub says it can.
  When the last answer was that something blocks the merge, the press asks GitHub again before
  refusing. What happens to an order GitHub turns down is what already happens to any accepted
  merge: a conflict or a failed required check goes back to the node. A press on a head that is no
  longer the one delivered is refused as before.

  @id:pressed-while-github-works-it-out @unit
  Scenario: A merge pressed while GitHub works out whether it can merge is done without another press
    Given the presented pull request "owner/site#7" with finished checks, and GitHub answers that it does not know yet whether it can merge
    When the user presses merge and GitHub answers the second read after the press that it can merge
    Then the press is accepted without waiting for GitHub
    And "owner/site#7" is merged once at the head the user saw
    And the user got no card and pressed once

  @id:out-of-date-answer-is-asked-at-once @unit
  Scenario: An answer that went out of date is asked again at the press, not at the next round
    Given Alondra has kept for 40 minutes that GitHub does not know whether "owner/site#7" can merge, and GitHub now says it can
    When the user presses merge
    Then the grouped read of "owner/site" starts with no wait after the press
    And "owner/site#7" is merged before any periodic round reads GitHub

  @id:block-is-asked-again-before-refusing @unit
  Scenario Outline: A press on a pull request last read as blocked asks GitHub once before it is answered
    Given Alondra last read that "owner/site#7" waits for a review, and GitHub now <answer>
    When the user presses merge
    Then the press makes exactly 1 grouped read of "owner/site"
    And the press is <outcome>

    Examples:
      | answer                           | outcome                                                 |
      | says it can merge                | accepted                                                |
      | says it still waits for a review | refused, naming the review, with the delivery as it was |
      | does not know yet                | accepted                                                |
      | fails to answer with HTTP 502    | refused, naming the review, with the delivery as it was |

  @id:never-merged-before-github-answers @unit
  Scenario Outline: GitHub is asked to merge only after it says the pull request can merge
    Given <order> on "owner/site#7" and GitHub answers three reads that it does not know yet whether it can merge
    When GitHub answers the fourth read that it can merge
    Then no merge of "owner/site#7" was asked for before that fourth answer
    And exactly one is asked for after it

    Examples:
      | order                                  |
      | a merge the user pressed               |
      | a merge the task's auto-merge accepted |

  @id:conflict-found-after-the-press @unit
  Scenario: A conflict GitHub finds after the press goes back to the node
    Given the user pressed merge on "owner/site#7" while GitHub did not know whether it can merge
    When GitHub answers that it conflicts with "main" in a file Alondra does not resolve by itself
    Then the node is told that "owner/site#7" conflicts with "main"
    And "owner/site#7" stays open and no merge of it was asked for

  @id:order-survives-a-restart @unit
  Scenario: An order that waits for GitHub's answer survives a restart
    Given the user pressed merge on "owner/site#7" while GitHub did not know whether it can merge
    When Alondra restarts and GitHub answers that it can merge
    Then "owner/site#7" is merged at the head the user saw without another press

  @id:two-presses-one-merge @unit
  Scenario: Two presses while GitHub works it out make one merge
    Given the user pressed merge on "owner/site#7" on the iPhone and on the Mac while GitHub did not know whether it can merge
    When GitHub answers that it can merge
    Then GitHub is asked to merge "owner/site#7" exactly once

  @id:button-offered-while-unknown @unit
  Scenario: The card offers the merge while GitHub has not said
    Given the presented pull request "owner/site#7" and GitHub has not said whether it can merge
    When its card is read in English and in Spanish
    Then its merge button is enabled in both
