@spec:accounts.alone
Feature: The accounts of the example repository

  @id:uses-nothing @boundary:dependencies
  Scenario: The accounts use no other component
    Given the boundary of "accounts"
    When it is read
    Then its "depends_on" list is empty
