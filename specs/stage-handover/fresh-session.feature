@spec:stage-handover.fresh-session
@decision:a-new-session-per-round
Feature: Each round of work starts a new session
  An implementer or a validator never carries its conversation into another round. Every time work
  comes back to an implementer (sent back by a validator, changes the user asked for on its pull
  request, conflicts, a failed merge) or goes to a validator again (a new round, or the commit it
  validates moved), Alondra starts a new session from the handover packet. A task without stages
  does the same when its delivered work comes back. Inside a round the same session goes on:
  answers to its cards, the end of a wait and the outcome of its commands reach it where it is.

  @id:sent-back-new-implementer @unit
  Scenario: Work a validator sent back starts a new implementer session
    Given a task in stages whose implementer worked in session "s1" and whose validator sent round 1 back
    When the implementer starts on round 2
    Then it runs in a new session started from the handover packet, with the failed validations whole
    And session "s1" receives no more messages

  @id:returned-after-delivery-new-implementer @unit
  Scenario Outline: Work that comes back after a delivery starts a new implementer session
    Given a task in stages whose implementer worked in session "s1" and whose pull request was delivered
    When <what comes back>
    Then an implementer starts in a new session from the handover packet, which says what came back
    And session "s1" receives no more messages

    Examples:
      | what comes back                                     |
      | the user asks for changes on the pull request       |
      | Alondra finds conflicts with the base branch        |
      | the merge fails                                     |

  @id:moved-head-new-validator @unit
  Scenario: A validator whose commit moved is replaced by a new session
    Given the validator of round 1 works in session "v1" on commit "c1"
    When the task's branch moves to commit "c2"
    Then a validator starts in a new session from the handover packet on commit "c2"
    And session "v1" receives no more messages

  @id:unstaged-returned-new-session @unit
  Scenario: Delivered work that comes back to a task without stages starts a new session
    Given a task without stages whose agent worked in session "s1" and delivered its pull request
    When the user asks for changes on the pull request
    Then the agent starts in a new session from a handover packet with the task's records and what came back
    And session "s1" receives no more messages

  @id:same-round-same-session @unit
  Scenario Outline: Inside a round the same session goes on
    Given an implementer working in session "s1" on round 1
    When <event>
    Then the message reaches session "s1"

    Examples:
      | event                                         |
      | the user answers one of its cards             |
      | the tasks it waits for end                    |
      | the commands it handed to Alondra end         |
      | Alondra resumes it after a pause              |
