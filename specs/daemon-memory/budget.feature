@spec:daemon-memory.budget
@decision:ended-tasks-live-on-disk
Feature: The daemon's memory has a ceiling that history does not move
  On a HOME of realistic size the daemon keeps at most 64 MB allocated at rest, and a week of
  work adds at most 4 MB to it: memory grows with the work in progress, not with the tasks that
  ended.

  @id:realistic-home-at-rest @unit
  Scenario: The realistic HOME fits in 64 MB at rest
    Given the realistic HOME
    When the domain is opened and its read index is built
    Then the bytes kept allocated are at most 64 MB (67,108,864 bytes)

  @id:seven-days-grow-little @unit
  Scenario: Seven days of work grow memory by at most 4 MB
    Given the realistic HOME opened by the domain, on a virtual clock
    When 7 days pass in which 300 tasks are created, start, ask the user, get an answer, deliver a pull request with a validation, specs and stages, see it merged and are done
    Then the bytes kept allocated at the end are at most 4 MB (4,194,304 bytes) above those kept at the start
    And each of the 300 tasks is done
