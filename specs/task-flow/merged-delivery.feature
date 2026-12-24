@spec:task-flow.merged-delivery
@decision:a-merged-delivery-is-never-left-unseen
Feature: A task whose delivered work is merged is never left in review unseen
  Once every pull request a delivery names is merged, the task either ends as
  task-close.merged-work says or has one concrete wait the user can see: the work its node
  declared for after the merge, a validator of its round, the user on a card the inbox shows, or
  room on the machine. A pull request the node registers after that merge takes the task back to
  work: it is running again, and its node owes that pull request like any other it registered and
  did not present, so a turn that ends without presenting it wakes the node with that pull request.
  The work declared for after the merge is not over while a point of the approved plan the delivery
  left for after the merge has no proof: a turn that ends idle does not end it then, so the node is
  woken and a node that keeps stopping reaches the user like any other stop.
  A task in review always has a delivery card the inbox shows. A task an older version left in
  review with nothing the inbox shows is set right when the daemon starts, and its node is woken
  once with what it lacks. The start is the event; there is no timer.

  @id:new-pr-after-merge-goes-back-to-work @unit
  Scenario: A pull request registered after the delivery was merged takes the task back to work
    Given task "t-a" whose delivery naming "example/repo#7" the user accepted
    And Alondra observed "example/repo#7" merged while the node of "t-a" runs the work it declared for after the merge
    When the node of "t-a" registers pull request "example/repo#8"
    Then "t-a" is running
    And the history of "t-a" says it went back to work because "example/repo#8" was registered after "example/repo#7" was merged
    And the inbox shows no delivery card of "t-a"

  @id:new-pr-after-merge-wakes @unit
  Scenario: A node that stops without presenting the pull request it registered after the merge is woken
    Given task "t-a" running again because its node registered "example/repo#8" after its delivery "example/repo#7" was merged
    When the turn of its node ends with no result, no question and nothing it waits on
    Then Alondra wakes the node with the line "Your pull request example/repo#8 is open and not presented: present it with present_result, or ask the user with ask."
    And no stall case is opened

  @id:new-pr-after-merge-presented @unit
  Scenario: The pull request registered after the merge, once presented, reaches the user
    Given task "t-a" running again because its node registered "example/repo#8" after its delivery "example/repo#7" was merged
    When its node presents its final result naming "example/repo#8"
    Then "t-a" is in review
    And the inbox shows exactly one delivery card of "t-a", naming "example/repo#8"

  @id:real-case-own-round-after-merge @unit
  Scenario: A node that registered a pull request after the merge and left its own round open is told to finish it
    Given task without stages "t-a" whose delivery naming "example/repo#7" the user accepted and Alondra merged
    And its node, running the work it declared for after the merge, registered "example/repo#8" and called "ready_for_validation" on its commit, which opened round 2
    When the turn of its node ends with no result, no question and nothing it waits on, and no result of round 2 is recorded
    Then "t-a" is running
    And Alondra wakes the node with the line "You validate round 2 of task t-a and have recorded no result: record each one with record_validation, then deliver or send the work back with end_validation."

  @id:idle-turn-with-unproven-points-keeps-post-merge-work @unit
  Scenario: A node that stops after the merge with a point of its plan unproven still owes its work after the merge
    Given task "t-a" whose final delivery proves points 1 to 3 of its approved plan of 6, whose node declared work after the merge, and that the user accepted and Alondra saw merged
    And the node asked the user on a card and the user answered it
    When the turn of its node that took the answer ends with no result, no question and nothing it waits on
    Then the task still owes its work after the merge
    And Alondra wakes the node

  @id:in-review-has-a-card-the-inbox-shows @unit
  Scenario: Every task in review has a delivery card the inbox shows, whatever happened before
    Given any sequence of up to 12 steps among a node registering a pull request, a node presenting its final result, the user accepting a delivery, Alondra observing a pull request merged, a turn ending with no result, no question and nothing it waits on, and the daemon starting
    When the sequence has run
    Then every task in review has at least one delivery card the inbox shows

  @id:merged-delivery-has-a-way-out @unit
  Scenario: A task whose delivered pull requests are all merged is done or has a wait the user can see
    Given any sequence of up to 12 steps among a node registering a pull request, a node presenting its final result, the user accepting a delivery, Alondra observing a pull request merged, a turn ending with no result, no question and nothing it waits on, and the daemon starting
    When the sequence has run
    Then every task whose delivered pull requests are all merged is done, or has a turn of its node running or queued, or waits on exactly one of: the work its node declared for after the merge, a validator of its round, an open card the inbox shows, room on the machine

  @id:stuck-unpresented-pr-at-start @unit @boundary:data
  Scenario: A task an older version left in review with an unpresented pull request is set right at start
    Given the state stored by version 0.3.90 holds task "t-a" in review, whose delivery names only "example/repo#7", merged, and whose pull request "example/repo#8", registered after that merge, is open and not presented, with its node resting
    When the daemon starts
    Then "t-a" is running
    And Alondra wakes the node of "t-a" with the line "Your pull request example/repo#8 is open and not presented: present it with present_result, or ask the user with ask."

  @id:stuck-own-round-at-start @unit @boundary:data
  Scenario: A task an older version left in review with its own round open is set right at start
    Given the state stored by version 0.3.90 holds task without stages "t-a" in review, whose delivery names only "example/repo#7", merged, whose node opened round 2 with "ready_for_validation" and recorded no result of it, and is resting
    When the daemon starts
    Then "t-a" is running
    And Alondra wakes the node of "t-a" with the line "You validate round 2 of task t-a and have recorded no result: record each one with record_validation, then deliver or send the work back with end_validation."

  @id:two-starts-wake-once @unit
  Scenario: Two starts in a row wake the node once
    Given the state stored by version 0.3.90 holds task "t-a" in review, whose delivery names only "example/repo#7", merged, and whose pull request "example/repo#8" is open and not presented, with its node resting
    When the daemon starts, stops and starts again before the node of "t-a" takes a turn
    Then the node of "t-a" has exactly one wake queued

  @id:woken-at-start-stops-again @unit
  Scenario: A node woken at start that stops again is handled like any other stop
    Given task "t-a" whose node the daemon's start woke because "example/repo#8" is open and not presented
    When the turn of its node ends with no result, no question and nothing it waits on
    Then the stop counts toward the limit of task-flow.stall like any other
    And "t-a" is running

  @id:merged-delivery-at-start-untouched @unit
  Scenario: A task in review whose delivery card the inbox shows is not touched at start
    Given task "t-a" in review, whose delivery card naming the open pull request "example/repo#7" the inbox shows, with its node resting
    When the daemon starts
    Then "t-a" is in review
    And its node gets no wake
