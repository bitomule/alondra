@spec:pr-records.round-of-a-pull-request
@decision:delivered-prs/a-task-delivers-every-pull-request-it-opens
Feature: A task validates each of its pull requests without switching branches
  A round validates one commit. A task with several open pull requests of its own repository keeps
  a worktree for each, and says which one it validates: "ready_for_validation" takes the pull
  request as "owner/repo#number", and Alondra reads the commit of the worktree that has its branch
  checked out. The round remembers that pull request, so each result is read and written to the
  ledger from that same worktree, and the task's main worktree stays on its branch. Without a pull
  request the call reads the main worktree, as before.

  A task still has one open round at a time. When every check of the round is met, asking for the
  round of another pull request ends it as blocked, which keeps its results, and opens the next.
  While something is left in it, the call is refused. The delivery compares each commit with the one
  handed over in the last round of its own pull request, so the order of the rounds does not matter.

  Background:
    Given a task without stages of the Probata project "owner/app" that validates its own work
    And its open pull request "owner/app#5" goes from the branch "parser" to "main", and its main worktree is on "parser" at commit "c1"
    And its open pull request "owner/app#6" goes from the branch "printer" to "parser", and its second worktree is on "printer" at commit "c2"

  @unit
  Scenario: The round of the named pull request opens on the commit of its worktree
    Given Probata lists the judgment "billing/refund-what-is-left [review]" as not validated on "c2"
    When its agent calls "ready_for_validation" with the pull request "owner/app#6"
    Then a round opens on "c2" for "owner/app#6" and lists that judgment at its fingerprint on "c2"
    And the main worktree is still at "c1"

  @unit
  Scenario: A result is read and written from the worktree of its round
    Given the open round is of "owner/app#6" on "c2", and the main worktree is at "c1"
    When its agent records the judgment "billing/refund-what-is-left [review]" as met
    Then it is recorded at its fingerprint on "c2"
    And its ledger entry is written from the second worktree

  @unit
  Scenario: A round with every check met gives way to the round of another pull request
    Given round 1 is of "owner/app#5" and every check of it is recorded as met
    When its agent calls "ready_for_validation" with the pull request "owner/app#6"
    Then round 1 ends with state "blocked" and keeps its results
    And round 2 opens on "c2" for "owner/app#6"

  @unit
  Scenario Outline: A round with something left does not give way
    Given round 1 is of "owner/app#5" and its judgment "billing/refund-in-full [review]" is <state>
    When its agent calls "ready_for_validation" with the pull request "owner/app#6"
    Then it is refused with "validation_open" naming "billing/refund-in-full [review]"
    And round 1 is still open on "c1"

    Examples:
      | state             |
      | not recorded      |
      | recorded as unmet |

  @unit
  Scenario Outline: Both pull requests are delivered together, whichever was validated last
    Given both pull requests were validated in a round of their own, <last> the last one
    And nothing is left to validate on "c1" and "c2"
    When the task presents both pull requests as its final result
    Then the result is accepted

    Examples:
      | last          |
      | "owner/app#5" |
      | "owner/app#6" |

  @unit
  Scenario Outline: A pull request the task cannot validate is refused and opens no round
    Given the pull request "<named>" is <what>
    When its agent calls "ready_for_validation" with the pull request "<named>"
    Then it is refused with "<code>" and a message that names "<named>"
    And no round opens

    Examples:
      | named       | what                                                       | code                   |
      | owner/app#9 | not an open pull request of the task                       | pr_not_open            |
      | owner/lib#2 | an open pull request of the task in another repository      | pr_of_other_repository |
      | owner/app#6 | one whose branch no worktree of the task has checked out    | commit_not_checked_out |

  @unit
  Scenario: A round stored before rounds named their pull request still reads
    Given a stored round on "c1" that names no pull request
    When Alondra reads the task and its agent records a check of that round
    Then the result is recorded at its fingerprint on "c1", read in the main worktree
