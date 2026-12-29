@spec:sdd-record.query
Feature: Reading the records with alondra metrics specs
  `alondra metrics specs` prints the records of the period and two comparisons: tasks grouped by
  their specs (no specs, none, light, full), and tasks with approved specs grouped by the model of
  their implementer. Each group says how many tasks it holds, and every figure says whether it is a
  median or an average. With `--json` the same comes as JSON for any script to read. Each group
  also says whether it holds enough tasks to compare: 20 or more.

  @id:json-shape @bazel
  Scenario: The JSON has the tasks and both comparisons
    Given 3 ended tasks in the last 30 days, 1 without specs and 2 with full specs
    When `alondra metrics specs --period 30d --json` runs
    Then it prints an object with "period" "30d", "tasks" with 3 records and "comparison"
    And "comparison" has "by_specs" and "by_implementer_model"

  @id:group-figures @bazel
  Scenario: Every group carries the same figures
    When `alondra metrics specs --json` runs over any period with tasks
    Then every group has "group", "tasks", "enough", "cost_usd_median", "cost_usd_average", "tasks_with_cost", "minutes_to_delivery_median", "validation_rounds_average", "unmet_before_delivery_average", "amendments_requested_average", "delivery_rejections_average", "rework_share" and "clean_share"

  @id:shares @bazel
  Scenario: Rework and clean shares count tasks, not events
    Given 4 done tasks with full specs: one reopened, one with a later fix, one sent back once, one with none of those
    When the "full" group of "by_specs" is read
    Then "rework_share" is 0.5
    And "clean_share" is 0.25

  @id:unknown-cost-left-out @bazel
  Scenario: A task with unknown cost is left out of the cost figures only
    Given 2 done tasks with light specs, one costing 3.00 dollars and one whose cost is null
    When the "light" group of "by_specs" is read
    Then "tasks" is 2 and "tasks_with_cost" is 1
    And "cost_usd_median" is 3.00

  @id:by-implementer-model @bazel
  Scenario: Tasks with approved specs are compared by their implementer's model
    Given 2 done tasks with light specs implemented on sonnet and 1 with full specs implemented on opus
    And 1 done task without specs
    When "by_implementer_model" is read
    Then it has the group "sonnet" with "tasks" 2 and the group "opus" with "tasks" 1
    And the task without specs is in neither

  @id:enough @bazel
  Scenario Outline: A group says whether it holds enough tasks to compare
    When a group with <n> tasks
    Then its "enough" is <enough>

    Examples:
      | n  | enough |
      | 19 | false  |
      | 20 | true   |

  @id:empty @bazel
  Scenario: A period with no ended tasks answers with empty lists
    Given no task ended in the last 7 days
    When `alondra metrics specs --period 7d --json` runs
    Then "tasks" is an empty list and every comparison is an empty list
    And the command ends with status 0

  @id:readable-text @agent
  Scenario: Without --json the comparisons read as two tables
    Criteria: it prints the two comparisons as tables with one row per group, a median or average named in each column, and a line under a group that does not hold enough tasks
    When `alondra metrics specs` runs without --json
    Then it prints the two comparisons as tables with one row per group, a median or average named in each column, and a line under a group that does not hold enough tasks
