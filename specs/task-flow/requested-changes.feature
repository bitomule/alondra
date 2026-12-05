@spec:task-flow.requested-changes
@decision:requested-changes-wait-in-alondra
Feature: Alondra keeps the changes asked for on a task's specs until they are sent
  A change the user asks of the agent on an element of a waiting plan or final delivery is kept
  with the task, tied to that element, until the user sends all of them together as the card's
  request for changes or drops them by approving. They survive a restart of the daemon, several
  clients add them at once, and they are sent once.

  @id:kept
  Scenario: A requested change is kept with its element
    Given a task whose plan waits for approval with the proposed scenario "billing.partial/at-once" titled "Two refunds at the same time"
    When the user asks for the change "What if a partial refund already exists?" on the element "scenario:billing.partial/at-once"
    Then the task holds one requested change with that element, the title "Two refunds at the same time", the text, who asked it and when
    And after the daemon starts again from its journal the task still holds it

  @id:older-state-reads
  Scenario: A state written before requested changes existed reads with none
    Given a journal written before this change, with a task whose plan waits
    When the daemon starts from it
    Then the task holds no requested change and its plan can be approved as before

  @id:edit-and-remove
  Scenario: A waiting change can be edited and removed
    Given a task with the requested change "What if a partial refund already exists?"
    When its text is changed to "And if two arrive at once?" and then it is removed
    Then the task first holds it with the new text and then holds no requested change

  @id:several-at-once
  Scenario: Two clients add changes at the same time
    Given a task whose plan waits
    When the terminal and the iPhone each ask for a change on the same element, and both arrive before either answer is returned
    Then the task holds both changes, in the order they arrived, and neither replaces the other

  @id:sent-together
  Scenario: Sending answers the card once with every change
    Given a task whose plan waits with the requested changes "What if a partial refund already exists?" on the scenario "Two refunds at the same time" and "Split this point in two" on the plan's passage "Point 2"
    When the user sends them
    Then the plan's card is answered with its option "Request changes" and the text lists "1. On the scenario “Two refunds at the same time” (billing.partial/at-once): What if a partial refund already exists?" and "2. On “Point 2”: Split this point in two"
    And in the same step the task holds no requested change

  @id:sent-once
  Scenario: Sending twice answers once
    Given a task whose 2 requested changes were just sent
    When the same sending arrives again
    Then it is refused with "These changes were already sent", the card holds one answer, and the agent receives the changes once

  @id:kept-across-a-new-plan
  Scenario: A new plan of the task keeps the waiting changes
    Given a task whose plan waits with 2 requested changes
    When the agent presents a new plan before they are sent
    Then the new plan's card holds the same 2 requested changes

  @id:orphaned
  Scenario: A change whose element is gone is kept, marked
    Given a requested change on the scenario "billing.partial/at-once" titled "Two refunds at the same time"
    When the agent proposes new specs that no longer hold that scenario
    Then the change is still kept, marked as orphaned, with the title "Two refunds at the same time"
    And sending it lists it with that title

  @id:approve-with-unsent
  Scenario Outline: Approving with unsent changes needs the choice to drop them
    Given a task whose plan waits with 3 requested changes
    When the plan is approved <how>
    Then <result>

    Examples:
      | how                         | result                                                                               |
      | without saying to drop them | it is refused with "3 requested changes were not sent", and the plan is not approved |
      | saying to drop them         | the plan is approved and the task holds no requested change                          |

  @id:delivery-has-its-own
  Scenario: A final delivery keeps its own changes
    Given a task whose final delivery waits for the user
    When the user asks for a change on the scenario "billing.partial/at-once" of its map and sends it
    Then the delivery is answered with its option "Request changes" holding that change, and no plan of the task is touched

  @id:limits
  Scenario Outline: Requested changes have limits
    Given a task whose plan waits with <held> requested changes
    When the user asks for the change <text>
    Then it is refused with <message> and the task still holds <held>

    Examples:
      | held | text                       | message                                                       |
      | 100  | "One more"                 | "At most 100 requested changes wait at once: send them first" |
      | 0    | ""                         | "Write what should change"                                    |
      | 0    | a text of 4,001 characters | "A requested change holds at most 4,000 characters"           |

  @id:dropped-when-the-task-ends
  Scenario: A task that ends drops its waiting changes
    Given a task with 2 requested changes
    When the task is cancelled
    Then it holds no requested change
