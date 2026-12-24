@spec:metrics-report.figures
Feature: How a figure and its change read
  A figure that is a share moves in points, never in a percentage of a percentage. Every figure
  that spreads over tasks, sessions, PRs or lines says whether it is an average or a median. In
  Spanish, token counts stay in millions however large they are. The JSON of `alondra metrics`
  keeps its fields and numbers as they are: only the words change.

  @id:share-moves-in-points @unit
  Scenario Outline: A share's change is the difference of the two figures as shown, in points
    Given the share "Done with no rework" is <now> in this period and <before> in the one before
    When the report is read in <language>
    Then the figure reads "<text>"

    Examples:
      | now  | before | language | text                              |
      | 89.0 | 100.0  | Spanish  | 89 % · antes 100 % (-11 puntos)   |
      | 89.0 | 100.0  | English  | 89% · before 100% (-11 points)    |
      | 51.0 | 50.0   | Spanish  | 51 % · antes 50 % (+1 punto)      |
      | 51.0 | 50.0   | English  | 51% · before 50% (+1 point)       |
      | 20.6 | 10.4   | English  | 21% · before 10% (+11 points)     |
      | 50.2 | 49.8   | Spanish  | 50 % · antes 50 %                 |
      | 30.0 | 0.0    | English  | 30% · before 0% (+30 points)      |

  @id:other-units-move-in-percent @unit
  Scenario: Every other unit keeps its change as a percentage of the figure before
    Given the cost per task is 2 dollars in this period and 4 dollars in the one before
    When the report is read in Spanish
    Then the figure reads "2,00 $ · antes 4,00 $ (-50 %)"

  @id:average-or-median @unit
  Scenario Outline: A spread figure says whether it is an average or a median
    When the label of "<figure>" is read
    Then in English it is "<english>"
    And in Spanish it is "<spanish>"

    Examples:
      | figure                   | english                                  | spanish                                    |
      | change rounds            | Change rounds per task (average)         | Rondas de cambios por tarea (media)        |
      | your interventions       | Your interventions per task (average)    | Intervenciones tuyas por tarea (media)     |
      | cost per task            | Per task (average)                       | Por tarea (media)                          |
      | median cost per task     | Per task (median)                        | Por tarea (mediana)                        |
      | cost per merged PR       | Per merged PR (average)                  | Por PR fusionado (media)                   |
      | cost per changed line    | Per changed line (average)               | Por línea cambiada (media)                 |
      | cost per session         | Per session (average)                    | Por sesión (media)                         |
      | steps per task           | Steps per task (average)                 | Pasos por tarea (media)                    |
      | median steps per task    | Steps per task (median)                  | Pasos por tarea (mediana)                  |
      | time per task            | Time per task (median)                   | Tiempo por tarea (mediana)                 |
      | working time             | Working, per task (average)              | Trabajando, por tarea (media)              |
      | time waiting for you     | Waiting for you, per task (average)      | Esperando por ti, por tarea (media)        |
      | time queued              | Queued, per task (average)               | En cola, por tarea (media)                 |
      | time blocked             | Blocked, per task (average)              | Bloqueada, por tarea (media)               |

  @id:group-row-says-average @unit
  Scenario: A row by model or project says its cost per task is an average
    Given a group of 3 tasks, 2 of them done with no rework, at 0.42 dollars per task
    When its row is read
    Then in Spanish it reads "3 tareas · 67 % sin retrabajo · 0,42 $ de media por tarea"
    And in English it reads "3 tasks · 67% no rework · $0.42 per task on average"

  @id:tokens-in-millions @unit
  Scenario Outline: Token counts of a thousand million and more
    Given <tokens> input tokens
    When they are read in <language>
    Then they read "<text>"

    Examples:
      | tokens       | language | text     |
      | 7300000      | Spanish  | 7,3 M    |
      | 999960000    | Spanish  | 1000 M   |
      | 1000000000   | Spanish  | 1000 M   |
      | 7300000000   | Spanish  | 7300 M   |
      | 12300000000  | Spanish  | 12.300 M |
      | 1234000000000 | Spanish | 1.234.000 M |
      | 7300000000   | English  | 7.30 B   |
