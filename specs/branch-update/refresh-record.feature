@spec:branch-update.refresh-record
@decision:a-branch-update-is-recorded-before-it-is-pushed
Feature: A branch update is recorded before it is pushed and carries the delivery to its new head
  Pushing a delivered pull request brought up to date with its base changes the
  head the delivery, the user's acceptance and the authorization to merge were given at. Alondra
  records what it is about to push before it pushes, so that the first reading of GitHub that
  sees the new head recognizes it as Alondra's own and moves the delivery, the acceptance and the
  authorization to it, instead of taking them away as it does for any head nobody announced. An
  update is planned, then pushed once GitHub reports the new head, and ends settled or dropped;
  there is one per pull request at a time, and it survives a restart of the daemon. When the new
  head owes something, settling the update and handing the delivery back to its node are one
  step: no restart can leave the update settled and the delivery still due to merge.

  Background:
    Given task "t1" delivered pull request 7 at the head "aaaa", and the user accepted that delivery and authorized its merge at "aaaa"

  @id:recorded-before-the-push
  Scenario: An update is recorded as planned, one at a time per pull request
    When Alondra records an update of pull request 7 from "aaaa" to "bbbb"
    Then the update of pull request 7 is planned
    And recording another update of pull request 7 is refused while that one is planned
    And the delivery, the acceptance and the authorization are still at "aaaa" and valid

  @id:from-the-head-it-holds
  Scenario: An update that does not start at the head Alondra holds is refused
    When Alondra records an update of pull request 7 from "cccc" to "bbbb"
    Then the command is refused
    And pull request 7 has no update

  @id:observed-head-moves-the-delivery
  Scenario: GitHub reporting the planned head moves the delivery and the authorization to it
    Given an update of pull request 7 from "aaaa" to "bbbb" is planned
    When Alondra observes pull request 7 at the head "bbbb"
    Then the update of pull request 7 is pushed
    And the delivery targets pull request 7 at "bbbb"
    And the acceptance of the delivery is still valid
    And the authorization to merge is valid at "bbbb" and the pull request is due to merge at "bbbb"

  @id:another-head-takes-them-away
  Scenario: A head nobody announced takes the acceptance and the authorization away and drops the update
    Given an update of pull request 7 from "aaaa" to "bbbb" is planned
    When Alondra observes pull request 7 at the head "dddd"
    Then the update of pull request 7 is dropped
    And the acceptance of the delivery is no longer valid
    And the authorization to merge is no longer valid

  @id:unannounced-head-takes-them-away
  Scenario: Without an update recorded, a new head takes the acceptance and the authorization away as before
    When Alondra observes pull request 7 at the head "bbbb"
    Then the acceptance of the delivery is no longer valid
    And the authorization to merge is no longer valid

  @id:settled-only-after-the-push
  Scenario: An update settles only once it is pushed, and drops only while it is planned
    Given an update of pull request 7 from "aaaa" to "bbbb" is planned
    Then settling the update of pull request 7 is refused
    When Alondra observes pull request 7 at the head "bbbb"
    Then dropping the update of pull request 7 is refused
    When Alondra settles the update of pull request 7
    Then the update of pull request 7 is settled
    And recording another update of pull request 7 from "bbbb" to "eeee" is accepted

  @id:settled-with-its-hand-back
  Scenario: An update whose new head owes something settles in the same step that hands the delivery back
    Given an update of pull request 7 from "aaaa" to "bbbb" is planned
    And Alondra observes pull request 7 at the head "bbbb"
    When Alondra settles the update of pull request 7 and hands the delivery back with "Validate billing/unit again"
    Then the update of pull request 7 is settled
    And the delivery at "bbbb" is handed back to the node with "Validate billing/unit again"
    And pull request 7 is no longer due to merge

  @id:refused-hand-back-settles-nothing
  Scenario: A hand-back that is refused leaves the update pushed and the delivery due
    Given an update of pull request 7 from "aaaa" to "bbbb" is planned
    And Alondra observes pull request 7 at the head "bbbb"
    When Alondra settles the update of pull request 7 and hands the delivery back with an empty text
    Then the command is refused
    And the update of pull request 7 is still pushed
    And the delivery is not handed back and pull request 7 is due to merge at "bbbb"

  @id:dropped-leaves-the-delivery
  Scenario: Dropping a planned update leaves the delivery as it was
    Given an update of pull request 7 from "aaaa" to "bbbb" is planned
    When Alondra drops the update of pull request 7
    Then the update of pull request 7 is dropped
    And the delivery, the acceptance and the authorization are still at "aaaa" and valid

  @id:closed-pull-request-ends-it
  Scenario: A pull request that closes or merges ends the update that was waiting on it
    Given an update of pull request 7 from "aaaa" to "bbbb" is planned
    When Alondra observes pull request 7 as merged at "aaaa"
    Then the update of pull request 7 is dropped

  @id:survives-a-restart
  Scenario: A planned update is read back after the daemon restarts
    Given an update of pull request 7 from "aaaa" to "bbbb" is planned and stored
    When the store is opened again
    Then the update of pull request 7 is planned from "aaaa" to "bbbb"
