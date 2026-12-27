@spec:daemon-memory.measure
@decision:ended-tasks-live-on-disk
Feature: Measuring the daemon's memory on a copy of a HOME
  The daemon can say how much memory its domain takes on a given HOME, and in what, without
  starting anything. It works on a private copy, as the database check does, so it can run on a
  copy of a real HOME while the real daemon keeps running.

  @id:measure-a-home-copy @unit
  Scenario: The measurement prints the live heap of the opened domain, by part
    Given a stopped copy of a HOME with 2,300 tasks, 60 of them running
    When "alondrad --measure-memory <home>" runs on it
    Then it prints the bytes kept allocated after opening the domain, in total and for tasks, cards, validations, journals and the read index
    And it exits with status 0 without starting nodes, listeners or workers
    And the database files of the copy are byte-identical afterwards

  @id:realistic-home-shape @unit
  Scenario: The realistic HOME the checks build has the shape of a real one
    Given the realistic HOME the memory checks build
    When its domain database is read
    Then it holds 2,300 tasks, 60 of them running and the rest done or cancelled, 170 of the ended ones not archived
    And it holds 396,000 journal events, 110,000 of them in one ended task
    And it holds 8,000 cards, 1,500 task validations of 40 KB each and 240,000 saved tool outputs of 1.5 KB each
    And 2,240 of its cards are the final results of the ended tasks, and 300 are notices nobody read of ended tasks not archived
    And 90 of its ended tasks hold specs of 70 KB each and 200 hold stages
