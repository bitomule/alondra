@spec:task-flow.round-readings
@decision:node-calls/a-validation-call-is-answered-within-the-wait
Feature: A round reads each of its commits once
  Every validation recorded in a round needs the fingerprint of its subject on the round's commit,
  and what the spec engine lists there against the branch's base. Alondra still computes both from
  git's objects of those commits, never from what the agent sends. But a commit never changes, so
  Alondra reads each one once and reuses that reading for every call that needs it, instead of
  reading two whole commits for each judgment. It keeps the readings of the last 8 commits it read.

  @id:one-reading-per-round @unit
  Scenario: A round of five records reads its commit and its base once
    Given commit "c2" of a task whose branch leaves its base at "c0"
    When the agent calls ready_for_validation on "c2" and then records 5 validations of the round it opened
    Then git read the files of "c2" once and those of "c0" once
    And each record holds the fingerprint the spec engine computes for its subject on "c2"

  @id:simultaneous-calls-share-a-reading @unit
  Scenario: Two calls that need the same commit at once read it once
    Given a record of "billing/unit" is reading commit "c2" with git
    When a record of "billing.partial/part" in the same round needs "c2"
    Then it waits for that reading instead of starting another
    And git read the files of "c2" once

  @id:failed-reading-is-tried-again @unit
  Scenario: A reading git could not finish is tried again
    Given git failed reading "c2" for a record, which was refused with "worktree_unreadable"
    When the agent records the same validation again
    Then git reads the files of "c2" again

  @id:kept-readings-are-bounded @unit
  Scenario: The readings of at most 8 commits are kept
    Given Alondra read 9 different commits, "c1" first and "c9" last
    When a call needs "c1" again
    Then git reads the files of "c1" again
    And a call that then needs "c9" uses the reading kept of it
