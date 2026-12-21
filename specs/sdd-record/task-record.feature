@spec:sdd-record.task-record
@decision:sdd-records-are-kept-forever
Feature: One lasting record per ended task
  Once a task ends, done or cancelled, Alondra writes one record of it that is never pruned: whether
  it had specs and at what level, whether it went in stages, when it was created, first delivered
  and done, how many validation rounds it took, how many unmet validations were found before its
  first final delivery, how many changes of its specs were asked and approved, how many times its
  delivery was sent back by the user or a reviewer, whether it was reopened, and how many later
  tasks were marked as fixing it. Only facts Alondra recorded go in: a figure it does not have is
  empty, never zero.

  @id:spec-level @unit
  Scenario Outline: The record says the specs a task ended with
    Given a task that ended <with>
    When its record is read
    Then its field "specs" is "<specs>"

    Examples:
      | with                                         | specs    |
      | in a project without specs                   | no_specs |
      | in a project with specs, no specs proposed   | no_specs |
      | with a plan approved at level none           | none     |
      | with a plan approved at level light          | light    |
      | with a plan approved at level full           | full     |

  @id:times @unit
  Scenario: The record keeps the times to the first delivery and to the end
    Given a task created at 10:00 that presented its first final result at 12:30 and became done at 13:15
    When its record is read
    Then "created_at", "first_delivery_at" and "done_at" hold those three times
    And "minutes_to_delivery" is 150
    And "minutes_to_done" is 195

  @id:never-delivered @unit
  Scenario: A task cancelled before any delivery has no delivery time
    Given a task created at 10:00 and cancelled at 11:00 without a final result
    When its record is read
    Then "outcome" is "cancelled"
    And "first_delivery_at" and "minutes_to_delivery" are null

  @id:validation-and-caught @unit
  Scenario: The record counts validation rounds and what they caught before the first delivery
    Given a task with approved specs whose first round recorded 2 unmet validations and was sent back
    And whose second round met every validation and was delivered
    When its record is read
    Then "validation_rounds" is 2
    And "unmet_before_delivery" is 2

  @id:amendments-and-rejections @unit
  Scenario: The record counts spec changes and sent-back deliveries
    Given a task whose implementer asked 2 changes of its specs and the user approved 1
    And whose final result the user sent back once with changes and a reviewer once with changes requested
    When its record is read
    Then "amendments_requested" is 2 and "amendments_approved" is 1
    And "delivery_rejections" is 1 and "reviewer_changes" is 1

  @id:reopened-updates @unit
  Scenario: A task reopened after it ended gets its record updated when it ends again
    Given a task whose record says "reopened" 0 and "done_at" 13:15
    When the task is reopened and becomes done again at 16:00
    Then it still has one record
    And "reopened" is 1 and "done_at" is 16:00

  @id:written-once @unit
  Scenario: Writing the record of the same ending twice leaves one record
    Given a task that became done
    When Alondra restarts while writing its record and writes it again
    Then the task has exactly one record, equal to the one written without the restart

  @id:kept-after-metrics-prune @unit
  Scenario: The record outlives the pruning of the other metrics
    Given a task that ended 120 days ago
    When the metrics older than 90 days have been pruned
    Then the task's record, with its stages, is still read whole

  @id:backfill @unit
  Scenario: Tasks that ended before the record existed get one from what is still stored
    Given a task that ended 2 days before the update that adds the record, with its usage still stored
    And a task that ended 30 days before it, whose usage per session was already pruned
    When Alondra starts after the update
    Then both tasks have a record
    And the first has the cost of each of its stages
    And the second has its cost per model and its stages' "cost_usd" are null
