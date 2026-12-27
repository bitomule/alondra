@spec:app-resend.reads
Feature: The apps read again only what changed on the Mac
  The iOS and Mac apps keep one question open to the Mac: what changed since the versions they
  hold. The Mac names the views that did, and only those are read again, once each. Coming back
  after a while without connection is the same question, answered at once. The Mac's log says which
  kind of app made each request, so a burst can be told apart by who sent it.

  @unit
  Scenario: Reconnecting reads no view that stayed the same
    Given an app showing the queue in two places and an open card, all of them current
    When its connection to the Mac comes back and nothing changed on the Mac
    Then the app asks the Mac once what changed
    And 0 views are read

  @unit
  Scenario: A changed view is read once however many screens show it
    Given an app showing the queue in two places and an open card, all of them current
    When the queue changes 20 times on the Mac, each time after both places show the change before
    Then the queue is read 20 times and the card 0 times
    And both places show each change

  @unit
  Scenario Outline: A Mac that went back to an older version is read again as that version writes
    Given an app that announces to the Mac the kinds of content it can draw
    When its connection comes back to an older version that <answer>
    Then the app asks again without announcing them
    And it shows the views as the older version writes them

    Examples:
      | answer                                             |
      | no longer offers any of them                       |
      | refuses with status 400 a question that names them |

  @unit
  Scenario Outline: The line of a request in the Mac's log says which kind of app made it
    Given a paired device whose request to read the queue says its client is <client>
    When the Mac answers it
    Then the request's line in the log says "client=<logged>"
    And the line holds neither the device's id nor its name

    Examples:
      | client                  | logged  |
      | "ios"                   | ios     |
      | "mac"                   | mac     |
      | "tui"                   | tui     |
      | any other text, or none | unknown |
