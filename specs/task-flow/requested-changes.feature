@spec:requested-changes.requested-changes
@decision:requested-changes-wait-in-alondra
Feature: Alondra keeps the changes asked for on a task's specs until they are sent
  A change the user asks of the agent on an element of a waiting plan or final delivery is kept with
  the task, tied to that element, until the user sends all of them together as the card's request for
  changes or drops them by approving. An element of the specs is named by its Probata reference.
  Every way the user has to take a final delivery as good, accepting it, merging one of its pull
  requests or approving the plan a research delivers, is refused while changes wait unless it says
  to drop them, whichever client asks. Alondra merges nothing on its own while changes wait. A pull
  request merged on GitHub cannot be asked about: the changes still waiting go when the task ends.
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

  @id:delivery-refused-with-unsent @unit
  Scenario Outline: Taking a final delivery as good with unsent changes is refused
    Given a final delivery <delivery> that waits for the user with 3 requested changes
    When the user <act> without saying to drop them
    Then it is refused with "3 requested changes were not sent", <kept>, and the 3 changes still wait

    Examples:
      | delivery                                   | act                     | kept                               |
      | without pull requests                      | accepts it              | the delivery is not accepted       |
      | with the pull request "example/repo#7"     | accepts it              | no merge is authorized             |
      | with the pull request "example/repo#7"     | merges "example/repo#7" | no merge is authorized             |
      | with "example/repo#7" and "example/repo#8" | merges "example/repo#7" | no merge is authorized             |
      | with "example/repo#7" and "example/repo#8" | merges "example/repo#8" | no merge is authorized             |
      | of a research, with a plan                 | approves its plan       | no request is created for the plan |

  @id:delivery-dropping-unsent @unit
  Scenario Outline: Taking a final delivery as good saying to drop the unsent changes drops them
    Given a final delivery <delivery> that waits for the user with 3 requested changes
    When the user <act> saying to drop them
    Then <result>, and in the same step the task holds no requested change

    Examples:
      | delivery                               | act                     | result                                      |
      | without pull requests                  | accepts it              | the delivery is accepted                    |
      | with the pull request "example/repo#7" | accepts it              | the merge of "example/repo#7" is authorized |
      | with the pull request "example/repo#7" | merges "example/repo#7" | the merge of "example/repo#7" is authorized |
      | of a research, with a plan             | approves its plan       | one request is created for the plan         |

  @id:dropped-for-every-pull-request @unit
  Scenario: Dropping the changes on one pull request drops them for the others
    Given a final delivery with "example/repo#7" and "example/repo#8", whose 3 requested changes the user dropped by merging "example/repo#7"
    When the user merges "example/repo#8" without saying to drop anything
    Then the merge of "example/repo#8" is authorized

  @id:auto-merge-waits @unit
  Scenario Outline: Alondra does not merge on its own while changes wait
    Given a request with automatic merge whose final delivery with "example/repo#7" holds 1 requested change
    And "example/repo#7" <moment>
    When Alondra looks at "example/repo#7" to merge it
    Then "example/repo#7" is not merged and the change still waits

    Examples:
      | moment                                                                               |
      | has just passed its checks                                                           |
      | already waited to be merged by Alondra on its own when the user asked for the change |

  @id:auto-merge-goes-on @unit
  Scenario: Removing the last waiting change lets Alondra merge on its own again
    Given a request with automatic merge whose final delivery with "example/repo#7" passed its checks and holds 1 requested change
    When the user removes that change
    Then Alondra merges "example/repo#7" without another step of the user

  @id:merged-on-github @unit
  Scenario: Changes still waiting when the last pull request is merged on GitHub go with the task
    Given a final delivery with only "example/repo#7" and 2 requested changes
    When Alondra observes "example/repo#7" merged on GitHub and the task ends
    Then the task is done and holds no requested change
    And its agent received neither of the 2 changes

  @id:merged-on-github-one-of-several @unit
  Scenario: Changes keep waiting while another pull request of the delivery is open
    Given a final delivery with "example/repo#7" and "example/repo#8" and 2 requested changes
    When Alondra observes "example/repo#7" merged on GitHub
    Then the 2 changes still wait, and merging "example/repo#8" without saying to drop them is refused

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
