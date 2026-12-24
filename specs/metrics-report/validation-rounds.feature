@spec:metrics-report.validation-rounds
Feature: How many validation rounds came back
  The report shows how much validation is wasted, in its Summary right after the change rounds.
  Three figures count over the tasks that ended in the period and had at least one round of
  validation: the rounds a validator sent back per task, the share of those rounds that had a
  suite failing, and the scenarios that a validator found unmet in two or more rounds of the same
  task. A round counts as sent back when its validator ended it as failed; a round ended as
  blocked or interrupted does not count. All three are better when lower.

  @id:sent-back-per-task @unit
  Scenario Outline: Rounds sent back per validated task
    Given four tasks ended this week that went through validation, whose validators failed 0, 1, 2 and 3 of their rounds
    And another round of them ended as blocked and another as interrupted
    When the report is read in <language>
    Then the figure "<label>" reads "<value>"

    Examples:
      | language | label                                                        | value |
      | English  | Validation rounds sent back per validated task (average)     | 1.5   |
      | Spanish  | Rondas de validación devueltas por tarea validada (media)    | 1,5   |

  @id:share-with-a-failing-suite @unit
  Scenario Outline: The share of rounds sent back with a failing suite
    Given 6 rounds sent back this week, 2 of them with a suite unmet
    When the report is read in <language>
    Then the figure "<label>" reads "<value>"

    Examples:
      | language | label                              | value |
      | English  | Sent back with a failing suite     | 33%   |
      | Spanish  | Devueltas con una suite fallando   | 33 %  |

  @id:scenarios-failed-twice @unit
  Scenario Outline: Scenarios unmet in two rounds of the same task
    Given a task ended this week with "billing.refunds/full" unmet in rounds 1 and 2 and "billing.partial/part" unmet only in round 1
    And another task ended this week with "billing.refunds/full" unmet in rounds 1, 2 and 3
    When the report is read in <language>
    Then the figure "<label>" reads "2"

    Examples:
      | language | label                              |
      | English  | Scenarios that failed twice        |
      | Spanish  | Escenarios que fallaron dos veces  |

  @id:nothing-sent-back @unit
  Scenario: A week where no round came back
    Given three tasks ended this week that went through validation and none of their rounds failed
    When the report is read in English
    Then "Validation rounds sent back per validated task (average)" reads "0" and "Sent back with a failing suite" reads "—"

  @id:weeks-saved-before @unit
  Scenario: A week saved by an earlier build
    Given a week saved before these figures existed, and this week with 1.5 rounds sent back per validated task
    When this week is compared with that one in English
    Then that week's three figures read "—" and this week's figure reads "1.5" with no change after it
