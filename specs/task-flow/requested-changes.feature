@spec:task-flow.requested-changes
@decision:requested-changes-wait-in-alondra
Feature: Alondra keeps the changes asked for on a task's specs until they are sent
  A change the user asks of the agent on an element of a waiting plan or final delivery is kept with
  the task, tied to that element, until the user sends all of them together as the card's request for
  changes or drops them by approving. An element of the specs is named by its Probata reference.
  The changes survive a restart of the daemon, several clients add them at once, and they are sent
  once.

  Background:
    Given a task of a Probata project whose plan waits for approval with the proposed scenario "billing/partial/at-once", titled "Two refunds at the same time"

  @id:kept @unit
  Scenario: A requested change is kept with its element
    When the user asks for the change "What if a partial refund already exists?" on that scenario
    Then the task holds one requested change with the reference "billing/partial/at-once", the title "Two refunds at the same time", the text, who asked it and when
    And it still holds it after the daemon starts again

  @id:older-state-reads @unit
  Scenario: A state written before requested changes existed reads with none
    Given that task was stored by a version without requested changes
    When the daemon starts from it
    Then the task holds no requested change and its plan can be approved as before

  @id:edited @unit
  Scenario: A waiting change can be edited
    Given the requested change "What if a partial refund already exists?"
    When its text is changed to "And if two arrive at once?"
    Then the task holds that one change with the new text and the same element

  @id:removed @unit
  Scenario: A waiting change can be removed
    Given the requested change "What if a partial refund already exists?"
    When the user removes it
    Then the task holds no requested change

  @id:several-at-once @unit
  Scenario: Two clients add changes at the same time
    When two terminals each ask for a change on the same element, and both arrive before either is answered
    Then the task holds both changes, in the order they arrived

  @id:sent-together @unit
  Scenario: Sending answers the card once with every change
    Given the requested changes "What if a partial refund already exists?" on that scenario and "Split this point in two" on the plan's passage "Point 2"
    When the user sends them
    Then the plan's card is answered with its option "Request changes", and its text lists each change by number with the title of its element, its Probata reference when it has one, and what was asked
    And in the same step the task holds no requested change

  @id:sent-once @unit
  Scenario: Sending twice answers once
    Given a task whose 2 requested changes were just sent
    When the same sending arrives again
    Then it is refused with "These changes were already sent", the card holds one answer, and the agent receives the changes once

  @id:kept-across-a-new-plan @unit
  Scenario: A new plan of the task keeps the waiting changes
    Given 2 requested changes
    When the agent presents a new plan before they are sent
    Then the new plan's card holds the same 2 requested changes

  @id:orphaned @unit
  Scenario: A change whose element is gone is kept, marked
    Given a requested change on that scenario
    When the agent proposes new specs in which Probata no longer reads "billing/partial/at-once"
    Then the change is still kept, marked as orphaned, with the title "Two refunds at the same time"
    And sending it lists it with that title

  @id:orphan-found-again @unit
  Scenario: An orphaned change whose element comes back is no longer orphaned
    Given an orphaned requested change on "billing/partial/at-once"
    When the agent proposes specs in which Probata reads that scenario again
    Then the change is kept and no longer marked as orphaned

  @id:approve-with-unsent @unit
  Scenario Outline: Approving with unsent changes needs the choice to drop them
    Given 3 requested changes
    When the plan is approved <how>
    Then <result>

    Examples:
      | how                         | result                                                                               |
      | without saying to drop them | it is refused with "3 requested changes were not sent", and the plan is not approved |
      | saying to drop them         | the plan is approved and the task holds no requested change                          |

  @id:delivery-has-its-own @unit
  Scenario: A final delivery takes requested changes too
    Given the plan was approved and the task's final delivery waits for the user
    When the user asks for a change on "billing/partial/at-once" of the delivery's map and sends it
    Then the delivery is answered with its option "Request changes" holding that change, and the approved plan stays approved

  @id:limits @unit
  Scenario Outline: Requested changes have limits
    Given <held> requested changes
    When the user asks for the change <text>
    Then it is refused with <message> and the task still holds <held>

    Examples:
      | held | text                       | message                                                       |
      | 100  | "One more"                 | "At most 100 requested changes wait at once: send them first" |
      | 0    | ""                         | "Write what should change"                                    |
      | 0    | a text of 4,001 characters | "A requested change holds at most 4,000 characters"           |

  @id:dropped-when-the-task-ends @unit
  Scenario: A task that ends drops its waiting changes
    Given 2 requested changes
    When the task is cancelled
    Then it holds no requested change
