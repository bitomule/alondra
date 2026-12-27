@spec:account-usage.header
@decision:the-usage-header-names-a-stopped-account
@decision:a-signed-out-account-keeps-its-work
Feature: The usage header says the most serious thing
  One reading in the header stands for every account of every provider. In order from most
  to least serious: a provider whose new work waits; an account that is stopped while its
  provider can still work; a provider running low; a provider over today's pace; room.
  A stopped account is one at its limit or signed out. An account that is disabled or paid
  per use is never named. For running low, over pace and room, a provider stands as its
  best account, as before. The work a signed-out account would take waits for its sign-in, so
  the line under the header asks the user to sign in to it.

  Background:
    Given the accounts are read in Spanish unless a step says otherwise

  @id:stopped-account-is-named @unit
  Scenario: An account at its limit is named while another can work
    Given the Claude account "Default" is at its limit
    And the Claude account "Claude 2" can work and has spent today's share
    When the header is read
    Then it reads "Claude" with "Default sin margen" in yellow
    And in English it reads "Default has no room"

  @id:signed-out-account-is-named @unit
  Scenario: A signed-out account is named while another can work
    Given the Claude account "Default" is signed out
    And the Claude account "Claude 2" has room
    When the header is read
    Then it reads "Claude" with "Default sin sesión" in yellow
    And in English it reads "Default is signed out"

  @id:several-stopped-are-counted @unit
  Scenario: With several stopped accounts the first is named and the rest counted
    Given the Claude accounts "Default" at its limit, "Trabajo" signed out and "Claude 2" with room, in that order
    When the header is read
    Then it reads "Default sin margen y 1 más"
    And in English it reads "Default has no room, and 1 more"

  @id:detail-says-which-limit @unit
  Scenario: The line under the header says why the account stopped and that work goes on
    Given the Claude account "Default" is at its weekly limit
    And the Claude account "Claude 2" has room
    When the usage screen is read
    Then the line under the header is "Default en su límite semanal · el trabajo nuevo sigue en las demás cuentas de Claude"
    And in English it is "Default is at its weekly limit · new work goes on in Claude's other accounts"

  @id:signed-out-detail-asks-to-sign-in @unit
  Scenario: The line under the header asks to sign in to a signed-out account, whose work waits for it
    Given the Claude account "Default" is signed out
    And the Claude account "Claude 2" has room
    When the usage screen is read
    Then the line under the header is "Default sin sesión · inicia sesión: el trabajo que le toca espera"
    And in English it is "Default is signed out · sign in: the work that falls on it waits"

  @id:waiting-provider-is-red @unit
  Scenario: A provider with no account able to work is red
    Given every Claude account is at its limit or signed out, one of them at its limit with a known return
    When the header is read
    Then it reads "Claude" with a text that starts "sin margen · vuelve " in red

  @id:every-account-signed-out @unit
  Scenario: A provider whose accounts are all signed out says so
    Given every Claude account that is neither disabled nor paid per use is signed out
    When the header is read
    Then it reads "Claude" with "sin sesión" in red

  @id:waiting-provider-outranks-stopped-account @unit
  Scenario: A provider whose new work waits comes before one stopped account
    Given Claude has one account at its limit and one with room
    And every Codex account is at its limit
    When the header is read
    Then it names "Codex" in red

  @id:stopped-account-outranks-low @unit
  Scenario: A stopped account comes before another provider running low
    Given the Claude account "Default" is at its limit and "Claude 2" has room
    And the only Codex account is running low
    When the header is read
    Then it reads "Claude" with "Default sin margen" in yellow

  @id:disabled-and-per-use-are-not-named @unit
  Scenario: Disabled and pay-per-use accounts leave the header alone
    Given one Claude account has room, one is disabled and one is paid per use
    When the header is read
    Then it reads "Claude" with "con margen" in green

  @id:only-unmeasured @unit
  Scenario: A provider never measured is not said to have room
    Given the only account is an Antigravity account that was never measured
    When the header is read
    Then it reads "Antigravity" with "sin medir" in grey
    And in English it reads "not measured"

  @id:unmeasured-provider-is-not-promised @unit
  Scenario: The line under the header promises room only where it was measured
    Given a Claude account with room and an Antigravity account never measured
    When the header is read
    Then it reads "Uso" with "con margen"
    And the line under it is "Puedes seguir: Claude tiene margen"
