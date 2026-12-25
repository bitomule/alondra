@spec:program-updates.automatic
@decision:an-update-is-recorded-before-it-runs
Feature: The automatic mode installs a new version without being asked
  Each Mac has a switch, off until the user turns it on. When it is on, a new version of Claude Code,
  Codex or Antigravity is installed 24 hours after that Mac first saw it, time enough for the
  catalog to mark it if it fails. It never holds a turn to make room for itself: if the install
  replaces the program in use it waits for a moment with no turn of that program, and if it goes
  beside it there is nothing to wait for. It has nothing to do with the automatic update of Alondra.

  @id:off-by-default @unit
  Scenario: Nothing is installed until the user turns it on
    Given a new install of Alondra and Codex 0.180.0 available for 10 days
    When the checks run
    Then the switch is off and no updater has run

  @id:a-day-after-it-is-seen @unit
  Scenario Outline: A version waits 24 hours since this Mac first saw it
    Given the switch on, no turn under way and Codex 0.180.0 first seen at 10:00
    When <event>
    Then <result>

    Examples:
      | event                                                         | result                                          |
      | it is 09:59 the next day                                      | no updater has run                              |
      | it is 10:00 the next day                                      | Codex is updated                                |
      | the daemon restarts at 20:00 and it is 10:00 the next day     | Codex is updated                                |
      | 0.181.0 is seen at 20:00 and it is 10:00 the next day         | no updater has run until 20:00                  |
      | the switch was off and is turned on at 12:00 the next day     | Codex is updated at 12:00                       |

  @id:a-moment-without-turns @unit
  Scenario: An install that replaces the program waits for a free moment and holds nobody
    Given the switch on, Codex 0.180.0 from Homebrew due, and 1 Codex turn under way
    When a second Codex turn asks to start, and later both end
    Then the second turn starts at once
    And brew runs when the last of them ends
    And a turn that asks to start while brew runs starts when it ends

  @id:beside-needs-no-moment @unit
  Scenario: An install that goes beside the one in use does not wait for the turns
    Given the switch on, Claude Code 2.1.358 due from its own installer, and 4 Claude turns under way
    When the 24 hours are over
    Then "claude update" runs with the 4 turns under way and none is interrupted

  @id:never-a-failing-version @unit
  Scenario: A version marked during the wait is not installed
    Given the switch on and Codex 0.181.0 first seen 23 hours ago
    When the catalog marks 0.181.0 as failing and the 24 hours are over
    Then no updater has run and the row says why it is not offered

  @id:tried-once @unit
  Scenario: A version that failed is not tried again on its own
    Given the switch on and an automatic update to Codex 0.180.0 that failed
    When 7 days pass and the daemon restarts
    Then no updater has run again and the row still says why it failed and offers Update
    And 0.181.0 is tried 24 hours after it is seen

  @id:another-window-waits @unit
  Scenario: A window of the user's own puts it off in silence
    Given the switch on, Codex 0.180.0 from Homebrew due, and the user running "codex" in their own terminal
    When the 24 hours are over, and the window is closed before the next check
    Then brew has run 0 times while the window was open and runs at the next check

  @id:switched-off-while-it-waits @unit
  Scenario: Turning it off stops what it had pending
    Given the switch on and an update of Codex due that waits for a free moment
    When the user turns the switch off and the turns end
    Then no updater has run and Update is still offered

  @id:apart-from-alondras-own @unit
  Scenario Outline: Its switch and the one of Alondra's own updates do not touch each other
    Given the automatic update of Alondra <alondra> and this switch <programs>, with Alondra 0.4.0 and Codex 0.180.0 due
    When the checks run
    Then <installed> is installed

    Examples:
      | alondra | programs | installed           |
      | on      | off      | only Alondra 0.4.0  |
      | off     | on       | only Codex 0.180.0  |
