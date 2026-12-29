@spec:account-usage.account-row
@decision:one-word-per-account-state
Feature: Each account's row says its state and draws only measured figures
  The usage screen lists one row per account: a dot, a bar of what is left of the week, a
  word for its state and the figures behind it. Where there is no figure the bar is grey
  and empty. Grey is also the dot of an account with no state to show.

  @id:today-share-line @bazel
  Scenario: A spent share of today says what was spent and what was due
    Given an account that has spent 15 % of the week today against a share of 14 %
    When its row is read in Spanish
    Then one of its lines is "Hoy: 15 % gastado, tocaba 14 %"
    And in English it is "Today: 15% spent, share was 14%"

  @id:limit-is-named @bazel
  Scenario Outline: A row at its limit says which limit stopped it
    Given an account stopped at <limit> that comes back later
    When its row is read
    Then its word is "sin margen" and its first line starts "<spanish>"
    And in English that line starts "<english>"

    Examples:
      | limit            | spanish                           | english                          |
      | its weekly limit | En su límite semanal · vuelve     | At its weekly limit · back       |
      | its 5-hour limit | En su límite de 5 h · vuelve      | At its 5-hour limit · back       |
      | an unknown limit | En su límite · vuelve             | At its limit · back              |

  @id:disabled-word @bazel
  Scenario: A disabled account is called disabled, with no figure drawn
    Given a disabled account that was measured before
    When its row is read
    Then its word is "desactivada", and "disabled" in English
    And its bar has no figure and its dot is grey

  @id:not-checked-word @bazel
  Scenario: An account Alondra has not checked uses the words of the Accounts screen
    Given an account Alondra has not checked yet
    When its row is read
    Then its word is "sin comprobar", and "not checked yet" in English
    And its bar has no figure and its dot is grey

  @id:never-measured @bazel
  Scenario: An account never measured says so once
    Given a checked account that can work and was never measured
    When its row is read
    Then its word is "sin medir", and "not measured" in English
    And its bar has no figure and its dot is grey
    And no line of the row says "Aún sin medir"

  @id:no-week-figure @bazel
  Scenario: Without a figure for the week there is no bar to fill
    Given a pay-per-use account, a signed-out account never measured and an account at its limit with no percentage
    When their rows are read
    Then none of the three bars has a figure
    And the dots of the signed-out account and the one at its limit are red
    And the dot of the pay-per-use account is grey

  @id:measured-bar @bazel
  Scenario: A measured week fills the bar with what is left
    Given an account with room that has used 30 % of its week
    When its row is read
    Then its bar shows 0.7 of its length in green

  @id:terminal-bar @bazel
  Scenario: In the terminal a bar with no figure is empty and grey
    Given a usage screen with a row with no figure and a row with 0.7 left
    When the terminal draws it
    Then the first row has four grey empty cells and no filled cell
    And the second row has three filled cells and one empty one

  @id:terminal-legend @bazel
  Scenario: The terminal's legend explains every colour
    When the usage screen is drawn in Spanish
    Then its legend reads "con margen", "por encima del ritmo, queda poco o una cuenta parada", "sin margen: el trabajo nuevo espera" and "sin dato"
    And in English it reads "with room", "over pace, running low or an account stopped", "no room: new work waits" and "no data"

  @id:older-daemon @bazel
  Scenario: A reading from a daemon that does not mark missing figures is drawn as before
    Given a row that carries 0.7 and says nothing about missing figures
    When the terminal draws it
    Then it has three filled cells

  @id:mac-bar @capture
  Scenario: In the Mac app a bar with no figure shows only its grey track
    Evidence: apple/Testing/MacSnapshots/Tests/__Snapshots__/MacWorkspaceSnapshotTests/test_usageRows*.png
    Criteria: the disabled and never-measured rows show a grey track with no fill
    Criteria: the measured row shows its fill
    When the usage popover of the Mac with a disabled account, one never measured and one measured
    Then the disabled and never-measured rows show a grey track with no fill
    And the measured row shows its fill
