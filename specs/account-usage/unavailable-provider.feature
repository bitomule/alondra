@spec:account-usage.unavailable-provider
@decision:one-word-per-account-state
@decision:unavailable-provider-is-recorded
@decision:a-screen-treats-every-provider-alike
Feature: A task that could not use the provider it asked for says why in the words of the usage screen
  A task that runs elsewhere because no account of the provider it asked for could take it
  says so in its detail, with the state that provider's accounts show now. It is the same for
  every provider: nothing in the words or in the rule belongs to Codex, Claude or Antigravity.
  The provider that could not take the task is recorded as data when the task's account is
  chosen, so the detail never reads it out of a sentence. With several states the one that mends
  itself or asks the least comes first: at its limit, signed out, disabled, paid per use. A
  return time is said only for an account at its limit.

  @id:says-the-accounts-state @unit
  Scenario Outline: The task's reason uses the state of the accounts of the provider that could not take it
    Given a task running on "<running on>" because <provider> could not take it
    And the <provider> accounts are <accounts>
    When the task's detail is read
    Then its reason is "<spanish>: va en <running on>"
    And in English it is "<english>: running on <running on>"

    Examples:
      | provider    | running on | accounts                                | spanish                                | english                              |
      | Codex       | Claude 2   | all disabled                            | Codex desactivado                      | Codex is disabled                    |
      | Codex       | Claude 2   | one signed out and one disabled         | Codex sin sesión                       | Codex is signed out                  |
      | Codex       | Claude 2   | one at its limit that is back in 2 days | Codex sin margen, vuelve en 2 d        | Codex has no room, back in 2 d       |
      | Codex       | Claude 2   | one at its limit with no known return   | Codex sin margen                       | Codex has no room                    |
      | Codex       | Claude 2   | all paid per use                        | Codex de pago por uso                  | Codex is paid per use                |
      | Claude      | Codex 1    | all signed out                          | Claude sin sesión                      | Claude is signed out                 |
      | Claude      | Codex 1    | one at its limit that is back in 2 days | Claude sin margen, vuelve en 2 d       | Claude has no room, back in 2 d      |
      | Antigravity | Claude 2   | all disabled                            | Antigravity desactivado                | Antigravity is disabled              |

  @id:disabled-never-comes-back @unit
  Scenario Outline: A disabled provider promises no return
    Given every <provider> account is disabled and one has a window that resets in 2 days
    When the reason of a task that <provider> could not take is read
    Then it says "<provider> desactivado" and no return time

    Examples:
      | provider    |
      | Codex       |
      | Claude      |
      | Antigravity |

  @id:can-work-again @unit
  Scenario Outline: Once the provider can work again the reason speaks of the start
    Given a task running on "<running on>" because <provider> could not take it
    And a <provider> account can work now
    When the task's detail is read
    Then its reason is "<provider> no estaba disponible para esta tarea: va en <running on>"
    And in English it is "<provider> was not available for this task: running on <running on>"

    Examples:
      | provider | running on |
      | Codex    | Claude 2   |
      | Claude   | Codex 1    |

  @id:provider-is-read-from-the-record @unit
  Scenario: The provider named is the one recorded, whatever the sentence beside it says
    Given a task whose selection records Antigravity as the provider that could not take it
    And its stored explanation says nothing about any provider
    And every Antigravity account is disabled
    When the task's detail is read in Spanish
    Then its reason is "Antigravity desactivado: va en Claude 2"

  @id:no-record-no-reason @unit
  Scenario: A task with no recorded provider keeps no reason line, however its explanation reads
    Given a task whose selection records no provider that could not take it
    And its stored explanation was written by someone and says "Codex cannot serve this task"
    When the task's detail is read
    Then it has no fact labelled "Motivo"

  @id:older-sentences-still-read @unit
  Scenario Outline: A task stored before the provider was recorded still says why
    Given a task stored with no recorded provider and the explanation "<stored>"
    And the <provider> accounts are all disabled
    When the task's detail is read in Spanish
    Then its reason is "<provider> desactivado: va en <running on>"

    Examples:
      | provider | running on | stored                                                                                                                                                                                       |
      | Codex    | Claude 2   | Codex cannot serve this Sonnet-level task: No enabled compatible account is signed in with available quota; open Accounts to connect or refresh it. Requested model on the first compatible account |
      | Claude   | Codex 1    | No Claude account has margin for this opus-level task: No enabled compatible account has available quota. Requested model on the first compatible account                                    |

  @id:routing-records-the-provider @unit
  Scenario Outline: Choosing the account of a task that could not use its first provider records that provider
    Given an automatic <level>-level task that has not started
    And no <first> account can take it
    When its account is chosen
    Then the task runs on a <second> account
    And its selection records <first> as the provider that could not take it

    Examples:
      | level  | first  | second |
      | Sonnet | Codex  | Claude |
      | Opus   | Claude | Codex  |

  @id:first-choice-records-nothing @unit
  Scenario: A task its first provider takes records no unavailable provider
    Given an automatic Sonnet-level task that has not started
    And a Codex account can take it
    When its account is chosen
    Then the task runs on a Codex account
    And its selection records no provider that could not take it

  @id:record-survives-a-restart @unit
  Scenario: The recorded provider is still there after the daemon restarts
    Given a task whose selection records Codex as the provider that could not take it
    When the daemon saves its state and reads it again
    Then the task's selection records Codex as the provider that could not take it
