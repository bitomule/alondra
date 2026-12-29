@spec:settings-screen.programs
Feature: Settings shows each program, its version and how to update it
  "Programs" is a screen of Settings in the terminal, the iPhone and the Mac. It has a row for each
  of Claude Code, Codex and Antigravity that is installed on that Mac, with its version, what is
  available, its button and how the last update ended, and the switch of the automatic mode. It
  belongs to the Mac it is opened for. Each program is in one state at a time, and its row is the
  only place that tells it: "Updating…" means that its updater is running on that Mac.

  @id:each-state-of-a-program @bazel
  Scenario Outline: The row says where the program is and offers only what can be done
    Given Codex 0.163.0 installed and <state>
    When the screen is built
    Then its row reads "<english>" in English and "<spanish>" in Spanish
    And its action is <action>

    Examples:
      | state                                           | english                                | spanish                                         | action               |
      | nothing newer                                   | 0.163.0 · up to date                   | 0.163.0 · al día                                | none                 |
      | 0.180.0 available, which brings "GPT-9 Nova"    | 0.163.0 · 0.180.0 available, with GPT-9 Nova | 0.163.0 · 0.180.0 disponible, con GPT-9 Nova | Update or Actualizar |
      | an update that waits for 1 turn                 | Updates when 1 turn ends               | Se actualiza cuando acabe 1 turno               | Cancel or Cancelar   |
      | an update that waits for the one of Antigravity | Updates after Antigravity              | Se actualiza después de Antigravity             | Cancel or Cancelar   |
      | an update accepted whose updater has not started, with nothing to wait for | Preparing the update… | Preparando la actualización… | Cancel or Cancelar |
      | an update whose updater is running              | Updating…                              | Actualizando…                                   | none                 |
      | an update that failed with "No space"           | 0.163.0 · Not updated: No space        | 0.163.0 · No se actualizó: No space             | Retry or Reintentar  |

  @id:when-it-was-checked @bazel
  Scenario: The screen says when it last looked and can look now
    Given the last check 12 minutes ago
    When the screen is built in English and the user presses "Check now"
    Then it read "Checked 12 minutes ago"
    And one check runs, however many times it is pressed while it runs

  @id:switch @bazel
  Scenario: The automatic mode has its switch and says what it does
    Given a Mac where nobody has touched it
    When the screen is built in English and in Spanish
    Then "Update programs automatically" and "Actualizar los programas automáticamente" are off
    And its footer says that it waits 24 hours, never cuts a turn, and that Alondra's own updates are apart
    And once turned on it stays on after the daemon restarts

  @id:from-an-iphone @bazel
  Scenario: The iPhone chooses only the program
    Given a paired iPhone with the screen of a Mac open
    When it presses Update on Codex
    Then what it sends names the action, the program "codex" and that Mac's daemon, with no command, version or address
    And a request that names any other program is refused and nothing runs
    And a second Mac paired with the same iPhone updates nothing

  @id:instant-answer @bazel
  Scenario Outline: Pressing answers at once
    Given the screen open in English, a row that offers <button> and a daemon that has not answered yet
    When the user presses <button>
    Then the row reads "Preparing the update…" at once and has no button until the daemon answers
    And if the daemon refuses it, the row goes back to what it was, with <button>, and says why

    Examples:
      | button |
      | Update |
      | Retry  |

  @id:only-the-row-tells-it @bazel
  Scenario: The row is the only place that tells how an update goes
    Given the screen open and an update of Codex from 0.163.0 to 0.180.0 that the daemon accepted
    When it is prepared, installed and ends well
    Then the row reads in turn "Preparing the update…", "Updating…" and "Updated from 0.163.0 to 0.180.0"
    And the count of notices shown outside the row is 0 from the press to the end

  @id:each-step-arrives @bazel
  Scenario: Each step reaches an open screen by itself
    Given the screen open on a paired iPhone and an update of Codex accepted
    When its updater starts and later ends
    Then the daemon announces a new reading of the screen at each of the 2 steps, with nobody pressing anything

  @id:reading-that-fails @bazel
  Scenario Outline: A reading that fails does not leave the row in its provisional state
    Given an update of Codex that the daemon accepted, and a first reading of the screen after it that failed
    When <what happens> and the reading says "0.180.0 · up to date"
    Then the screen is read again without a press and the row reads "0.180.0 · up to date"

    Examples:
      | what happens                               |
      | the daemon announces a change              |
      | the connection with the Mac comes back     |
      | the user leaves the screen and opens it    |

  @id:looks-right-everywhere @capture
  Scenario: The screen reads well in the terminal, the iPhone and the Mac
    Evidence: docs/captures/programs/*.png
    Criteria: every capture of the screen shows each installed program with its version and, when there is one, its new version and its button
    Criteria: one capture shows a program waiting for its turns with Cancel, one shows "from X to Y" and one shows why an update failed with Retry
    Criteria: one capture shows a program being prepared with Cancel and one shows a program being updated with no button
    Criteria: one capture shows the quiet line in the header of the terminal and one in the "Settings" row of the iPhone and of the Mac
    Criteria: no text is cut off or overlaps another
    Given captures of a test Alondra with invented versions, in the terminal, the iPhone and the Mac, in English and in Spanish, and on the iPhone and the Mac in light and dark
    When a reader looks at them
    Then they find what can be updated, how to do it and how the last update ended without help
