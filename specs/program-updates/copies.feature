@spec:program-updates.copies
@decision:programs-are-updated-by-their-own-updater
Feature: Alondra says which copy of a program it uses and warns of the others
  A Mac can hold more than one Claude Code, Codex or Antigravity, and the user's terminal can run
  another one than Alondra. Alondra keeps using the first one on the PATH of its service: its nodes
  start that copy, its version is the one shown everywhere, and it is the one an update changes.
  "alondra doctor" says where that copy is and warns of copies with another version. It looks in the
  PATH of the service, in the PATH of the terminal that runs doctor and in the folders the usual
  installers write to, never through the disk. Alondra never changes or deletes another copy, and
  Settings says nothing of them. "Up to date" is said only when no newer version is known to exist,
  never because a program reaches the minimum Alondra needs.

  @id:the-same-copy-everywhere @unit
  Scenario Outline: The copy the nodes start is the one that is shown and updated
    Given <program> <used> in the first folder of the service's PATH that has it, and <other> in the first folder of the terminal's PATH
    And both can be updated to <newest>
    When a task of <program> starts, "Programs" is opened, "alondra doctor" runs and then "alondra update" runs
    Then the task starts on the copy of the service's PATH, and "Programs" and doctor give its version as <used>
    And the only updater that runs is the one of that copy, and the result reads from <used> to <newest>
    And the copy of the terminal is still <other>

    Examples:
      | program     | used    | other   | newest  |
      | Claude Code | 2.1.333 | 2.1.355 | 2.1.358 |
      | Codex       | 0.163.0 | 0.170.0 | 0.180.0 |
      | Antigravity | 1.5.24  | 1.5.31  | 1.6.4   |

  @id:doctor-says-which-copy @unit
  Scenario Outline: Doctor says the version and the path of the copy Alondra uses
    Given <program> <version> as the only copy, at "<path>" in the user's home, and its provider connected
    When "alondra doctor" runs in English and in Spanish
    Then a line of its own passes and reads "Alondra uses ~/<path> (<version>)" and "Alondra usa ~/<path> (<version>)"
    And the line about its version and its models reads as before

    Examples:
      | program     | version | path              |
      | Claude Code | 2.1.358 | .local/bin/claude |
      | Codex       | 0.180.0 | .local/bin/codex  |
      | Antigravity | 1.6.4   | .local/bin/agy    |

  @id:doctor-warns-of-another-version @unit
  Scenario: Doctor warns of a copy with another version and says which one the terminal runs
    Given Claude Code 2.1.333 at "/opt/homebrew/bin/claude", which Alondra uses, and 2.1.355 at "~/tools/bin/claude", the first on the terminal's PATH
    When "alondra doctor" runs in English and in Spanish
    Then the line of the copies is a warning that reads "Alondra uses /opt/homebrew/bin/claude (2.1.333). There is another copy: ~/tools/bin/claude (2.1.355), the one this terminal runs" in English
    And it reads "Alondra usa /opt/homebrew/bin/claude (2.1.333). Hay otra copia: ~/tools/bin/claude (2.1.355), la que usa esta terminal" in Spanish
    And the fix it gives is for the user to do: "update or remove the copy you do not use" and "actualiza o quita la copia que no uses"
    And doctor's exit code is 0 and both copies are untouched

  @id:several-copies @unit
  Scenario: Every other copy is named, also one that does not say its version
    Given Codex 0.180.0 in use, a copy 0.163.0 and a copy that ends with an error when asked its version
    When "alondra doctor" runs in English
    Then the line of the copies is a warning that names the path of the three, with 0.180.0, 0.163.0 and "version unknown"
    And in Spanish the third reads "versión desconocida"

  @id:where-copies-are-looked-for @unit
  Scenario Outline: Copies are looked for in known folders only
    Given Claude Code 2.1.358 in use and a copy 2.1.291 in <place>
    When "alondra doctor" runs
    Then the copy 2.1.291 is <result>

    Examples:
      | place                                                               | result                |
      | a folder of the service's PATH, after the one in use                | named                 |
      | a folder that only the terminal's PATH has                          | named                 |
      | ~/.claude/local, which neither PATH has                             | named                 |
      | ~/.local/bin, which neither PATH has                                | named                 |
      | /opt/homebrew/bin or /usr/local/bin, which neither PATH has         | named                 |
      | any other folder of the home                                        | not named             |
      | a relative folder of the terminal's PATH                            | not named and not run |

  @id:not-another-copy @unit
  Scenario Outline: What is not a different version gives no warning
    Given Claude Code 2.1.358 in use and <second>
    When "alondra doctor" runs
    Then the line of the copies passes and names only the copy in use
    And each different file has been asked its version once

    Examples:
      | second                                          |
      | a link in another folder to the same file       |
      | the same folder twice, once in each PATH        |
      | another copy that is also 2.1.358               |

  @id:only-the-terminal-has-it @unit
  Scenario: A program only the terminal finds is named
    Given Codex connected, no Codex in the service's PATH, and 0.180.0 at "~/tools/bin/codex" in the terminal's PATH
    When "alondra doctor" runs in English and in Spanish
    Then the line about Codex fails as before
    And the line of the copies is a warning that reads "Alondra does not find Codex, but this terminal runs ~/tools/bin/codex (0.180.0)" and "Alondra no encuentra Codex, pero esta terminal usa ~/tools/bin/codex (0.180.0)"
    And Codex tasks do not start on that copy

  @id:settings-says-nothing @unit
  Scenario: Settings does not mention other copies
    Given Claude Code 2.1.333 in use and another copy 2.1.355
    When "Programs" is built
    Then it has one row for Claude Code, equal to the one it has when 2.1.333 is the only copy

  @id:minimum-is-not-up-to-date @unit
  Scenario: Reaching the minimum is not being up to date
    Given Claude Code 2.1.333, over the minimum Alondra needs, and 2.1.358 available
    When "alondra doctor", "alondra doctor --fix" and "alondra update --check" run in English and in Spanish
    Then no line about Claude Code holds "up to date" or "al día"
    And where Alondra checks only the minimum it reads "Claude Code 2.1.333 works with Alondra" and "Claude Code 2.1.333 funciona con Alondra"

  @id:unknown-newest-is-not-up-to-date @unit
  Scenario: Without knowing the newest version the command does not say up to date
    Given Codex 0.163.0 installed and a newest version that cannot be known and never was
    When "alondra update" runs in English and in Spanish
    Then its line reads "Codex: 0.163.0; can't tell the newest version" and "Codex: 0.163.0; no se puede saber la última versión"
