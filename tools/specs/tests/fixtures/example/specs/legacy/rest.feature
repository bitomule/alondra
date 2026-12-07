@spec:legacy.rest
Feature: The rest of the example repository

  @id:names-nothing @boundary:dependencies
  Scenario: The rest names no component
    Given the boundary of "legacy"
    When it is read
    Then its "depends_on" list is empty
