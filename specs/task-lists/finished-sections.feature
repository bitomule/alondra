@spec:task-lists.finished-sections
@decision:finished-section-holds-delivered-work
Feature: Ended work in two folded groups, newest first
  Ended requests are split in two groups of the Tasks list. Delivered holds every request with
  at least one delivered task; Cancelled holds the requests whose ended tasks were all cancelled
  and the ones withdrawn before they had a task. Both come folded with their count, and open 20
  requests at a time. Each group lists first the request that ended last, a request ending when
  its last task ended, and each row shows that moment.

  @id:two-folded-groups @bazel
  Scenario: Delivered and Cancelled come folded after Active
    Given the ended requests
      | request | tasks                |
      | r-a     | delivered            |
      | r-b     | cancelled            |
      | r-c     | delivered, cancelled |
      | r-d     | cancelled, cancelled |
    When the view "tasks" is built in English
    Then its sections are "scheduled", "active", "finished" and "cancelled", in that order
    And "finished" is titled "Delivered", counts 2, is folded, holds no rows and has the more key "tasks?section=finished&after=0" with 2 remaining
    And "cancelled" is titled "Cancelled", counts 2, is folded, holds no rows and has the more key "tasks?section=cancelled&after=0" with 2 remaining

  @id:titles-in-spanish @bazel
  Scenario: The two groups in Spanish
    Given one delivered and one cancelled request
    When the view "tasks" is built in Spanish
    Then "finished" is titled "Entregadas" and "cancelled" is titled "Canceladas"

  @id:group-of-a-request @bazel
  Scenario Outline: A request goes to Delivered when one of its ended tasks was delivered
    Given a request with <tasks>
    When the views "tasks?section=finished&after=0" and "tasks?section=cancelled&after=0" are built
    Then its ended work is listed only in "<section>"

    Examples:
      | tasks                                 | section   |
      | one delivered task                    | finished  |
      | one delivered and two cancelled tasks | finished  |
      | two cancelled tasks                   | cancelled |
      | no task, withdrawn                    | cancelled |
      | a running task and a delivered one    | finished  |
      | a running task and a cancelled one    | cancelled |

  @id:newest-ended-first @bazel
  Scenario: Each group lists the request that ended last first
    Given the delivered requests
      | request | asked            | last task ended  |
      | r-old   | 2026-11-04 09:00 | 2026-11-29 18:00 |
      | r-mid   | 2026-11-28 08:00 | 2026-11-28 10:00 |
      | r-new   | 2026-11-29 07:00 | 2026-11-29 09:00 |
    When the view "tasks?section=finished&after=0" is built
    Then its request rows are r-old, r-new and r-mid, in that order

  @id:ended-is-the-last-task @bazel
  Scenario: A request ends when its last task ends, and its row shows that moment
    Given a delivered request asked at 2026-11-20 10:00 whose tasks ended at 2026-11-29 10:00 and 2026-11-29 12:00
    When the view "tasks?section=finished&after=0" is built
    Then the request's row carries the relative time 2026-11-29 12:00

  @id:no-recorded-end @bazel
  Scenario: A request with no recorded end goes by when it was asked
    Given a delivered request "r-x" asked at 2026-11-10 10:00 whose tasks have no recorded state change
    And a delivered request "r-y" whose last task ended at 2026-11-09 10:00
    When the view "tasks?section=finished&after=0" is built
    Then "r-x" is listed before "r-y"
    And the row of "r-x" carries the relative time 2026-11-10 10:00

  @id:same-moment-by-id @bazel
  Scenario: Requests that ended at the same moment go by their id
    Given the delivered requests "r-b" and "r-a", both ended at 2026-11-29 12:00
    When the view "tasks?section=finished&after=0" is built
    Then "r-a" is listed before "r-b"

  @id:pages-of-twenty @bazel
  Scenario Outline: Each group opens 20 requests at a time
    Given 45 requests in "<section>"
    When the view "tasks?section=<section>&after=<after>" is built
    Then it lists the requests <first> to <last> of that group, counted from the one that ended last
    And its more key is <more>

    Examples:
      | section   | after | first | last | more                                                |
      | finished  | 0     | 1     | 20   | "tasks?section=finished&after=20" with 25 remaining |
      | finished  | 40    | 41    | 45   | absent                                              |
      | cancelled | 20    | 21    | 40   | "tasks?section=cancelled&after=40" with 5 remaining |

  @id:unknown-group @bazel
  Scenario: A page of a group that does not exist is refused
    When the view "tasks?section=delivered&after=0" is asked
    Then it is refused as an invalid view key

  @id:clear-from-either-group @bazel
  Scenario: Clearing ended work is offered from either group
    Given one delivered and one cancelled request, and clearing ended work is allowed
    When the view "tasks" is built
    Then the headers of "finished" and "cancelled" each hold the action "clear_completed"

  @id:page-within-budget @speed
  Scenario: The heaviest page fits the view budget on every client
    Given 20 delivered requests of 15 tasks each, every title 200 characters long
    When the view "tasks?section=finished&after=0" is built for the terminal, the iPhone and the Mac
    Then each encoded view is at most 761856 bytes

  @id:clients-show-both-groups @capture
  Scenario: The terminal, the iPhone and the Mac show Delivered and Cancelled, newest at the top
    Evidence: docs/captures/task-lists/*.png
    Criteria: each shows the two folded groups with their counts
    Criteria: Delivered lists at the top the request that ended last, with its end time
    Given a daemon with delivered and cancelled requests that ended on different days
    When Tasks is opened in the terminal, the iPhone and the Mac, and Delivered is opened
    Then each shows the two folded groups with their counts
    And Delivered lists at the top the request that ended last, with its end time
