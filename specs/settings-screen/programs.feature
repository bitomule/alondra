@spec:settings-screen.programs
Feature: Settings shows each program, its version and how to update it
  "Programs" is a screen of Settings in the terminal, the iPhone and the Mac. It has a row for each
  of Claude Code, Codex and Antigravity that is installed on that Mac, with its version, what is
  available, its button and how the last update ended, and the switch of the automatic mode. It
  belongs to the Mac it is opened for.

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
      | an update being installed                       | Updating…                              | Actualizando…                                   | none                 |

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
  Scenario: Pressing answers at once
    Given the screen open and a daemon that has not answered yet
    When the user presses Update
    Then the row changes at once and the button cannot be pressed again
    And if the daemon refuses it, the row goes back to what it was and says why

  @id:looks-right-everywhere @capture
  Scenario: The screen reads well in the terminal, the iPhone and the Mac
    Evidence: docs/captures/programs/*.png
    Criteria: every capture of the screen shows each installed program with its version and, when there is one, its new version and its button
    Criteria: one capture shows a program waiting for its turns with Cancel, one shows "from X to Y" and one shows why an update failed
    Criteria: one capture shows the quiet line in the header of the terminal and one in the "Settings" row of the iPhone and of the Mac
    Criteria: no text is cut off or overlaps another
    Given captures of a test Alondra with invented versions, in the terminal, the iPhone and the Mac, in English and in Spanish, and on the iPhone and the Mac in light and dark
    When a reader looks at them
    Then they find what can be updated, how to do it and how the last update ended without help
