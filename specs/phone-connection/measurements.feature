@spec:phone-connection.measurements @bazel
Feature: The phone measures where the time of each screen goes
  The phone keeps how long its last requests took. For a screen it also keeps each part of the
  wait, from the tap to the content on screen, so a slow one says what was slow.

  Scenario Outline: A screen that opens leaves the time of each part
    Given a phone where a screen opens <from>
    When its content is on screen
    Then the measurement of that screen has the milliseconds from the tap to the content
    And it has those of <parts>
    And it holds no text of the screen and no name of the Mac

    Examples:
      | from                       | parts                                                                                                    |
      | from what the phone saved  | reading what was saved and drawing                                                                       |
      | asking the Mac             | finding the Mac, dialing, the hello, the first byte, the download, opening the seal, decoding and drawing |

  Scenario: The measurements shared before are still read
    Given a file of measurements written by a version without the parts
    When it is summarized
    Then its requests count with their total time and without parts

  Scenario Outline: Every attempt to connect leaves the time of each part
    Given a phone that tries to connect to a Mac
    When <ending>
    Then the measurement of that attempt says "<outcome>", why it failed when it did, and the milliseconds of <parts>

    Examples:
      | ending                                     | outcome | parts                                     |
      | the Mac answers its hello                  | ok      | finding the Mac, dialing and the hello    |
      | the Mac does not answer the dial in time   | failed  | finding the Mac and dialing               |
      | the Mac does not answer the hello in time  | failed  | finding the Mac, dialing and the hello    |
      | the phone cannot read its paired Macs      | failed  | reading the paired Macs                   |

  Scenario: Opening the app leaves the time until the Mac's first screen
    Given an app that opens or comes back to the front
    When the first screen the Mac sent after that is on screen
    Then a measurement has the milliseconds from the opening to that screen
    And it has those of reading the paired Macs, connecting, the Mac's first answer and drawing
