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
