@spec:spec-reading.boundary
@decision:spec-engine/component-boundaries
@decision:spec-engine/every-changed-file-has-a-spec
Feature: What the service's reading of specs may reach
  The service reads a task's commits with git for the spec engine and hands
  it their files and their hashes. In a project Probata reads, it asks the spec
  commands which changed files no spec covers, so a delivery and "alondra spec
  validate" answer with the same code. It uses those two components and no other.

  @id:depends-only-on-the-engine-and-the-spec-commands @review
  Scenario: Reading specs depends only on the spec engine and the spec commands
    Criteria: the list is exactly "spec-cli" and "spec-engine"
    Given the boundary of "spec-reading"
    When the components it depends on are listed
    Then the list is exactly "spec-cli" and "spec-engine"
