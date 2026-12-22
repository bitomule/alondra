@spec:account-usage.quota-line
@decision:a-screen-treats-every-provider-alike
Feature: Every account says its quota in the same words, whichever its provider
  In the Accounts list and in the account choice of a new task, an account's quota reads the
  same for every provider: one figure for each window it measures, when the quota comes back and
  how old the reading is, or "Cuota desconocida" when it was never measured. What a provider
  measures decides which windows there are, never whether the quota is shown.

  @id:never-measured @unit
  Scenario Outline: An account never measured says its quota is unknown
    Given a <provider> account "Principal" signed in and never measured, with no node running on it
    When the Accounts screen is read in Spanish
    Then the line of the account "Principal" ends with "Cuota desconocida"
    And in English it ends with "Quota unknown"
    And the account's choice in the new task form carries the same line

    Examples:
      | provider    |
      | Claude      |
      | Codex       |
      | Antigravity |

  @id:measured-windows @unit
  Scenario Outline: A measured account says each window, when it resets and nothing else
    Given a <provider> account "Principal" measured a minute ago with a <window> at 40 % and a week at 20 % that resets in 2 h
    And no node runs on it
    When the Accounts screen is read in Spanish
    Then the line of the account reads "<spanish>"
    And in English it reads "<english>"

    Examples:
      | provider | window                | spanish                                            | english                                          |
      | Claude   | 5-hour session window | 5 h 40 % · semana 20 % · reinicia en 2 h 00 min    | 5 h 40 % · week 20 % · resets in 2 h 00 min      |
      | Codex    | session window        | Sesión 40 % · semana 20 % · reinicia en 2 h 00 min | Session 40 % · week 20 % · resets in 2 h 00 min  |

  @id:old-reading-says-its-age @unit
  Scenario Outline: A reading older than five minutes says how old it is
    Given a <provider> account "Principal" whose week at 20 % was measured 12 minutes ago
    And no node runs on it
    When the Accounts screen is read in Spanish
    Then the line of the account includes "lectura de hace 12 min"

    Examples:
      | provider |
      | Claude   |
      | Codex    |
