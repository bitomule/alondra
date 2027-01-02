@spec:spec-summaries.captures
@decision:what-the-user-decides-opens-with-a-summary
Feature: A plan, a result and its specs open with a summary that reads well
  The same invented plan, result and specs are drawn in the three apps by their tests.

  @id:reads-well @bazel
  Scenario: Every app draws the summary first in a plan, in its specs and in a result
    Given an invented plan with specs, a plan without specs and a final result, each with a table or a diagram
    When each is drawn in the terminal, on the iPhone and on the Mac
    Then the result, the plan with specs and its specs open with what changes, then its table and its diagram, drawn, and then why
    And the plan without specs opens with what changes and why, and then its diagram, drawn
    And each text outside a diagram is whole
