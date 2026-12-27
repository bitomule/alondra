@spec:program-updates.command
Feature: "alondra update" brings Alondra and its programs up to date
  One command updates Alondra first and then, through the new daemon, the Claude Code, Codex and
  Antigravity that are installed, with one line for each. It follows the same rules as the button:
  it never cuts a turn and never installs a version marked as failing. It does not install a program
  that is missing. A program that cannot be updated never stops the others nor Alondra.

  @id:one-line-each @unit
  Scenario: Every program that is installed has its line
    Given Alondra up to date, Claude Code 2.1.354 with 2.1.358 available, Codex 0.180.0 up to date and no Antigravity
    When "alondra update" runs in Spanish
    Then after Alondra's line it prints "Claude Code: actualizado de la 2.1.354 a la 2.1.358" and "Codex: la 0.180.0 está al día"
    And no line names Antigravity and nothing installs it

  @id:alondra-first @unit
  Scenario: The programs are updated by the new Alondra
    Given a new Alondra and a new Codex
    When "alondra update" runs
    Then Codex's updater starts after the daemon runs the new Alondra

  @id:does-not-wait-for-turns @unit
  Scenario: It leaves the update waiting instead of keeping the terminal busy
    Given Codex from Homebrew with 0.180.0 available and 2 turns under way
    When "alondra update" runs in English
    Then it prints "Codex: 0.180.0 will be installed when 2 turns end" and ends with exit code 0 while they go on
    And the daemon installs it when they end

  @id:one-fails-the-others-go-on @unit
  Scenario: A program that fails does not stop the others
    Given new versions of Claude Code and Codex, and a "claude update" that ends with "Updates are disabled"
    When "alondra update" runs in English
    Then it prints "Claude Code: not updated: Updates are disabled" and then Codex is updated
    And its exit code is the one the update of Alondra gives

  @id:check-installs-nothing @unit
  Scenario: Only looking installs nothing
    Given new versions of Alondra and Codex
    When "alondra update --check" runs in English
    Then it prints a line for Alondra and "Codex: 0.163.0; 0.180.0 is available"
    And no updater has run

  @id:alondra-from-source @unit
  Scenario: An Alondra that is not from Homebrew still updates the programs
    Given an Alondra installed from its source and a new Codex
    When "alondra update" runs
    Then it says how to update Alondra, as before, and updates Codex

  @id:service-does-not-answer @unit
  Scenario: Without the service the programs are left alone
    Given a daemon that does not answer
    When "alondra update" runs in English
    Then no updater of Claude Code, Codex or Antigravity runs, except for a Claude Code below the minimum
    And it says that the programs were not updated because Alondra's service does not answer, and to run "alondra doctor"
