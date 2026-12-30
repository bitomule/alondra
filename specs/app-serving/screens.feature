@spec:app-serving.screens
@decision:apps-are-served-apart @bazel
Feature: The Mac serves the apps' screens apart from its own work
  The Mac launches nodes, watches them and stores what they do while the apps ask it for their
  screens. That work can hold the database or keep every thread busy for seconds. A screen never
  waits for it.

  Scenario Outline: A screen is answered while other work goes on
    Given a Mac where <work> and does not end
    When a paired phone asks for its Home, its tasks and a card
    Then the 3 are answered with status 200 while that work goes on

    Examples:
      | work                                                               |
      | the Mac's own work reads the database                              |
      | the Mac's own work writes to the database                          |
      | the Mac's own work keeps busy every thread that work has           |
      | as many nodes as are answered at a time read their task or specs   |

  Scenario: A screen shows what was last stored when it was asked for
    Given a card a phone has just answered
    When the phone asks for its Home after the Mac confirmed the answer
    Then that card is no longer waiting in it

  Scenario Outline: The log says what a slow screen waited for
    Given a request for a screen that takes <time> to answer, all of it waiting for its turn to read
    When the Mac answers it
    Then the log has <lines> line that names the screen and the milliseconds it waited for a turn, waited for the database, read and drew
    And that line holds no text of any card

    Examples:
      | time             | lines |
      | 999 milliseconds | 0     |
      | 1 second         | 1     |
