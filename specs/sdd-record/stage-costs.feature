@spec:sdd-record.stage-costs
@decision:sdd-records-are-kept-forever
Feature: Model, effort and cost of each stage of a task
  A task's record holds one entry per role it ran with: author, implementer and validator for a
  task in stages, a single entry for a task without them. Each says the model, the reasoning effort
  and the provider it ran with, how many agents ran in that role, the tokens of each kind and the
  cost in dollars, so the cost of an implementer can be compared with the cost of an author or a
  validator, and Sonnet with Opus.

  @id:one-entry-per-role @unit
  Scenario: A task in stages has one entry per role
    Given a task in stages whose author ran on opus at effort high
    And whose implementer ran twice on sonnet at effort medium, costing 1.20 and 0.80 dollars
    And whose validator ran once on sonnet at effort medium, costing 0.40 dollars
    When its record is read
    Then "stages" has the entries "author", "implementer" and "validator" in that order
    And the "implementer" entry has "model" "sonnet", "effort" "medium", "runs" 2 and "cost_usd" 2.00
    And the record's "cost_usd" is the sum of its three entries

  @id:single-role @unit
  Scenario: A task without stages has one entry
    Given a task without stages that ran on opus
    When its record is read
    Then "stages" has the single entry "single" with "model" "opus"

  @id:same-model-stays-apart @unit
  Scenario: Two roles on the same model keep their own figures
    Given a task in stages whose implementer and validator both ran on sonnet, costing 2.00 and 0.40 dollars
    When its record is read
    Then the "implementer" entry has "cost_usd" 2.00 and the "validator" entry 0.40

  @id:mixed-models-in-a-role @unit
  Scenario: A role that ran on two models says so
    Given a task whose implementer ran once on sonnet and once on opus
    When its record is read
    Then the "implementer" entry has "model" "mixed" and lists "sonnet" and "opus" with each one's cost

  @id:tokens @unit
  Scenario: Each entry keeps the four kinds of tokens
    When the record of any task with usage is read
    Then each entry of "stages" has "tokens" with "input", "output", "cache_read" and "cache_write"
