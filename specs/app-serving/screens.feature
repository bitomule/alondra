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

  Scenario: Screens asked for at once do not wait for each other
    Given a Mac where 3 screens are being read and do not end
    When a paired phone asks for its Home
    Then it is answered with status 200 while those 3 go on

  Scenario: What several screens share is read once
    Given a Mac that has just stored a change
    When 5 different screens are asked for at once
    Then what the 5 share is read from the database once

  Scenario: A change that is not about tasks does not read their history again
    Given a Mac with 1,000 ended tasks that has answered a Home
    When the Mac stores what a node did, without changing any task, and the phone asks for its Home again
    Then the Home is answered reading 0 rows of the history of the tasks

  Scenario: The threads that answer the apps go before the builds
    Given a Mac that answers a screen
    When it reads the database for it, draws it and sends it
    Then each of the 3 runs on a thread with the macOS quality of service "user initiated"

  Scenario Outline: The log says when it took long to say what changed
    Given an app that asks what changed, and a Mac that works <worked> on the answer after waiting 20 seconds for a change
    When the Mac answers it
    Then the log has <lines> slow screen line that names "changes" and the milliseconds it waited for a turn, waited for the database, read and drew

    Examples:
      | worked           | lines |
      | 999 milliseconds | 0     |
      | 1 second         | 1     |
