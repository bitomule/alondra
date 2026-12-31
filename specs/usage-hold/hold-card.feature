@spec:usage-hold.hold-card
@decision:a-usage-hold-moves-when-waiting-loses-the-cache
@decision:account-usage/a-screen-treats-every-provider-alike @bazel
Feature: The card of a provider hold has one wording for every provider
  Tasks that wait because their provider's session ended, its service fails or its usage limit is
  reached have a card that says it in the same words for every provider, with only the provider's
  name changing. With one account of the provider the card names no account; with several, a sign-in
  or usage card names the one the tasks wait for, and an outage card names none, because the service
  fails for all of them. The card counts the tasks that wait on the same hold.

  @id:sign-in-card
  Scenario Outline: A card for a signed-out provider names the provider
    Given 1 task waits because the <provider> sign-in expired
    When the card is read in Spanish
    Then its need is "Inicia sesión en <provider> fuera de Alondra"
    And in English it is "Sign in to <provider> outside Alondra"

    Examples:
      | provider    |
      | Claude      |
      | Codex       |
      | Antigravity |

  @id:sign-in-card-of-an-account
  Scenario Outline: With several accounts the card names the one signed out
    Given 1 task waits because the sign-in of the <provider> account "Trabajo" expired
    And the Mac has two <provider> accounts
    When the card is read in Spanish
    Then its need is "Inicia sesión en la cuenta de <provider> Trabajo en el Mac"
    And in English it is "Sign in to the <provider> account Trabajo on the Mac"

    Examples:
      | provider |
      | Claude   |
      | Codex    |

  @id:outage-card
  Scenario Outline: A card for a failing service counts the tasks that wait
    Given <tasks> tasks wait because the <provider> service keeps failing
    When the card is read in Spanish
    Then its need is "<spanish>"
    And in English it is "<english>"

    Examples:
      | provider | tasks | spanish                                   | english                                   |
      | Claude   | 1     | La API de Claude falla: una tarea espera  | Claude's API is failing: a task waits     |
      | Claude   | 3     | La API de Claude falla: esperan 3 tareas  | Claude's API is failing: 3 tasks wait     |
      | Codex    | 1     | La API de Codex falla: una tarea espera   | Codex's API is failing: a task waits      |
      | Codex    | 3     | La API de Codex falla: esperan 3 tareas   | Codex's API is failing: 3 tasks wait      |

  @id:outage-names-no-account
  Scenario: A card for a failing service names no account
    Given a task waits because the Claude service keeps failing on a Mac with two Claude accounts
    When the card is read in Spanish
    Then its need is "La API de Claude falla: una tarea espera"

  @id:outage-cannot-reach
  Scenario Outline: A card for a provider this Mac cannot reach says so
    Given 1 task waits because this Mac cannot reach <provider>'s API
    When the card is read in Spanish
    Then its need is "Este Mac no llega a la API de <provider>: una tarea espera"
    And in English it is "This Mac cannot reach <provider>'s API: a task waits"
    And its reason tells to check this Mac's internet connection and DNS

    Examples:
      | provider |
      | Claude   |
      | Codex    |

  @id:outage-quotes-the-provider
  Scenario Outline: A failing service's card quotes what the provider said
    Given 1 task waits because <provider> answered "overloaded" and failed again when retried
    When the card is read in English
    Then its reason starts with "<provider> says: “overloaded”."

    Examples:
      | provider |
      | Claude   |
      | Codex    |

  @id:usage-card
  Scenario Outline: A card for a usage limit names the provider and, with several accounts, the account
    Given <tasks> tasks wait because the <provider> usage limit is reached<account>
    When the card is read in Spanish
    Then its need is "<spanish>"
    And in English it is "<english>"

    Examples:
      | provider | tasks | account                              | spanish                                                      | english                                                    |
      | Claude   | 1     |                                      | Se agotó el límite de uso de Claude: una tarea espera        | Claude's usage limit is reached: a task waits              |
      | Codex    | 2     |                                      | Se agotó el límite de uso de Codex: esperan 2 tareas         | Codex's usage limit is reached: 2 tasks wait               |
      | Codex    | 1     | on the account "Trabajo" of two      | La cuenta de Codex Trabajo agotó su límite: una tarea espera | The Codex account Trabajo reached its limit: a task waits  |

  @id:sign-in-card-counts
  Scenario: A sign-in card for several tasks counts them in its reason
    Given 3 tasks wait because the Claude sign-in expired
    When the card is read in Spanish
    Then its reason starts with "La sesión de Claude caducó y esperan 3 tareas."
    And in English it starts with "The Claude sign-in expired and 3 tasks wait."
