@spec:github-reads.budget
@decision:a-github-limit-holds-its-own-budget
Feature: Following pull requests costs a few GitHub calls an hour
  The account's GraphQL budget, 5000 points an hour, is shared with every node's "gh". The
  daemon follows only the pull requests of tasks that are still alive, and of tasks closed while
  Alondra still owes their pull request a close or a delivery. A task that ended is no longer
  Alondra's business: the PR watcher does not read its pull request again, even while it stays
  open on GitHub. Only the hourly open-PR sweep still looks at it, to close the pull request of a
  cancelled task or hand a reopened one to the user, as it did before.
  All the pull requests the daemon follows in one repository are read together, with the
  repository's merge settings, in one call. The merge verdicts of presented pull requests, whether
  GitHub would let each one merge, are read the same way, one call per repository. Every hour the
  daemon writes what it spent.

  @id:one-call-per-repository @unit
  Scenario: One round of the PR watcher costs one call per repository
    Given 25 open pull requests of live tasks in "owner/site" and 3 in "owner/app"
    When the PR watcher reads them in one round
    Then it makes exactly 2 calls to GitHub
    And each of the 28 pull requests is recorded as GitHub reported it, with the merge methods its repository allows

  @id:an-hour-of-following @unit
  Scenario: Following 25 pull requests for an hour stays within 120 calls
    Given 25 open pull requests of live tasks in "owner/site", none presented and none with an accepted merge
    When the daemon follows them for one hour, with the apps showing their details
    Then it makes at most 120 calls to GitHub in that hour

  @id:verdicts-one-call-per-repository @unit
  Scenario: The merge verdicts of presented pull requests cost one call per repository
    Given 6 presented pull requests in "owner/site" and 2 in "owner/app", none held by a required check and none with a verdict for its head
    When the merge verdicts are read
    Then the daemon makes exactly 2 calls to GitHub
    And each of the 8 pull requests has GitHub's verdict for its head

  @id:unknown-verdict-not-asked-on-every-change @unit
  Scenario: A verdict GitHub cannot give is not asked again on every change of the domain
    Given a presented pull request "owner/site#7" whose head on GitHub is not the head it presents, so its verdict is unknown
    When the domain changes 50 times in one minute and the presented head stays the same
    Then the merge verdicts ask GitHub about "owner/site#7" at most twice in that minute: once for its head and once at the minute's round
    And a new presented head is asked about on the next change of the domain

  @id:ended-task-not-read @unit
  Scenario Outline: A pull request of an ended task is not read
    Given a pull request still open on GitHub whose task <ended>
    When the PR watcher reads for one hour
    Then the PR watcher never reads that pull request

    Examples:
      | ended                                               |
      | ended as done                                       |
      | was cancelled and Alondra owes its pull request nothing |

  @id:owed-close-still-read @unit
  Scenario: A pull request Alondra still has to close is read until it is closed
    Given a task cancelled while its pull request "owner/site#7" was open, with the close still to do
    When the PR watcher reads
    Then it reads "owner/site#7" and closes it on GitHub
    And after that close it never reads "owner/site#7" again

  @id:missing-pr-in-a-batch @unit
  Scenario: A pull request GitHub no longer has does not stop the others of its repository
    Given 3 open pull requests of live tasks in "owner/site", and GitHub has no pull request 9 any more
    When the PR watcher reads the repository
    Then pull requests 7 and 8 are recorded as GitHub reported them
    And pull request 9 is recorded as missing, as before

  @id:hourly-line @unit
  Scenario: Every hour the daemon log says what GitHub cost, by origin and by pull request
    Given the daemon made 62 calls to GitHub in the last hour: 60 by the PR watcher, each about the 25 pull requests "owner/site#1" to "owner/site#25", and 2 by the merger about "owner/site#7"
    When the hour ends
    Then the daemon log has one line "GitHub calls in the last hour: 62 (PR watcher 60, merger 2); 25 pull requests followed, 2.5 calls per pull request; most asked about: owner/site#7 62, owner/site#1 60, owner/site#2 60"
