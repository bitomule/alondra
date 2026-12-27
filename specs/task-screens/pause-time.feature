@spec:task-screens.pause-time
Feature: A past time reads as a day the reader understands
  A task says at what time something happened: the user paused it, or the provider's service
  went down. That time reads in the reader's language and in local time: the hour alone today,
  «ayer» for yesterday, the weekday within the last week and the date before that. The weekday and
  the month are in the reader's language.

  @id:paused-at @unit
  Scenario Outline: The time a task was paused
    Given it is Monday 30 November 2026 at 10:00 local time
    And the user paused a task at <at>
    When its detail is shown in <language>
    Then its state's line reads "<line>"

    Examples:
      | at                     | language | line                                  |
      | 30 Nov 2026 09:15      | Spanish  | La pausaste a las 09:15               |
      | 29 Nov 2026 22:10      | Spanish  | La pausaste ayer a las 22:10          |
      | 27 Nov 2026 18:34      | Spanish  | La pausaste el viernes a las 18:34    |
      | 20 Nov 2026 08:00      | Spanish  | La pausaste el 20 nov a las 08:00     |
      | 30 Nov 2026 09:15      | English  | You paused it at 09:15                |
      | 29 Nov 2026 22:10      | English  | You paused it yesterday at 22:10      |
      | 27 Nov 2026 18:34      | English  | You paused it on Friday at 18:34      |
      | 20 Nov 2026 08:00      | English  | You paused it on 20 Nov at 08:00      |

  @id:service-down-since @unit
  Scenario Outline: The time the provider's service went down
    Given it is Monday 30 November 2026 at 10:00 local time
    And a task waits for the Claude service, down since 27 Nov 2026 18:34
    When its detail is shown in <language>
    Then its state's line reads "<line>"

    Examples:
      | language | line                                                        |
      | Spanish  | Esperando al servicio de Claude desde el viernes a las 18:34 |
      | English  | Waiting for the Claude service since Friday at 18:34       |
