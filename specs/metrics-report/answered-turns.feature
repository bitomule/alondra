@spec:metrics-report.answered-turns
Feature: What an answer to the user costs before its task works again
  Three figures in the report's Summary show whether a task the user answered goes back to work
  without waiting and without losing its prompt cache. Answers counts the user's answers to a
  task's questions, permissions and plans in the period. Wait after an answer is the median time
  from the answer to the task's next turn starting. Cold resumes after an answer counts the answers
  whose first request to the model wrote more to the prompt cache than it read from it, whether its
  session went on in a live process or in a new one. Lower is better for the last two.

  @id:wait-after-an-answer @unit
  Scenario Outline: The median wait from an answer to the next turn
    Given the user answered three tasks this week, which started their next turn 1, 4 and 30 minutes later
    When the report is read in <language>
    Then the figure "<answers label>" reads "3"
    And the figure "<wait label>" reads "<wait>"

    Examples:
      | language | answers label           | wait label                           | wait  |
      | English  | Answers                 | Wait after an answer (median)        | 4 min |
      | Spanish  | Respuestas              | Espera tras una respuesta (mediana)  | 4 min |

  @id:cold-resumes-after-an-answer @unit
  Scenario Outline: Answers whose first request rewrote the prompt cache
    Given the user answered three tasks this week
    And the first request after each answer wrote 2000, 3000 and 90000 tokens to the prompt cache and read 150000, 140000 and 0
    When the report is read in <language>
    Then the figure "<label>" reads "1"

    Examples:
      | language | label                                     |
      | English  | Cold resumes after an answer              |
      | Spanish  | Reanudaciones en frío tras una respuesta  |

  @id:answer-without-a-turn-yet @unit
  Scenario: An answer whose task has not worked again yet is left out of the wait
    Given the user answered two tasks this week
    And one started its next turn 2 minutes later and the other has not started one yet
    When the report is read in English
    Then the figure "Answers" reads "2"
    And the figure "Wait after an answer (median)" reads "2 min"

  @id:nothing-to-count @unit
  Scenario: A week with no answer shows a dash
    Given the user answered no task this week
    When the report is read in English
    Then the figures "Wait after an answer (median)" and "Cold resumes after an answer" read "—"
