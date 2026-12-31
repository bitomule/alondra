@spec:task-screens.finished-request-card @bazel
Feature: The card of a finished request says which request and how it ended
  When the work of a request ends, its card names the request, says what happened to each of its
  tasks and links the pull requests that carry the changes.

  Scenario Outline: The title names the request and its outcome once
    Given the request "Dos cuentas de Claude" closed with 1 of its 3 tasks cancelled
    When its card is shown in <language>
    Then its title reads "<title>"
    And no other line above the title repeats the name of the request

    Examples:
      | language | title                                      |
      | Spanish  | Hecho en parte: «Dos cuentas de Claude»    |
      | English  | Done in part: “Dos cuentas de Claude”      |

  Scenario: A cancelled task says why it was cancelled
    Given a closed request whose task "Documentar las cuentas" was cancelled because "La documentación ya existía"
    When its card is shown in Spanish
    Then the line of that task reads "Documentar las cuentas — La documentación ya existía"

  Scenario: The card links every pull request of its tasks
    Given a closed request whose tasks merged the pull requests #1290 and #1291 of "owner/alondra"
    When its card is shown in Spanish
    Then it has a link to each of the two pull requests

  Scenario: A finished task is shown as done with its pull request
    Given a closed request whose task "Guardar varias cuentas de Claude" finished with the pull request #1290 of "owner/alondra"
    When its card is shown in Spanish
    Then the line of that task reads "Hecha: Guardar varias cuentas de Claude · github.com/owner/alondra#1290"
