@spec:daemon-memory.whole-reads
@decision:ended-tasks-live-on-disk
@bazel
Feature: The whole domain is read from disk only when it changed there
  The daemon keeps the domain in memory and reads all of it again only when another connection, or
  a migration, changed it on disk. Notes the daemon keeps beside the domain, and changes it undid,
  used to count as such a change: each one made the next command read everything again, which held
  a second copy of the domain, with the details of every ended task, in memory for several seconds.
  Reading it leaves the details of ended tasks on disk, so opening the domain peaks near what it
  keeps.

  Scenario: The next command after a note beside the domain reads nothing again
    The notes are what the daemon stores that is no part of the domain.
    Given an open domain with one task
    And one of these notes is written: what a checkout held at the last look, a notice of edited specs, the notices a session forgot, the API failures of a node, a permission rule, a queued start, why a task was cancelled, the hold of the orchestrator's messages or the marks of the retention
    When the task is given a new title
    Then the whole domain is read from disk 0 times for that command
    And the domain in memory equals the one the disk holds

  Scenario: The next command after an undone change reads nothing again
    Given an open domain with one task
    And a change that stored a new question of the task and was then undone because its next step failed
    When the task is given a new title
    Then the whole domain is read from disk 0 times for that command
    And the domain in memory equals the one the disk holds, without the question

  Scenario: A domain changed on disk by something else is read again
    Given an open domain whose task was renamed "Changed behind" on disk, outside every command
    And a note beside the domain is written after it
    When the domain is loaded
    Then the whole domain is read from disk once
    And the task is titled "Changed behind"

  Scenario: Twenty commands after notes take at most 8 MB at once
    Given the realistic HOME opened by the domain
    When 20 running tasks are told "Go on", each right after a note of what a checkout held
    Then the bytes allocated at any moment are at most 8 MB above those kept before the first one

  Scenario: Opening the domain leaves the details of ended tasks on disk
    Given the realistic HOME
    And the same HOME without the validations, specs and stages of its ended tasks
    When the domain is opened on each
    Then the most bytes allocated at once on the realistic HOME are at most 4 MB above those of the HOME without them

  Scenario: Opening the realistic HOME takes at most 96 MB at once
    Given the realistic HOME
    When the domain is opened
    Then the bytes allocated at any moment of the opening are at most 96 MB (100,663,296 bytes)
