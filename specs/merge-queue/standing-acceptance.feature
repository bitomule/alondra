@spec:merge-queue.standing-acceptance
@decision:an-acceptance-is-of-what-changes-not-of-a-commit @bazel
Feature: An acceptance outlives a return to the node that changes nothing
  The user accepts what a pull request changes, not one commit of it. When Alondra sends an accepted
  pull request back to its node, whatever the reason, the acceptance waits. If the node delivers it
  again with nothing changed, the acceptance stands again, no card is shown and the queue merges the
  pull request. If something changed, the acceptance ends and the card says so.
  Nothing changed when the pull request is at the head it was accepted at, or at the one Alondra's own
  update moved it to. At another head, nothing changed when its files are the ones git gives by
  merging the accepted head, without a conflict, with the commit of the base branch the new head
  holds. Derived files, as "branch-update.derived-files" says, never count. A conflict in any other
  file counts as a change, whoever resolved it and even in a file a tool writes. What cannot be
  compared counts as changed. The delivery passes every check any delivery passes before any of this.
  An acceptance Alondra gave itself, for work the user chose to merge without review, is not the subject.

  Background:
    Given the user accepted pull request 7 of "owner/repo", which targets "main", with the method "squash"

  Scenario: A pull request sent back only to judge its specs again merges with the first acceptance
    Given Alondra brought pull request 7 up to date with "main" at head "H" and handed it back because the judgment "billing/refunds" no longer held there
    When the node records that judgment as met and delivers pull request 7 again at "H"
    Then pull request 7 is merged at "H" with the method "squash"
    And the user got one delivery card for pull request 7 in all, the one they accepted
    And the user got no notice that asks them to review it

  Scenario Outline: The reason of the return does not matter when nothing changed
    Given Alondra handed pull request 7 back to its node because <reason>
    When the node delivers it again at the same head and the delivery passes its checks
    Then the acceptance stands again on the new delivery and no card waits for the user

    Examples:
      | reason                                                      |
      | a test failed after its branch was brought up to date       |
      | its checks failed on GitHub                                 |
      | it could not be brought up to date with "main" after 6 tries |

  Scenario Outline: What counts as a change when the head is another
    Given Alondra handed pull request 7 back to its node at head "A"
    When the node delivers it again at head "B", where <difference>
    Then <outcome>

    Examples:
      | difference                                                                                   | outcome                                                |
      | the branch was rebased on "main" with no conflict and no other change                          | the acceptance stands again and no card waits          |
      | "main" was merged into the branch with no conflict and no other change                         | the acceptance stands again and no card waits          |
      | only ledger entries of the specs changed                                                     | the acceptance stands again and no card waits          |
      | one line of "src/refunds.rs" changed                                                         | the acceptance ends and a new delivery card waits      |
      | only "specs/billing/refunds.feature" changed                                                 | the acceptance ends and a new delivery card waits      |
      | only the spaces of one line of "src/refunds.rs" changed                                      | the acceptance ends and a new delivery card waits      |
      | the branch was rebased on "main" and a conflict in "MODULE.bazel.lock" was resolved           | the acceptance ends and a new delivery card waits      |

  Scenario: A comparison that cannot be read shows the card
    Given Alondra handed pull request 7 back to its node at head "A" and git can no longer read "A"
    When the node delivers it again at head "B"
    Then the acceptance ends and a new delivery card waits for the user

  Scenario: Delivering again while the merge waits its turn keeps the acceptance
    Given pull request 7 waits in the queue behind pull request 6 and was not handed back
    When its node delivers it again at the same head
    Then the acceptance stands and no card waits for the user

  Scenario Outline: What the user or its base changes meanwhile ends the acceptance
    Given Alondra handed pull request 7 back to its node
    When <event> and the node delivers it again at the same head
    Then the acceptance does not stand again and a delivery card waits for the user

    Examples:
      | event                                               |
      | the user asks for changes on pull request 7         |
      | the user writes to the task                         |
      | the base of pull request 7 moves to "release"       |

  Scenario: Each pull request of a delivery keeps its own acceptance
    Given the same delivery has pull request 8, which the user has not decided on
    And Alondra handed pull request 7 back to its node
    When the node delivers both again at the same heads
    Then the acceptance of pull request 7 stands again
    And the only card that waits for the user is the one of pull request 8

  Scenario: An acceptance that stands again keeps its place in the queue
    Given the user accepted pull request 8 after pull request 7, and both change "billing"
    When pull request 7 is handed back and delivered again unchanged before pull request 8 merges
    Then pull request 7 enters "main" before pull request 8

  Scenario: A restart while the pull request is with its node keeps the acceptance
    Given Alondra handed pull request 7 back to its node and the daemon restarted
    When the node delivers it again at the same head
    Then the acceptance stands again and no card waits for the user

  Scenario: The log says that an acceptance stands again
    Given Alondra handed pull request 7 back to its node
    When the node delivers it again at the same head
    Then the daemon's log has one line that names "owner/repo#7" and says that the merge the user accepted stands again because nothing changed since
