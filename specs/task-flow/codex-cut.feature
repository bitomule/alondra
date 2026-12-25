@spec:task-flow.codex-cut
@decision:a-cut-codex-turn-goes-on-by-its-cause
Feature: A turn Codex cuts by itself goes on, or asks the user, by its cause
  Codex can end a task's turn without the user or Alondra asking for it. What happens next depends
  on why, read from the typed events of Codex and never from its text. When Codex's automatic
  approval reviewer stopped the turn, the node is told which actions were refused and goes on
  another way. When nothing explains the cut, the turn goes on in the same conversation at most 2
  times in 10 minutes. When a failure that passes by itself ended it, such as an overloaded server
  or a dropped connection, it goes on after a wait that grows, at most 5 times in a row. Past those
  limits one card asks the user whether Codex tries once more or the task moves to Claude.

  @id:reviewer-stop-tells-the-node @unit
  Scenario: The node is told what the approval reviewer refused, and nobody is asked
    Given a task whose node runs a turn on Codex
    When Codex's approval reviewer refuses "docker system prune -af" and "rm -rf build" and stops that turn
    Then the node gets a message that says the user did not interrupt it and lists both actions as refused
    And the message tells it not to run them again as they are, to go on another way or to ask the user
    And the user has no new card

  @id:reviewer-stops-are-not-counted @unit
  Scenario: Stops of the approval reviewer never add up to a card
    Given a task whose node runs a turn on Codex
    When the approval reviewer stops 4 turns of it in the same minute
    Then the node goes on after each one and the user has no new card

  @id:unexplained-cut-goes-on-twice @unit
  Scenario: The third cut nothing explains in 10 minutes asks the user
    Given a task whose node runs a turn on Codex
    When Codex cuts its turns at minutes 0, 4 and 9 without a reason
    Then after the first and the second the node is told that Codex cut its turn and to check what was already done before repeating anything
    And after the third the user gets exactly one card, titled "Codex cut the turn 3 times" in English and "Codex ha cortado el turno 3 veces" in Spanish
    And its options are "Carry on" and "Move to Claude" in English, "Seguir" and "Pasar a Claude" in Spanish

  @id:cuts-far-apart-go-on @unit
  Scenario: Cuts that never add up to 3 in 10 minutes ask nobody
    Given a task whose node runs a turn on Codex
    When Codex cuts its turns at minutes 0, 4, 11, 20 and 31 without a reason
    Then the node goes on after each one and the user has no new card

  @id:carry-on-is-one-more-try @unit
  Scenario: Carry on buys one more try
    Given the card of a task whose turn Codex cut at minutes 0, 4 and 9
    When the user answers "Carry on" and Codex cuts the next turn 30 seconds later without a reason
    Then the node went on once and the user gets the card again

  @id:move-to-claude-goes-on-there @unit
  Scenario: Move to Claude closes the card and the task goes on with Claude
    Given the card of a task whose turn Codex cut 3 times, with a Claude account that can take the task
    When the user answers "Move to Claude"
    Then the card is closed and the task moves to that Claude account
    And the Claude node is told that Codex kept cutting the turns and to check what was already done before repeating anything
    And while the task is still on Codex that answer is refused with "invalid_input"

  @id:without-a-claude-account @unit
  Scenario: Without a signed-in Claude account the card only offers to carry on
    Given a task on Codex and no signed-in Claude account
    When Codex cuts its turn 3 times in 10 minutes without a reason
    Then the only option of the card is "Carry on"

  @id:passing-failure-waits-and-goes-on @unit
  Scenario: A failure that passes goes on after a growing wait, and the sixth in a row asks the user
    Given a task whose node runs a turn on Codex
    When 6 turns in a row end on a failure that passes
    Then after the first five the node goes on 2, 4, 8, 16 and 30 seconds later
    And during each wait the task reads "Codex API · retries by itself" in English and "API de Codex · reintenta sola" in Spanish
    And after the sixth the user gets a card titled "Codex keeps failing" in English and "Codex sigue fallando" in Spanish, with the same two options

  @id:finished-turn-starts-the-count-again @unit
  Scenario: A turn that ends well starts the count of failures again
    Given a task whose last 4 turns on Codex ended on a failure that passes
    When its next turn ends well and the one after ends on a failure that passes
    Then that failure counts as the first in a row

  @id:message-takes-the-place-of-the-retry @unit
  Scenario: A message during the wait takes the place of the retry
    Given a task that waits after a failure that passes
    When the user sends it "Use the cached build" and then the wait ends
    Then the node gets that message and no second one for the retry

  @id:wait-survives-a-restart @unit
  Scenario: A wait goes on after the daemon restarts
    Given a task that waits 2 seconds after a failure that passes and had 1 unexplained cut before
    When the daemon stops and reads its data again
    Then the task still waits until the same moment, with the same counts of failures and cuts

  @id:asked-for-cut-stays-an-interruption @unit
  Scenario: A cut the user asked for stays an interruption
    Given a task whose node runs a turn on Codex
    When the user interrupts it and Codex reports the turn as interrupted
    Then the task is paused, nothing is sent to the node and no cut is counted

  @id:reviewer-read-from-typed-events @unit
  Scenario: The reviewer's stop is read from the events of that same turn
    Given a turn with refused reviews and a warning of the approval reviewer about its conversation
    When Codex reports the turn as interrupted
    Then the turn ends as stopped by the reviewer, with the refused actions of that turn
    And an interrupted turn whose only refused review is of another turn, or whose only warning is about another conversation, ends as a cut nothing explains

  @id:which-failures-pass @unit
  Scenario Outline: Which failures of Codex pass by themselves
    Given a turn that fails with the Codex error "<error>" and the HTTP status "<status>"
    When Alondra reads how it ended
    Then it <reads as> a failure that passes

    Examples:
      | error                         | status | reads as         |
      | serverOverloaded              | none   | reads as         |
      | httpConnectionFailed          | 503    | reads as         |
      | responseStreamDisconnected    | none   | reads as         |
      | httpConnectionFailed          | 408    | reads as         |
      | httpConnectionFailed          | 401    | does not read as |
      | responseTooManyFailedAttempts | 429    | does not read as |

  @id:played-from-a-recorded-run @unit
  Scenario: A whole conversation with a reviewer's stop and three cuts leaves one card
    Given a recorded conversation of Codex whose reviewer stops the first turn and whose next 3 turns are cut without a reason
    When the daemon plays it for a task
    Then the inbox on iPhone and in the terminal holds one card about it, "Codex cut the turn 3 times"
    And exactly one push about that card is sent
