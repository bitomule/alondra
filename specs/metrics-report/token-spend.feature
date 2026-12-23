@spec:metrics-report.token-spend
Feature: What the work spends in tokens and turns
  Four figures in the report's Summary show whether nodes spend fewer turns for the same work. Tokens
  per merged task counts every token a task's sessions read and wrote (input, output and cache) over
  the tasks that ended done with a merged pull request. Turns per validation round counts the turns
  of the validators' sessions over the rounds they ran. Turns per session is the median over the
  sessions that ended in the period, and the long sessions are those over 300 turns. All four are
  better when lower.

  @id:tokens-per-merged-task @unit
  Scenario Outline: Tokens per merged task
    Given three tasks ended done this week with a merged pull request, whose sessions spent 30, 60 and 90 million tokens
    And another task was cancelled after spending 50 million tokens
    When the report is read in <language>
    Then the figure "<label>" reads "<value>"

    Examples:
      | language | label                                  | value   |
      | English  | Tokens per merged task (average)       | 60.0M   |
      | Spanish  | Tokens por tarea fusionada (media)     | 60,0 M  |

  @id:turns-per-validation-round @unit
  Scenario Outline: Turns per validation round
    Given validators ran 4 rounds this week, in sessions of 20, 30, 40 and 110 turns
    When the report is read in <language>
    Then the figure "<label>" reads "<value>"

    Examples:
      | language | label                                  | value |
      | English  | Turns per validation round (average)   | 50    |
      | Spanish  | Turnos por ronda de validación (media) | 50    |

  @id:turns-per-session @unit
  Scenario Outline: Turns per session and long sessions
    Given five sessions ended this week with 40, 80, 120, 350 and 603 turns
    When the report is read in <language>
    Then the figure "<median label>" reads "120"
    And the figure "<long label>" reads "2"

    Examples:
      | language | median label                  | long label                          |
      | English  | Turns per session (median)    | Sessions over 300 turns             |
      | Spanish  | Turnos por sesión (mediana)   | Sesiones de más de 300 turnos       |

  @id:nothing-to-count @unit
  Scenario: A week with nothing to count shows a dash
    Given no task ended with a merged pull request and no validation round ran this week
    When the report is read in English
    Then the figures "Tokens per merged task (average)" and "Turns per validation round (average)" read "—"
