Feature: iPhone Duo
  The iPhone Duo has an outer display and an inner one that folds down the middle. While it is only
  partly open the system reserves a band along the crease. Tabs, the settings button and the back
  button are the system's own bars, which it places clear of the camera and of the crease.

  @unit
  Scenario Outline: Content ends where the crease begins while the phone is partly open
    Given a screen 867 points wide whose crease is <crease>
    When the screen is laid out
    Then its content is <width> points wide from the leading edge

    Examples:
      | crease                                                  | width |
      | a vertical band from 455.5 to 495.5 points, active      | 455.5 |
      | a vertical band from 455.5 to 495.5 points, not active  | 867   |
      | a horizontal band across the screen, active             | 867   |
      | a vertical band beyond the edge of the window, active   | 867   |
      | absent                                                  | 867   |

  @look
  Scenario: Nothing to read or press crosses the crease
    Criteria: in every capture of the partly open phone the text, cards and buttons of the screen are all on the left of the crease
    Criteria: the tabs and the settings or back button stay in the vertical bar at the right edge
    Criteria: in the captures of the outer display nothing is under the camera or the clock
    Evidence: docs/captures/iphone-duo/*.png
    Given an iPhone Duo open at 95 degrees, and one closed
    When Waiting for You, an open card, Tasks, New and the first screen are captured
    Then the partly open phone shows the whole screen on the left of the crease
    And the closed phone shows it clear of the camera

  @unit
  Scenario: Alondra can be open in two windows
    Given the iPhone app as it is built
    When the system reads what it allows
    Then it allows more than one window
    And it does not ask for the full screen
    And it allows portrait and both landscape orientations

  @unit
  Scenario Outline: The connection to the Mac lasts while a window is in front
    Given <before> windows of Alondra in front and connected to the Mac
    When one of them goes to the background
    Then the connection to the Mac <connection>

    Examples:
      | before | connection |
      | 2      | stays open |
      | 1      | is closed  |

  @unit
  Scenario: Writing in one window leaves the title of the other in place
    Given Waiting for You with no reply being written in it
    When the keyboard opens for another window
    Then the title "Waiting for You" is still shown
