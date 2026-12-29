@spec:finished-work.usage @bazel
Feature: How much the search is used
  To decide later whether the apps should have the search, Alondra counts its use by day and by who
  used it: the orchestrator or an agent. It keeps no searched word and no result.

  Scenario: Searches and openings are counted
    Given no use yet
    When the orchestrator searches twice, once with no result, and an agent searches once with results and opens 2 of them
    Then the orchestrator has 2 searches, 1 with results and 0 openings
    And the agents have 1 search, 1 with results and 2 openings

  Scenario: Following pages and refused calls do not count
    Given a search with 25 results and a result of 3 pages
    When an agent follows every page of both and then sends a search that is refused
    Then the agents have 1 search and 1 opening

  Scenario: The count does not go with the index
    Given 3 searches counted
    When the index file is deleted and another search runs
    Then 4 searches are counted

  Scenario Outline: The count is read from the command line
    Given 12 searches of the orchestrator, 9 with results and 5 openings, all 10 days ago
    When "alondra metrics search --period <period> --json" runs
    Then the orchestrator has <searches> searches, <found> with results and <opened> openings

    Examples:
      | period | searches | found | opened |
      | 30d    | 12       | 9     | 5      |
      | 7d     | 0        | 0     | 0      |
