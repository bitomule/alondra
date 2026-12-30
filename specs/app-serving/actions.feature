@spec:app-serving.actions
@decision:apps-are-served-apart @bazel
Feature: What the user does in an app goes before the writes of the nodes
  Only one change is stored at a time. What the user does goes in as soon as the change being
  stored ends, before those of the nodes that already wait. A request the Mac cannot take yet is
  told so, and the app sends it again; it is refused only when the request itself is wrong.

  Scenario: An answer goes before the changes of the nodes that wait
    Given a change of a node being stored and 20 more of other nodes waiting
    When the user answers a card from a phone
    Then the answer is stored right after the change being stored and before the 20 that waited
    And the 20 are then stored in the order they arrived

  Scenario: Answers keep their pace while nodes write without a pause
    Given 20 nodes that write without a pause, each change taking 100 milliseconds of a simulated clock
    When a phone sends 100 answers, one after another
    Then at least 99 of them are stored less than 2 seconds of that clock after they arrive
    And at least 1 change of a node is stored between every 10 answers

  Scenario: An answer does not wait for a merge that is still going on
    Given the user's approval of a pull request whose merge on GitHub has not ended
    When the user answers another card from the same phone
    Then that answer is stored before the merge ends

  Scenario: Two actions on the same card are done in the order they arrived
    Given an action on a card that has not ended
    When a second action on the same card arrives
    Then the second begins after the first ends

  Scenario: Taking an action reads no action taken before
    Given a Mac that keeps 20,000 requests answered before, with their answers
    When a phone sends a new action
    Then the Mac takes it without going through the list of those requests

  Scenario Outline: The log says what a slow action waited for
    Given an action of the user that takes <time>, 900 milliseconds of them waiting for other work to let it write
    When the Mac answers it
    Then the log has <lines> line that names the kind of action, the milliseconds it took, the milliseconds it waited and the work it waited for
    And that line holds no text the user wrote

    Examples:
      | time             | lines |
      | 999 milliseconds | 0     |
      | 1 second         | 1     |

  Scenario: A request that finds no room is told the Mac is busy and is done once
    Given a Mac already handling as many requests as it keeps at a time
    When a phone sends an answer to a card
    Then the phone gets status 503 with "busy", and nothing of the request is stored
    And when there is room and the phone sends the same answer again, it is done once

  Scenario Outline: Status 400 is only for a request that is wrong
    Given a request of a paired phone where <cause>
    When the Mac answers it
    Then the answer has status <status> and says "<code>"

    Examples:
      | cause                                         | status | code     |
      | the sealed content is not a request           | 400    | rejected |
      | the Mac has no room to take it                | 503    | busy     |
      | the Mac's list of requests cannot be written  | 503    | busy     |
