@spec:settings-screen.accounts
Feature: Settings always says what there is of your accounts
  Settings has its General and Accounts parts from the first moment. While a part is being read it
  says so, and when the read fails it says why. A failed part is read again only because something
  happened: the daemon pushed a change, the connection to the Mac came back, the user opened
  Settings again or pressed Retry. No clock asks for it. A part never disappears without a word.
  The General part follows the same rules as the Accounts part.

  @id:lists-every-account @unit
  Scenario: Every account is listed, signed in or not
    Given two Claude accounts, "Main" signed in and "Work" signed out, in that order
    When Settings is shown
    Then under the heading "Accounts" there is a row "Main" marked "Signed in" followed by a row "Work" marked "Signed out"

  @id:loading-from-the-first-frame @unit
  Scenario: Both parts are there before anything has arrived
    Given the Mac has not answered yet
    When the user opens Settings
    Then the headings "General" and "Accounts" are shown, each followed by "Loading…"
    And in Spanish they are "General" and "Cuentas", each followed by "Cargando…"

  @id:failed-read-says-so @unit
  Scenario Outline: A failed read is said on its part, with a way to retry
    Given Settings is open in <language> and the other part has arrived
    When reading <part> fails with "connection refused" and no other read of it is under way
    Then under its heading the screen reads "<message>"
    And it offers the action "<action>"
    And the other part keeps its rows

    Examples:
      | language | part                 | message                                                       | action     |
      | English  | the accounts         | Can't read the accounts: connection refused                   | Retry      |
      | Spanish  | the accounts         | No se pueden leer las cuentas: connection refused             | Reintentar |
      | English  | the general settings | Can't read the general settings: connection refused           | Retry      |
      | Spanish  | the general settings | No se pueden leer los ajustes generales: connection refused   | Reintentar |

  @id:retried-on-an-event @unit
  Scenario Outline: Something that happens reads a failed part again
    Given reading the accounts failed with "connection refused" and Settings is open
    When <event>
    Then the accounts are asked for exactly once more
    And while that read is under way the screen reads "Can't read the accounts: connection refused. Trying again…" and offers no "Retry"
    And once they arrive their rows replace the message

    Examples:
      | event                                                  |
      | the daemon pushes a change                             |
      | the connection to the Mac comes back after being lost  |
      | the user chooses "Retry"                               |

  @id:opening-again-reads-again @unit
  Scenario: Opening Settings again reads again
    Given reading the accounts failed and the user closed Settings
    When the user opens Settings
    Then the accounts are asked for exactly once
    And under "Accounts" the screen reads "Loading…"

  @id:nothing-without-an-event @unit
  Scenario: Without an event nothing is asked again
    Given reading the accounts failed and Settings is open
    When the daemon answers that nothing changed, time after time, and the TUI draws and ticks for an hour
    Then the accounts are not asked for again
    And the screen still reads "Can't read the accounts: connection refused" without "Trying again…"
    And with Settings closed a change the daemon pushes asks for nothing of Settings

  @id:one-read-at-a-time @unit
  Scenario: Events during a read add no second one
    Given a retry of the accounts is under way
    When the daemon pushes two changes and the connection comes back
    Then no further read of the accounts is asked for
    And when that read fails the screen reads "Can't read the accounts: connection refused" without "Trying again…"
    And the next change the daemon pushes asks for them once more

  @id:last-rows-are-kept @unit
  Scenario: A failed read keeps the rows already shown
    Given Settings shows the account "Main"
    When a later read of the accounts fails
    Then the row "Main" is still shown
