@spec:model-catalog.program-versions
Feature: A new version of a program brings its models, and an old one says what it lacks
  The models an account offers depend on the version of Claude Code, Codex or Antigravity installed.
  When that version changes Alondra reads them again by itself. When the version is too old for a
  model of the catalog, "alondra doctor" says which models are missing and what they need, as a
  warning: the program still works. It says nothing of a provider the user has not connected.

  @id:read-again-on-a-new-version @unit
  Scenario Outline: A new version makes Alondra read the models again
    Given a signed-in <provider> account whose models were read with version <before> of its program
    When the program becomes <after>, which offers one model more, and the next check of the accounts runs
    Then the account offers that model
    And nobody signed in again or pressed anything

    Examples:
      | provider    | before  | after   |
      | Claude      | 2.1.352 | 2.1.354 |
      | Codex       | 0.163.0 | 0.170.0 |
      | Antigravity | 1.5.24  | 1.5.31  |

  @id:same-version-starts-nothing @unit
  Scenario: The same version of Claude Code starts no reading
    Given a Claude account whose models were read with Claude Code 2.1.354
    When 6 checks of the accounts run with that version and the same sign-in
    Then Claude Code is started 0 times to read its models

  @id:failed-read-is-tried-again @unit
  Scenario: A read that fails keeps the models and is tried again
    Given a Claude account whose models were read with Claude Code 2.1.352
    When Claude Code becomes 2.1.354 and reading the models fails
    Then the account keeps the models it had
    And the next check of the accounts reads them again

  @id:doctor-names-what-is-missing @unit
  Scenario Outline: Doctor warns that a program is too old for some models
    Given a catalog where "Opus 5.6" and "Sonnet 5.6" need Claude Code 2.1.354, and Claude Code 2.1.352 installed
    When "alondra doctor" runs in <language>
    Then its line about Claude Code is a warning that reads "<text>"
    And its exit code is 0

    Examples:
      | language | text                                                                      |
      | English  | 2.1.352 works, but Opus 5.6 and Sonnet 5.6 need 2.1.354 or later          |
      | Spanish  | 2.1.352 funciona, pero Opus 5.6 y Sonnet 5.6 piden la 2.1.354 o posterior |

  @id:doctor-with-every-model @unit
  Scenario: A program that has every model passes as before
    Given a catalog whose models need at most Claude Code 2.1.354, and that version installed
    When "alondra doctor" runs
    Then its line about Claude Code passes and names no model

  @id:below-the-minimum-first @unit
  Scenario: A program Alondra cannot use says only that
    Given Claude Code 2.1.320, older than the 2.1.321 Alondra needs, and models that need 2.1.354
    When "alondra doctor" runs
    Then its line about Claude Code fails as before, naming 2.1.321, and no line names 2.1.354

  @id:codex-waits-for-alondra @unit
  Scenario: A model that needs a Codex Alondra does not support yet
    Given a catalog where "GPT-9 Nova" needs Codex 0.170.0, and Codex 0.163.0, the only one this Alondra supports
    When "alondra doctor" runs in English
    Then its line about Codex is a warning that reads "0.163.0 works, but GPT-9 Nova needs 0.170.0, which this version of Alondra does not support yet"
    And the fix it offers is "alondra update"

  @id:only-connected-providers @unit
  Scenario: A provider that is not connected is not mentioned
    Given Antigravity is not connected and the catalog has a model that needs a version of it
    When "alondra doctor" runs
    Then no line names Antigravity
