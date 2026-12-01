@spec:spec-reading.boundary
@decision:component-boundaries
Feature: What the service's reading of specs may reach
  The service reads a task's commits with git for the spec engine and hands
  it their files and their hashes. It uses the engine and no other component.

  @id:depends-only-on-the-spec-engine @boundary:dependencies @judged
  Scenario: Reading specs depends only on the spec engine
    Given the boundary of "spec-reading"
    When the components it depends on are listed
    Then the list is exactly "spec-engine"
