@spec:program-updates.installing
@decision:programs-are-updated-by-their-own-updater
@decision:an-update-is-recorded-before-it-runs
Feature: Updating a program never cuts a turn
  The user presses Update and Alondra runs the program's own updater, or Homebrew when it came from
  there. Some installs put the new version beside the one in use: those run at once and the turns
  under way end on the version they started with. The others replace the program in use: Alondra
  waits for the turns of that program to end, holds the new ones until it finishes and then lets
  them go. A turn is also under way while it asks for a permission and while a command its node left
  running goes on. If a window of the user's own is using the program, Alondra says so and holds
  nothing. Each update is recorded before it runs, so a second press or a restart never makes two.

  @id:what-runs-for-each-install @unit
  Scenario Outline: Each kind of install has one command, and it waits only when it replaces the program
    Given <program> installed with <install>, one of its turns under way and a newer version
    When the user presses Update
    Then Alondra <moment> and runs "<command>"

    Examples:
      | program     | install                       | moment                       | command                                               |
      | Claude Code | its own installer             | does not wait                | claude update                                         |
      | Claude Code | npm                           | waits for the turn to end    | claude update                                         |
      | Claude Code | the Homebrew cask claude-code | waits for the turn to end    | /opt/homebrew/bin/brew upgrade --cask claude-code     |
      | Codex       | its own installer             | does not wait                | codex update                                          |
      | Codex       | npm                           | waits for the turn to end    | codex update                                          |
      | Codex       | Homebrew                      | waits for the turn to end    | /opt/homebrew/bin/brew upgrade --cask codex           |
      | Antigravity | its own installer             | waits for the turn to end    | agy update                                            |
      | Antigravity | Homebrew                      | waits for the turn to end    | /opt/homebrew/bin/brew upgrade --cask antigravity-cli |

  @id:beside-the-one-in-use @unit
  Scenario: An install that goes beside the one in use leaves the turns alone
    Given Claude Code 2.1.354 from its own installer with 3 turns under way
    When the user updates it to 2.1.358
    Then the 3 turns end on 2.1.354 with none interrupted
    And no turn is held, and the next session that starts runs 2.1.358

  @id:waits-for-the-turns @unit
  Scenario: An install that replaces the program waits for its turns and holds the new ones
    Given Codex from Homebrew with 2 turns under way, and a third Codex task about to take its turn
    When the user presses Update
    Then the row reads "Updates when 2 turns end" in English and "Se actualiza cuando acaben 2 turnos" in Spanish
    And the third task's turn does not start and brew has run 0 times
    And when both turns end, the resting Codex sessions are closed, brew runs once and then the third turn starts on the new version

  @id:what-counts-as-a-turn @unit
  Scenario Outline: What is under way is never cut
    Given Codex from Homebrew and a node of Codex that <doing>
    When the user presses Update
    Then brew runs only after <ends>

    Examples:
      | doing                                      | ends                                |
      | is answering                               | its turn ends                       |
      | waits for the user to allow a command      | the user answers and its turn ends  |
      | ended its turn and left a command running  | that command ends                   |
      | is the orchestrator and is answering       | its turn ends                       |

  @id:resting-session-does-not-wait @unit
  Scenario: A session at rest is closed and goes on later
    Given Codex from Homebrew and one Codex node at rest, with no turn and no command
    When the user presses Update
    Then its session is closed and brew runs at once
    And its next turn resumes the same conversation on the new version

  @id:held-turn-says-why @unit
  Scenario: A task held by an update says so, and the other programs go on
    Given Codex waiting to be updated, and in the queue a Codex task followed by a Claude task, with 2 free slots
    When the queue is looked at
    Then the Codex task reads "waits for Codex to be updated" in English and "espera a que se actualice Codex" in Spanish
    And the Claude task starts
    And no card is made

  @id:nothing-else-starts-it @unit
  Scenario: Nothing of Alondra starts a program while it is replaced
    Given brew replacing Codex
    When a Codex account is checked, its usage is read, its MCP servers are checked and the orchestrator on Codex receives a message
    Then "codex" is started 0 times until brew ends
    And then each of them runs once

  @id:updating-only-while-it-runs @unit
  Scenario Outline: It says that it updates only while the updater runs
    Given Codex from Homebrew with no turn under way and an update accepted
    When Alondra <does> before it starts brew
    Then the row reads "Preparing the update…" in English and "Preparando la actualización…" in Spanish, with Cancel
    And it reads "Updating…" and "Actualizando…", with no button, from when brew starts until it ends

    Examples:
      | does                                                 |
      | closes the resting Codex sessions                    |
      | looks whether another window uses Codex              |
      | asks again which version is the newest               |

  @id:cancel-while-it-waits @unit
  Scenario Outline: An update that has not begun can be cancelled
    Given Codex <waiting>, with another turn held
    When the user presses Cancel
    Then the held turn starts at once, brew has run 0 times and Update is offered again
    And once brew has begun there is no Cancel

    Examples:
      | waiting                                       |
      | waiting for 1 turn to end                     |
      | waiting for its resting sessions to be closed |

  @id:another-window-uses-it @unit
  Scenario Outline: A window of the user's own is respected
    Given Codex from Homebrew, and the user running "codex" in their own terminal <since>
    When Alondra is about to replace it
    Then brew runs 0 times and no turn is held any longer
    And the row reads "Another window is using Codex. Close it and press Retry" in English and "Otra ventana está usando Codex. Ciérrala y pulsa Reintentar" in Spanish
    And its button is "Retry" in English and "Reintentar" in Spanish

    Examples:
      | since                                          |
      | since before Update was pressed                |
      | since Alondra began to wait for its own turns  |

  @id:pressed-twice @unit
  Scenario Outline: Asking again never makes a second update
    Given an update of Codex that is <state>
    When Update is pressed again on the Mac and on a paired iPhone
    Then brew runs once in all
    And both show the same state

    Examples:
      | state                   |
      | waiting for its turns   |
      | being installed         |

  @id:one-at-a-time @unit
  Scenario: Two programs are updated one after the other
    Given Codex and Antigravity from Homebrew, with no turn under way
    When the user presses Update on both
    Then the second updater starts after the first ends
    And while the first runs, turns of the second program still start

  @id:restart-in-the-middle @unit
  Scenario Outline: A restart in the middle neither repeats the update nor leaves it hanging
    Given an update of Codex from 0.163.0 to 0.180.0 and the daemon stopped while <before>
    When the daemon starts again and <found>
    Then <result>
    And brew has run <runs> in all

    Examples:
      | before                       | found                                            | result                                                                    | runs    |
      | it waited for 1 turn         | that turn is still under way                     | it still waits for that turn and holds the new ones, and then installs it | 1 time  |
      | brew was running             | brew is still running                            | it waits for that brew to end and then says how it ended                  | 1 time  |
      | brew was running             | brew is gone and "codex --version" says 0.180.0  | it says "Updated from 0.163.0 to 0.180.0"                                 | 1 time  |
      | brew was running             | brew is gone and "codex --version" says 0.163.0  | it says that the update was cut off, and Retry is offered                 | 1 time  |
      | brew was running             | the Mac has restarted, another program has the process number brew had and "codex --version" says 0.180.0 | it says "Updated from 0.163.0 to 0.180.0" without waiting for that program | 1 time |
      | brew was running             | the Mac has restarted, another program has the process number brew had and "codex --version" says 0.163.0 | it says that the update was cut off, and Retry is offered, without waiting for that program | 1 time |

  @id:fails-inside-alondra @unit
  Scenario Outline: A failure inside Alondra does not leave the program updating for ever
    Given an update of Codex from 0.163.0 to 0.180.0 recorded as being installed, with 1 turn held
    When the part of Alondra that watches the updater fails <when> and "codex --version" says <version>
    Then the row says "<said>" once brew is not running, with the daemon still up
    And the held turn starts and brew has run <runs> in all

    Examples:
      | when                  | version | said                            | runs    |
      | before brew starts    | 0.163.0 | The update was cut off          | 0 times |
      | while brew is running | 0.163.0 | The update was cut off          | 1 time  |
      | while brew is running | 0.180.0 | Updated from 0.163.0 to 0.180.0 | 1 time  |

  @id:unreadable-record @unit
  Scenario: A record that cannot be read holds nothing
    Given a record of updates cut in half
    When the daemon starts
    Then no turn is held, the automatic mode is off and the next check fills the record again

  @id:says-from-and-to @unit
  Scenario: It ends by asking the program, not by believing the updater
    Given Codex 0.163.0 with 0.180.0 available
    When the updater ends well and "codex --version" answers 0.180.1
    Then the row reads "Updated from 0.163.0 to 0.180.1" in English and "Actualizado de la 0.163.0 a la 0.180.1" in Spanish, with its time
    And the held turns start and the models of the Codex accounts are read again

  @id:says-why-it-failed @unit
  Scenario Outline: An update that fails says why and lets the turns go
    Given Codex 0.163.0 from Homebrew with 0.180.0 available and 1 turn held
    When it is updated and <what happens>
    Then the row says "<said>" and the version that is installed
    And the held turn starts and its button is "Retry" in English and "Reintentar" in Spanish

    Examples:
      | what happens                                            | said                                             |
      | brew ends with an error whose last line is "No space"   | Not updated: No space                            |
      | brew ends well and "codex --version" still says 0.163.0 | Not updated: it is still 0.163.0                 |
      | brew ends well and "codex --version" does not answer    | Codex does not answer after the update           |
      | brew has not ended after 20 minutes                     | Not updated: it did not finish within 20 minutes |

  @id:retry @unit
  Scenario: Retry makes the same update again
    Given Codex 0.163.0 from Homebrew whose update to 0.180.0 failed with "No space"
    When the user presses Retry
    Then the row reads "Preparing the update…" in place of the failure
    And brew runs 1 more time, under the same rules as Update

  @id:checked-again-before-it-runs @unit
  Scenario: What was offered is checked again just before it runs
    Given Codex 0.180.0 offered and an update waiting for 1 turn
    When 0.181.0 becomes the newest, the catalog marks 0.181.0 as failing and the turn ends
    Then brew runs 0 times, no turn is held any longer and the row says that 0.181.0 is not offered and why

  @id:below-the-minimum-as-before @unit
  Scenario: A Claude Code below the minimum still updates itself, and never twice at once
    Given Claude Code 2.1.320, older than the 2.1.321 Alondra needs, and the automatic mode off
    When the daemon checks it while the user presses Update
    Then "claude update" runs once and both show how it ended
    And with nobody pressing anything it is updated just the same
