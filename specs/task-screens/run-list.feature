@spec:task-screens.run-list
@decision:account-usage/a-screen-treats-every-provider-alike @bazel
Feature: The executions of a task name the provider of each one
  The detail of a task that goes in stages lists its latest executions, each with its model, the
  provider it ran on and the cost. The provider is named on every line, whichever it is: no
  provider is left out because it is the usual one. When the execution ran on a named account,
  the account follows the provider.

  @id:names-the-provider
  Scenario Outline: An execution with no recorded account still names its provider
    Given a task in stages whose first execution ran on a <provider> model with no recorded account
    When its detail is shown
    Then the line of the first execution has the model's name followed by " · <provider>"

    Examples:
      | provider    |
      | Claude      |
      | Codex       |
      | Antigravity |

  @id:names-the-account
  Scenario Outline: An execution on a named account says which
    Given a task in stages whose first execution ran on <provider> with the account "Trabajo"
    When its detail is shown
    Then the line of the first execution has the model's name followed by " · <provider> · Trabajo"

    Examples:
      | provider    |
      | Claude      |
      | Codex       |
      | Antigravity |

  @id:ends-with-the-cost
  Scenario: An execution whose cost is known ends its line with it
    Given a task in stages whose first execution ran on a Claude model with the account "Trabajo" and cost 3.12 dollars
    When its detail is shown in English
    Then the line of the first execution is the model's name followed by " · Claude · Trabajo · $3.12"

  @id:lists-the-latest-twelve
  Scenario: Only the latest 12 executions are listed, each with its own number
    Given a task in stages with 13 executions
    When its detail is shown
    Then it lists 12 executions, numbered from 2 to 13 in that order
