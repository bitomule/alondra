@spec:account-usage.unavailable-provider
@decision:one-word-per-account-state
Feature: A task that could not use Codex says why in the words of the usage screen
  A task that runs elsewhere because no Codex account could take it says so in its detail,
  with the state the Codex accounts show now. With several states the one that mends
  itself or asks the least comes first: at its limit, signed out, disabled, paid per use.
  A return time is said only for an account at its limit.

  @id:says-the-accounts-state
  Scenario Outline: The task's reason uses the state of the Codex accounts
    Given a task running on "Claude 2" because Codex could not take it
    And the Codex accounts are <accounts>
    When the task's detail is read
    Then its reason is "<spanish>: va en Claude 2"
    And in English it is "<english>: running on Claude 2"

    Examples:
      | accounts                               | spanish                          | english                          |
      | all disabled                           | Codex desactivada                | Codex is disabled                |
      | one signed out and one disabled        | Codex sin sesión                 | Codex is signed out              |
      | one at its limit that is back in 2 days | Codex sin margen, vuelve en 2 d  | Codex has no room, back in 2 d   |
      | one at its limit with no known return  | Codex sin margen                 | Codex has no room                |
      | all paid per use                       | Codex de pago por uso            | Codex is paid per use            |

  @id:disabled-never-comes-back
  Scenario: A disabled provider promises no return
    Given every Codex account is disabled and one has a window that resets in 2 days
    When the task's reason is read
    Then it says "Codex desactivada" and no return time

  @id:can-work-again
  Scenario: Once Codex can work again the reason speaks of the start
    Given a task running on "Claude 2" because Codex could not take it
    And a Codex account can work now
    When the task's detail is read
    Then its reason is "Codex no estaba disponible para esta tarea: va en Claude 2"
    And in English it is "Codex was not available for this task: running on Claude 2"
