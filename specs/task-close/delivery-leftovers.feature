@spec:task-close.delivery-leftovers
@decision:a-delivered-node-leaves-nothing-running
Feature: A node that delivered leaves nothing running
  A node can start commands in the background (a build, a test run, a monitor) and end its turn
  while they run. When such a command outlived the node's final result, its end woke the node
  again: the node took a slot for a new turn and, not knowing it had delivered, repeated its
  report. Closing the session ended only the host's own process group, so a command in a group of
  its own kept running as an orphan. Now the final result stops every command the node left
  running, unless the task declared work for after the merge, and records what it stopped; work
  that ends after the final result never opens a turn; and closing the session ends every process
  under its host.

  @id:stopped-at-final-delivery @unit
  Scenario: Commands a node left running stop when it presents its final result
    Given task "t" whose node started the background commands "bazelisk test //crates/..." and "sleep 600" and ended its turn
    And "t" declared no work for after the merge
    When its node presents a final result Alondra accepts
    Then every process of both commands has ended, including those in a process group of their own
    And the history of "t" lists "bazelisk test //crates/..." and "sleep 600" as stopped at the final result
    And the node of "t" takes no slot

  @id:nothing-to-stop @unit
  Scenario: A final result with nothing running records nothing stopped
    Given task "t" whose node has no background command running
    When its node presents a final result Alondra accepts
    Then the history of "t" holds the final result as its last entry

  @id:no-turn-after-final-delivery @unit
  Scenario: Work that ends after the final result does not wake the node
    Given task "t" whose final result waits for the user's review
    When the host reports that a background command of its node ended
    Then the node of "t" is resting with no turn and takes no slot
    And "t" holds exactly one final result

  @id:post-merge-work-keeps-running @unit
  Scenario: Work declared for after the merge keeps running
    Given task "t" that declared work for after the merge with the reason "Publish the release"
    And its node started the background command "./release.sh" and ended its turn
    When its node presents a final result Alondra accepts
    Then "./release.sh" is still running
    And the history of "t" holds the final result as its last entry

  @id:close-ends-every-process @unit
  Scenario: Closing the session ends every process under its host
    Given task "t" whose node called cleanup_done while its host still runs "sleep 600" in a process group of its own
    When Alondra closes the session of "t"
    Then no process started under that host is running, "sleep 600" included
    And the history of "t" lists "sleep 600" as stopped at the close

  @id:sent-back-after-stop @unit
  Scenario: A node whose commands were stopped works again when its result is sent back
    Given task "t" whose background commands were stopped at its final result
    When the user requests changes on that result
    Then the node of "t" takes the request in a new turn
    And the state of "t" is "running"
