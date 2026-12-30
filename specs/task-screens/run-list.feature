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

  @id:names-the-cost
  Scenario: An execution says what it cost
    Given a task in stages whose first execution ran on Claude's Sonnet and cost 3.12 dollars
    When its detail is shown in English
    Then the line of the first execution reads "Sonnet · Claude · $3.12"

  @id:latest-twelve
  Scenario: Only the latest twelve executions are listed
    Given a task in stages with 13 executions
    When its detail is shown
    Then it lists the executions 2 to 13, each with its own number
