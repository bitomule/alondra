@spec:github-reads.events
Feature: A pull request is read when something about it changes, once for everyone who needs it
  The daemon reads a pull request from GitHub when something changes, never because a clock ran
  out. Every part of the daemon that needs a pull request (the PR watcher, the merger, the merge
  verdicts and the details the apps show) reads the same snapshot of it. A snapshot is refreshed by
  one grouped read per repository, the same read that already brings every followed pull request
  of that repository. What starts a read is a change: something Alondra did (a pull request is
  registered, presented, authorized or reopened, the daemon starts, a rate limit ends) or
  something GitHub says changed. GitHub says it through conditional requests: the repository's
  open pull requests listed with the ETag of the last answer, and, only for a pull request whose
  checks are still running, the check runs or commit statuses of its head with their ETag. An
  answer 304 costs no rate limit, and the next such request waits at least the time GitHub asks
  for in X-Poll-Interval. A pull request whose checks finished and that waits for a merge costs
  nothing while nothing changes. The one answer GitHub gives no notice of, whether a pull request
  can merge, has its own short series in "github-reads.settling". Webhooks and a relay for them are
  not part of this behaviour.

  @id:quiet-pull-requests-cost-nothing @unit
  Scenario: Forty quiet pull requests cost only their first read in an hour
    Given 40 open pull requests of live tasks in 4 repositories, 10 in each, every one with finished checks and 15 of them presented and waiting for a merge
    When the daemon runs for one hour, GitHub answers every conditional request 304 and the apps keep showing the details
    Then the daemon spent exactly 8 calls on GitHub, the first grouped read and the first listing, which gives its ETag, of each repository
    And every conditional request after them is answered 304 and counted apart
    And no pull request cost more than 2 calls in that hour

  @id:a-change-reads-its-repository-once @unit
  Scenario Outline: A change reads its repository once and nothing else
    Given 10 quiet open pull requests in "owner/site" and 10 in "owner/app", all read
    When <change>
    Then the daemon spends exactly 1 call on GitHub, the grouped read of "owner/site"
    And the PR watcher, the merger, the merge verdicts and the details of each pull request show what that read brought without another call

    Examples:
      | change                                                       |
      | a commit is pushed to "owner/site#3" and its listing changes |
      | a comment is added to "owner/site#3" and its listing changes |
      | "owner/site#3" is presented as a task's delivery             |

  @id:a-merge-rereads-the-siblings-once @unit
  Scenario: A pull request merged on GitHub makes the other open ones of its repository be read once together
    Given 10 quiet open pull requests in "owner/site" and 10 in "owner/app", all read
    When "owner/site#3" is merged on GitHub
    Then the daemon spends exactly 1 call on GitHub, the grouped read of "owner/site"
    And "owner/site#3" is recorded as merged and the other 9 as GitHub now reports their mergeability
    And "owner/app" is not read

  @id:running-checks-are-followed-until-they-finish @unit
  Scenario: Only a pull request whose checks are running has its check runs asked about
    Given "owner/site#3" has checks still running and "owner/site#4" has finished checks
    When the checks of "owner/site#3" finish on GitHub
    Then the daemon asked about the check runs of the head of "owner/site#3" with the ETag of the last answer, and never about those of "owner/site#4"
    And the finish of the checks makes exactly 1 grouped read of "owner/site"
    And after it the daemon asks no more about the check runs of "owner/site#3"

  @id:pending-commit-statuses-are-followed @unit
  Scenario: A commit status that is still pending is asked about too
    Given "owner/site#3" has no check runs and one commit status pending on its head
    When that status becomes a success on GitHub and the listing of "owner/site" does not change
    Then the daemon asked about the commit statuses of that head with the ETag of the last answer
    And the change makes exactly 1 grouped read of "owner/site"
    And after it the daemon asks no more about the commit statuses of "owner/site#3"

  @id:github-sets-the-pace @unit
  Scenario: The next conditional request waits the time GitHub asked for
    Given GitHub answered a conditional request for "owner/site" with an X-Poll-Interval of 90 seconds
    When the daemon would ask again for "owner/site"
    Then it asks no sooner than 90 seconds after that answer
    And when GitHub gives no X-Poll-Interval the daemon asks no sooner than 60 seconds after the answer

  @id:the-merger-uses-the-snapshot @unit
  Scenario: The merger decides from the snapshot and calls GitHub only to act
    Given a presented pull request "owner/site#7" whose merge was authorized, with checks that finished and a snapshot of it
    When the merger looks at it 20 times while nothing changes on GitHub
    Then the merger spends no call on reading "owner/site#7"
    And when its checks are all green the merge is the only call it makes

  @id:repository-rules-are-asked-once @unit
  Scenario: The rules of a repository's branch are asked once, not on every look
    Given 3 authorized pull requests into "main" of "owner/site", each looked at by the merger 20 times
    When the merger decides about each of them
    Then the required checks, the checks the account may bypass and the default branch of "owner/site" were each asked for once in total

  @id:a-failed-signal-is-not-a-change @unit
  Scenario: A conditional request that fails changes nothing
    Given 10 quiet open pull requests in "owner/site", all read
    When the conditional request for "owner/site" is answered with an HTTP 502
    Then no grouped read of "owner/site" is made and no pull request is recorded as changed
    And the next conditional request goes out at its usual pace

  @id:start-and-limit-end-read-once @unit
  Scenario Outline: A restart and the end of a rate limit each read every repository once
    Given 10 open pull requests in "owner/site" and 10 in "owner/app"
    When <moment>
    Then the daemon spends exactly 2 calls on GitHub, one grouped read per repository

    Examples:
      | moment                                                         |
      | the daemon starts                                              |
      | GitHub's rate limit ends after holding the reads of the daemon |

  @id:no-signal-while-limited @unit
  Scenario: Nothing is asked of GitHub while a rate limit holds the calls
    Given GitHub's rate limit holds the calls of the daemon for 10 minutes
    When the daemon would ask conditional requests for 4 repositories
    Then it makes no request to GitHub until the limit ends

  @id:hourly-line-counts-not-modified-apart @unit
  Scenario: The hourly line counts the answers that cost nothing apart
    Given in the last hour the daemon spent 5 calls (4 by the PR watcher and 1 by the merger) and got 36 conditional answers 304, with 40 pull requests followed
    When the hour ends
    Then the daemon log has one line "GitHub calls in the last hour: 5 (PR watcher 4, merger 1), 36 more answered 304 at no cost; 40 pull requests followed, 0.1 calls per pull request"
