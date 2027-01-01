@spec:task-screens.pull-request-rows
@decision:task-screens-name-things-by-title @bazel
Feature: A pull request in the detail shows its title and its state
  Each pull request of a task in the detail is one row with its number and title, and a badge with
  the same state its own view shows. Its branches are not on the row. The section "Pull requests"
  lists only the pull requests of the task itself. The pull requests of the tasks it is stacked with,
  in merge order, go in a separate collapsed section that names the task that owns each one.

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
      | open and ready to merge | Listo para merge |

  Scenario Outline: The row shows the state the view of the pull request shows
    Given a task with the pull request #693 that is <state>
    When its detail and the view of the pull request are shown in Spanish
    Then the row has the badge "<shown>"
    And the "Estado" of the pull request's own view reads "<shown>"

    Examples:
      | state                                | shown                |
      | merged                               | Mergeado             |
      | closed                               | Cerrado              |
      | a draft                              | Borrador             |
      | open with a failing check            | Checks fallando      |
      | open with a running check            | Checks en marcha     |
      | open with conflicts                  | Conflictos           |
      | blocked by GitHub                    | Bloqueado en GitHub  |
      | open and ready to merge              | Listo para merge     |
      | open and not read from its host yet  | Consultando GitHub…  |

  @id:title-not-read-yet
  Scenario: A pull request whose title Alondra has not read yet
    Given a task with the pull request #693, merged, whose details were not read from its host yet
    When its detail is shown in Spanish
    Then its row reads "PR #693"
    And the row has the badge "Mergeado"

  @id:only-its-own-pull-requests
  Scenario: The pull requests section lists only the pull requests of the task
    Given the task "Split the parser" has the pull request #690 titled "Move the lexer"
    And the task "Fix the crash on launch" stacks on it and has the pull request #693
    And the task "Add the formatter" stacks on "Fix the crash on launch" and has the pull request #695
    When the detail of "Fix the crash on launch" is shown in Spanish
    Then its rows in "Solicitudes de cambios" are only "PR #693"

  @id:other-task-in-the-stack
  Scenario: The pull requests of the stack are in their own collapsed section naming their task
    Given the task "Split the parser" has the pull request #690 titled "Move the lexer"
    And the task "Fix the crash on launch" stacks on it and has the pull request #693
    And the task "Add the formatter" stacks on "Fix the crash on launch" and has the pull request #695
    When the detail of "Fix the crash on launch" is shown in Spanish
    Then the section "Solicitudes de cambios relacionadas" is collapsed
    And its rows are, in merge order, "PR #690 · Move the lexer" and "PR #695"
    And the row of #690 has the subtitle "Split the parser"
    And the row of #695 has the subtitle "Add the formatter"

  @id:no-related-section-without-neighbours
  Scenario: A task with no pull requests in its stack has no related section
    Given a task with the pull request #693 that is stacked with no other task
    When its detail is shown in Spanish
    Then the detail has no section "Solicitudes de cambios relacionadas"
