@spec:metrics-report.estimated-costs
Feature: The totals include estimated costs and say how much they are
  The cost figures of the report count what Claude Code gives and what Alondra estimates for Codex
  and Antigravity together. A line under the figures says how much of the total is estimated, and
  each model with any estimated cost says so in its row. A task with no price stays out of the
  averages, as one with an unknown cost always has. The JSON of "alondra metrics" keeps its fields
  and gains the estimated part.

  @id:total-says-its-estimated-part @unit
  Scenario Outline: The total counts both and says which part is estimated
    Given tasks that ended this week and cost 380 dollars according to Claude Code, and others on Codex with estimates that add up to 120 dollars
    When the report is read in <language>
    Then the total cost reads "<total>"
    And its notice holds "<notice>"

    Examples:
      | language | total    | notice                                      |
      | English  | $500.00  | $120.00 of the cost is estimated by Alondra |
      | Spanish  | 500,00 $ | 120,00 $ del coste los ha estimado Alondra  |

  @id:nothing-estimated @unit
  Scenario: With nothing estimated the notice is as before
    Given a period whose tasks all have a cost given by Claude Code
    When the report is read in English
    Then its notice does not hold the words "estimated by Alondra"

  @id:averages-include-them @unit
  Scenario: The averages include estimated costs and leave out tasks with no price
    Given one task that cost 2 dollars according to Claude Code, one with an estimate of 4 dollars and one on a model with no price
    When the report is read in English
    Then the figure "Per task (average)" reads "$3.00"

  @id:model-row-is-marked @unit
  Scenario Outline: The row of a model with estimated costs says so
    Given 3 tasks on "codex/gpt-6.1-sol", 2 of them done with no rework, with estimates of 0.42 dollars each
    When its row by model is read in <language>
    Then it reads "<text>"

    Examples:
      | language | text                                                                |
      | English  | 3 tasks · 67% no rework · $0.42 per task on average, estimated      |
      | Spanish  | 3 tareas · 67 % sin retrabajo · 0,42 $ de media por tarea, estimado |

  @id:orchestrator-on-codex @unit
  Scenario: What the orchestrator spent on Codex is in the total
    Given a day kept by an earlier version where the orchestrator spent 1000000 input tokens on "gpt-6.1-sol" of Codex, at 2 dollars a million
    When the report of that day is read in English
    Then the total cost includes 2 dollars, and they count as estimated

  @id:kept-by-week @unit
  Scenario: The estimated part survives when old tasks are added up by week
    Given a task with an estimate of 3 dollars that ended 91 days ago, and a week saved by an earlier version
    When old tasks are added into their week and the report of all time is read
    Then the total includes those 3 dollars and they count as estimated
    And the cost of the week saved earlier is as it was, with nothing estimated

  @id:json-gains-a-field @unit
  Scenario: The JSON says the estimated part
    Given a period with a total cost of 500 dollars, 120 of them estimated
    When "alondra metrics --json" is run
    Then every field it had keeps its name, and "estimated_cost_micros" is 120000000
