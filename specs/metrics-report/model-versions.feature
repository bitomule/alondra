@spec:metrics-report.model-versions
Feature: The report compares exact versions of a model
  A task counts under the exact model that wrote most of its output tokens, not under the name it
  was launched with: "opus" is another model after each update of Claude Code. The small helpers a
  node runs on another model do not move the task to that model, and their spend stays in its cost.
  A task whose sessions were never measured keeps the name it was launched with and says that its
  version was not recorded; it is never counted as a version nobody measured. The report can keep
  to one version or to all those of a family, and set one version beside another over the same
  period. The ids stored for each task do not change.

  @id:grouped-by-exact-version @unit
  Scenario: Tasks launched with the same name are split by the version that did the work
    Given a task launched with "opus" at high effort whose sessions wrote 900000 output tokens on "claude-opus-5-6" and 20000 on "claude-haiku-5-5"
    And a task launched with "claude/opus" at high effort whose sessions wrote 500000 output tokens on "claude-opus-5-5"
    When the report of a period that holds both is read in Spanish
    Then its rows by model are "Opus 5.5 · Alto" and "Opus 5.6 · Alto", with 1 task each
    And in the JSON of "alondra metrics" their "name" is "claude-opus-5-5" and "claude-opus-5-6"
    And the cost of the row "Opus 5.6 · Alto" includes what "claude-haiku-5-5" spent on its task

  @id:version-not-recorded @unit
  Scenario Outline: A task with no measured session says its version was not recorded
    Given a task launched with "<launched>" with no measured session and no effort known
    When the report is read
    Then its row by model reads "<english>" in English and "<spanish>" in Spanish

    Examples:
      | launched          | english                       | spanish                        |
      | claude/opus       | Opus (version not recorded)   | Opus (versión sin registrar)   |
      | sonnet            | Sonnet (version not recorded) | Sonnet (versión sin registrar) |
      | codex/gpt-6.1-sol | GPT-6.1 Sol                   | GPT-6.1 Sol                    |

  @id:only-one-model @unit
  Scenario Outline: The report keeps to one version or to a whole family
    Given one ended task on "claude-opus-5-5", one on "claude-opus-5-6", one launched with "opus" with no measured session, and one on "claude-sonnet-5-6"
    When "alondra metrics --model <asked>" is run
    Then the report counts <tasks> tasks

    Examples:
      | asked           | tasks |
      | claude-opus-5-6 | 1     |
      | "Opus 5.6"      | 1     |
      | opus            | 3     |

  @id:one-version-beside-another @unit
  Scenario: One version is set beside another over the same period
    Given in the last 30 days the tasks on "claude-opus-5-6" cost 2 dollars each on average and those on "claude-opus-5-5" cost 4 dollars
    When "alondra metrics --period 30d --model claude-opus-5-6 --compare model:claude-opus-5-5" is run in Spanish
    Then the cost per task reads "2,00 $ · Opus 5.5: 4,00 $ (-50 %)"
    And in English it reads "$2.00 · Opus 5.5: $4.00 (-50%)"
    And the tokens per merged task, the time per task and the share done with no rework are set beside those of "Opus 5.5" the same way
    And both sides cover the same 30 days

  @id:either-side-of-a-date @unit
  Scenario: A family is compared on either side of a date
    Given 3 tasks on "claude-opus-5-5" ended in the 2 days before 2026-12-21 and 2 tasks on "claude-opus-5-6" ended in the 2 days from it
    When "alondra metrics --model opus --compare date:2026-12-21" is run at the end of 2026-12-22
    Then the report counts 2 tasks, beside 3 before

  @id:version-outlives-the-task-row @unit
  Scenario: The version is kept when old tasks are added up by week
    Given a task on "claude-opus-5-6" launched with "opus" that ended 91 days ago
    And a week saved by an earlier release under the model "opus"
    When old tasks are added into their week and the report of all time is read in Spanish
    Then the task is counted in the row "Opus 5.6"
    And the tasks of the week saved earlier are counted in the row "Opus (versión sin registrar)"
