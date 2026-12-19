@spec:spec-summaries.boundary
@decision:spec-cards-speak-plainly
Feature: What the plain summaries of specs may reach
  The summary of a change to specs is a value the domain checks and the cards draw. Reading the
  views of a task's specs goes through the spec engine, never through a parser of its own.

  @id:depends-on-engine-and-flow @boundary:dependencies
  Scenario: The summaries depend on the spec engine and the task flow
    Given the boundary of "spec-summaries"
    When the components it depends on are listed
    Then they are exactly "spec-engine" and "task-flow"
