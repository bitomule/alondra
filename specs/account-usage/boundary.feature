@spec:account-usage.boundary
@decision:component-boundaries
Feature: What the account usage readouts may reach
  The readouts only word and draw what Alondra already measured. They take no part in
  choosing an account, starting work or raising a card.

  @id:depends-on-no-component @boundary:dependencies
  Scenario: The account usage readouts depend on no other component
    Given the boundary of "account-usage"
    When the components it depends on are listed
    Then the list is empty
