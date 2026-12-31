@spec:failure-review.window @bazel
@decision:the-runs-say-where-a-review-starts
Feature: A review starts where the one before it ended
  The agent of a scheduled task that lists setbacks without a date gets those since the run before
  its own, up to its own. It also gets the earlier reviews of the schedule, to know what was already
  proposed and what became of it.

  Scenario Outline: Where the period starts
    Given a schedule of "shop" whose run started on 2026-12-14 at 09:00 UTC
    And <before>
    When the agent of that run lists the setbacks without a date
    Then the period goes from "<since>" until "2026-12-14T09:00:00Z", and the answer says both

    Examples:
      | before                                                                         | since                |
      | no run before it                                                               | 2026-11-14T09:00:00Z |
      | a run of 2026-12-07 at 09:00 whose task is done                                | 2026-12-07T09:00:00Z |
      | a run of 2026-12-07 at 09:00 whose task still waits for the user               | 2026-12-07T09:00:00Z |
      | a run of 2026-11-30 whose task is done and one of 2026-12-07 that never started | 2026-11-30T09:00:00Z |
      | a run of 2026-11-30 whose task is done and one of 2026-12-07 that was cancelled | 2026-11-30T09:00:00Z |
      | a run of 2026-12-07 made when the schedule was of the project "blog"           | 2026-11-14T09:00:00Z |

  Scenario: Another schedule of the project does not move the start
    Given a schedule of "shop" with a run of 2026-12-07 at 09:00 UTC and another schedule of "shop" with a run of 2026-12-13
    When the agent of a run of the first, started on 2026-12-14 at 09:00 UTC, lists the setbacks without a date
    Then the period starts on "2026-12-07T09:00:00Z"

  Scenario: The list says what became of the earlier reviews
    Given a schedule with three earlier runs: one whose pull request "acme/shop#41" merged, one whose pull request "acme/shop#52" was closed without merging and one that found nothing
    When the agent of its next run lists the setbacks without a date
    Then the first page names the 3 earlier reviews, the newest first, each with its task, its date and how it ended
    And the first two give their pull request as "merged" and "closed" and the reference of their delivery

  Scenario: At most the last 20 reviews are named
    Given a schedule with 25 earlier runs
    When the agent of its next run lists the setbacks without a date
    Then the first page names the 20 newest

  Scenario: A review still open is named without a reference
    Given a schedule whose earlier run has a task that waits for the user with the open pull request "acme/shop#60"
    When the agent of its next run lists the setbacks without a date
    Then that review has the state "open" and its pull request, and no reference to open
