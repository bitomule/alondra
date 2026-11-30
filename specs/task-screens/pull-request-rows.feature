@spec:task-screens.pull-request-rows
@decision:task-screens-name-things-by-title
Feature: A pull request in the detail shows its title and its state
  Each pull request in the detail of a task is one row with its number and title, and a badge with
  the same state its own view shows. Its branches are not on the row. Rows go in merge order, and a
  pull request of another task in the same stack names that task by its title.

  @id:title-and-state
  Scenario Outline: The row shows the title and the state of the pull request
    Given a task with the pull request #693 titled "Fix the crash on launch" that is <state>
    When its detail is shown in Spanish
    Then its row in "Solicitudes de cambios" reads "PR #693 · Fix the crash on launch"
    And the row has the badge "<badge>"
    And the row has no subtitle

    Examples:
      | state   | badge     |
      | merged  | Mergeado  |
      | closed  | Cerrado   |
      | a draft | Borrador  |

  @id:title-not-read-yet
  Scenario: A pull request whose title Alondra has not read yet
    Given a task with the pull request #693, merged, whose details were not read from its host yet
    When its detail is shown in Spanish
    Then its row reads "PR #693"
    And the row has the badge "Mergeado"

  @id:other-task-in-the-stack
  Scenario: A pull request of another task in the stack names that task
    Given the task "Split the parser" has the pull request #690 titled "Move the lexer"
    And the task "Fix the crash on launch" stacks on it and has the pull request #693
    When the detail of "Fix the crash on launch" is shown in Spanish
    Then its rows in "Solicitudes de cambios" are, in order, "PR #690 · Move the lexer" and "PR #693"
    And the row of #690 has the subtitle "Split the parser"
