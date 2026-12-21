@spec:task-screens.run-list
@decision:account-usage/a-screen-treats-every-provider-alike
Feature: The executions of a task name the provider of each one
  The detail of a task that goes in stages lists its latest executions, each with its model, the
  provider it ran on and the cost. The provider is named on every line, whichever it is: no
  provider is left out because it is the usual one. When the execution ran on a named account,
  the account follows the provider.

  @id:names-the-provider @unit
  Scenario Outline: An execution with no recorded account still names its provider
    Given a task in stages whose first execution ran on a <provider> model with no recorded account
    When its detail is shown
    Then the line of the first execution has the model's name followed by " · <provider>"

    Examples:
      | provider    |
      | Claude      |
      | Codex       |
      | Antigravity |

  @id:names-the-account @unit
  Scenario Outline: An execution on a named account says which
    Given a task in stages whose first execution ran on <provider> with the account "Trabajo"
    When its detail is shown
    Then the line of the first execution has the model's name followed by " · <provider> · Trabajo"

    Examples:
      | provider    |
      | Claude      |
      | Codex       |
      | Antigravity |
