@spec:account-usage.distribution
@decision:the-quota-that-expires-first-goes-first @bazel
Feature: By default new work goes to the account whose quota would be lost first
  Quota left when a window resets is lost. The default distribution between accounts compares
  every account that can take the work, whichever its provider, and starts the work where the
  most quota would be lost soonest. An account's urgency is the share left of its week divided by
  the share of 7 days left until the week resets: 1 is a week spent exactly on time, more than 1
  is quota on its way to being lost. The 5-hour window slows it down: when the share left of the
  window is smaller than the share of 5 hours left until it resets, the urgency is multiplied by
  the first divided by the second. A window that resets within the hour counts as one hour away. A
  window with no reset time counts as a whole one ahead. An account whose week is not reported has
  an urgency of 1, and one whose 5-hour window is not reported is not slowed down.
  An account with less than 20 % left of its 5 hours or less than 5 % left of its week has too
  little to finish a task: it is chosen only when no measured account has more. Equal accounts are
  told apart by their stable name, never by their place in the list.

  Scenario Outline: The account whose quota would be lost first takes the new task
    Given the default distribution between accounts
    And the <first provider> account "First" with <first week> left of its week and <first session> left of its 5 hours
    And the <second provider> account "Second" with <second week> left of its week and <second session> left of its 5 hours
    When a new task asks for an account
    Then it starts on "<chosen>"

    Examples:
      | first provider | first week               | first session        | second provider | second week         | second session           | chosen |
      | Claude         | 30 % resetting in 1 day  | 100 % resetting in 5 h | Claude        | 80 % resetting in 6 days | 100 % resetting in 5 h | First  |
      | Claude         | 10 % resetting in 5 days | 100 % resetting in 5 h | Claude        | 90 % resetting in 6 days | 100 % resetting in 5 h | Second |
      | Claude         | 60 % resetting in 4 days | 50 % resetting in 1 h  | Claude        | 60 % resetting in 4 days | 70 % resetting in 4.5 h | First  |
      | Claude         | 30 % resetting in 1 day  | 25 % resetting in 4 h  | Claude        | 80 % resetting in 6 days | 90 % resetting in 4.5 h | Second |
      | Claude         | 40 % resetting in 2 days | 100 % resetting in 5 h | Codex         | 100 % resetting in 7 days | 100 % resetting in 5 h | First  |
      | Claude         | 60 % with no reset time  | 100 % resetting in 5 h | Claude        | 50 % resetting in 3 days | 100 % resetting in 5 h | Second |

  Scenario Outline: An account with too little left to finish a task is passed over
    Given the default distribution between accounts
    And the Claude account "Soon" with <week> left of its week and <session> left of its 5 hours
    And the Claude account "Later" with 80 % resetting in 6 days left of its week and 100 % resetting in 5 h left of its 5 hours
    When a new task asks for an account
    Then it starts on "<chosen>"

    Examples:
      | week                    | session                  | chosen |
      | 30 % resetting in 1 day | 19 % resetting in 30 min | Later  |
      | 30 % resetting in 1 day | 20 % resetting in 30 min | Soon   |
      | 4 % resetting in 3 h    | 100 % resetting in 5 h   | Later  |
      | 5 % resetting in 3 h    | 100 % resetting in 5 h   | Soon   |

  Scenario: With too little left everywhere the account with the most left takes the task
    Given the default distribution between accounts
    And the Claude account "Low" with 10 % left of its 5 hours and 50 % left of its week
    And the Claude account "Less low" with 15 % left of its 5 hours and 40 % left of its week
    And the Claude account "New", never measured
    When a new task asks for an account
    Then the accounts are tried in the order "Less low", "Low", "New"

  Scenario: The fixed order of Settings looks at no reset time
    Given the user chose "In list order" in Settings, with "Later" before "Soon"
    And the Claude account "Later" with 80 % resetting in 6 days left of its week
    And the Claude account "Soon" with 30 % resetting in 1 day left of its week
    When a new task asks for an account
    Then the accounts are tried in the order "Later", "Soon"

  Scenario: Settings names the default distribution by what it does
    Given the default distribution between accounts
    When the accounts are shown in English
    Then its row is titled "Quota that expires first"
    And under it reads "Each new task goes to the account whose quota would be lost first, on any provider, with at least 20% of its 5 hours and 5% of its week left"
    And in Spanish they are "Primero la cuota que antes caduca" and "Cada tarea nueva va a la cuenta cuya cuota se perdería antes, sea del proveedor que sea, si le queda al menos un 20 % de sus 5 horas y un 5 % de su semana"
