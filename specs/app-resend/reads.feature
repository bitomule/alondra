@spec:app-resend.reads @bazel
Feature: The apps read again only what changed on the Mac
  The iOS and Mac apps keep one question open to the Mac: what changed since the versions they
  hold. The Mac names the views that did, and only those are read again, once each. Coming back
  after a while without connection is the same question, answered at once; the open views are asked
  for beside it, each with the version the app holds, so a slow answer to one never holds the other.
  The Mac's log says which kind of app made each request, so a burst can be told apart by who sent it.
  Leaving a screen and coming back to it is no change, and neither is something that happened
  elsewhere in Alondra.

  Scenario: Reconnecting reads no view that stayed the same
    Given an app showing the queue in two places and an open card, all of them current
    When its connection to the Mac comes back and nothing changed on the Mac
    Then the app asks the Mac once what changed, and once for each of the 2 open views with the version it holds
    And the Mac sends the content of 0 views

  Scenario: A read in progress goes on when the app asks again what changed
    Given an app reading the queue
    When another screen opens and the app asks again what changed
    Then the Mac gets 1 request for the queue, and its answer is shown

  Scenario: A changed view is read once however many screens show it
    Given an app showing the queue in two places and an open card, all of them current
    When the queue changes 20 times on the Mac, each time after both places show the change before
    Then the queue is read 20 times and the card 0 times
    And both places show each change

  Scenario Outline: Coming back to a screen that stayed the same reads nothing
    Given the <app> app, connected, showing a task that stays the same on the Mac
    When the person leaves the task and opens it again 10 times
    Then the task is read once in all
    And each time it is shown at once, as current

    Examples:
      | app    |
      | iPhone |
      | Mac    |

  Scenario: A screen that changed while it was closed is read once on coming back
    Given an app, connected, that showed a task and left it
    When the task changes 3 times on the Mac and then the person opens it again
    Then the task is read once after it was left
    And it is shown with the last change

  Scenario Outline: What happens elsewhere in Alondra leaves the other screens unread
    Given an app showing <screen>, current
    When a command that changes nothing <screen> shows is carried out on the Mac
    Then the Mac names 0 views as changed
    And 0 views are read

    Examples:
      | screen                     |
      | a task                     |
      | a request                  |
      | the form of a new request  |
      | the form of a new schedule |
      | the accounts               |
      | the state of the Mac       |

  Scenario Outline: Unfolded ended work stays in place while the list changes
    Given the <app> app showing Tasks with the first 40 of 45 delivered requests unfolded
    When a task in Active changes its state
    Then the 40 delivered requests stay on screen from before the change until after it
    And the Mac sends none of them again

    Examples:
      | app    |
      | iPhone |
      | Mac    |

  Scenario Outline: A Mac that went back to an older version is read again as that version writes
    Given an app that announces to the Mac the kinds of content it can draw
    When its connection comes back to an older version that <answer>
    Then the app asks again without announcing them
    And it shows the views as the older version writes them

    Examples:
      | answer                                             |
      | no longer offers any of them                       |
      | refuses with status 400 a question that names them |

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
