@spec:merge-queue.lapsed-merge @bazel
Feature: A merge the user accepted that stops standing keeps the reason
  The user's go-ahead to merge a pull request stands until the pull request is merged. When
  something other than the user takes it away before that, Alondra keeps the reason with it, so
  that a merge that did not happen never looks like a button that did nothing. The reason is kept
  in the same step that takes the go-ahead away, whichever step it is, and written to the daemon's
  log with the pull request. A go-ahead the user takes back or replaces with a new one, and one of a
  pull request that merged, keep no reason. One that stands again, because the pull request was
  delivered with nothing changed as "merge-queue.standing-acceptance" says, has none either.
  The ones older versions stored without a reason are read as having none.

  Scenario Outline: A go-ahead that is taken away keeps why
    Given the user accepted pull request 7 and it is not merged yet
    When <event>
    Then the go-ahead no longer stands and its stored reason is <reason>
    And the reason is the same after the daemon restarts

    Examples:
      | event                                                                                                 | reason                                           |
      | Alondra hands pull request 7 back to its node because "its checks failed"                             | "handed back", with the text "its checks failed" |
      | someone pushes a commit to its branch that Alondra did not announce                                   | "new commits"                                    |
      | its base moves from "main" to "release" and its task goes in stages                                   | "new base"                                       |
      | its node presents a new final result after the user wrote to the task                                  | "delivered again"                                |
      | pull request 8 of the same delivery is not decided yet and its node asks the user a blocking question | "back to work"                                   |
      | the user accepts it again                                                                             | none                                             |

  Scenario: The log says why a go-ahead was taken away
    Given the user accepted pull request 7 of "owner/repo"
    When someone pushes a commit to its branch that Alondra did not announce
    Then the daemon's log has one line that names "owner/repo#7" and says that the merge the user accepted no longer stands because its branch has new commits

  Scenario Outline: A go-ahead the user takes back or whose pull request merged keeps no reason
    Given the user accepted pull request 7
    When <event>
    Then the go-ahead has no stored reason

    Examples:
      | event                                       |
      | the user asks for changes on pull request 7 |
      | pull request 7 is merged                    |

  Scenario: A go-ahead an older version stored without a reason has none
    Given a go-ahead stored by a version of Alondra that kept no reasons
    When this version opens that store
    Then the go-ahead is read with no reason
