@spec:usage-hold.no-account-has-room
@decision:a-usage-hold-moves-when-waiting-loses-the-cache @bazel
Feature: With every signed-in account out of usage and no reset time, the app says there is no usage left
  If at least one signed-in subscription account is out of usage, no account can work and the
  provider gave no reset time for any of them, the status header, a queued task that has not
  started and the notice to the phone say there is no usage left and what lets work go on: a usage
  reading that shows room on an account. They no longer send the user to Accounts as if a sign-in
  were missing. With no account signed in (every account signed out, turned off or pay per use)
  they keep saying to check Accounts.

  @id:header-no-usage-left
  Scenario: The status header says there is no usage left and when it goes on
    Given a Mac with two signed-in Claude subscription accounts, both refused for their usage limit with no reset time
    When the status header is read in Spanish
    Then it reads "Sin margen de uso · sigue cuando una cuenta tenga margen"
    And in English it reads "No usage left · goes on when an account has room"

  @id:queued-task-no-usage-left
  Scenario: A queued task that has not started says it starts once an account has room
    Given a Mac with one signed-in Claude subscription account refused for its usage limit with no reset time
    And a task queued after that refusal that has not started
    When its state is read in Spanish
    Then it reads "Sin margen de uso · arranca cuando una cuenta tenga margen"
    And in English it reads "No usage left · starts once an account has room"

  @id:notice-no-usage-left
  Scenario: The notice to the phone says there is no usage left and when it goes on
    Given a Mac with one signed-in Codex subscription account refused for its usage limit with no reset time
    When Alondra pauses new work for it and tells the phone in Spanish
    Then the notice reads "Sin margen de uso: sigue cuando una cuenta tenga margen"
    And in English it reads "No usage left: goes on when an account has room"

  @id:no-signed-in-account-keeps-check-accounts
  Scenario: With no signed-in account the app still says to check Accounts
    Given a Mac whose only Claude account is signed out and whose only Codex account is pay per use
    When the status header and the notice to the phone are read in Spanish
    Then the header reads "No hay ninguna cuenta de proveedor disponible · revisa Cuentas"
    And the notice reads "No hay ninguna cuenta de proveedor disponible: revisa Cuentas"
    And in English the header reads "No provider account is available · check Accounts"
    And in English the notice reads "No provider account is available: check Accounts"

  Scenario: With no signed-in account a queued task says to check Accounts
    Given a Mac whose only Claude account is signed out and whose only Codex account is pay per use
    And a queued task that has not started
    When its state is read in Spanish
    Then it reads "No hay ninguna cuenta de proveedor disponible · revisa Cuentas"
    And in English it reads "No provider account is available · check Accounts"

  @id:used-up-beside-signed-out-and-off
  Scenario: One account out of usage beside a signed-out one and one turned off says there is no usage left
    Given a Mac with a signed-in Claude subscription account refused for its usage limit with no reset time, a signed-out one and one turned off
    When Alondra pauses new work and tells the phone in Spanish
    Then the notice reads "Sin margen de uso: sigue cuando una cuenta tenga margen"
    And the header and a queued task wait for an account to have room, not for a sign-in
