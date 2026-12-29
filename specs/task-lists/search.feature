@spec:task-lists.search
@decision:search-needs-three-letters-and-shows-fifty
Feature: Search finds tasks from three letters and shows the 50 most recent
  Search looks for the text in the title of every task, archived ones included, in any case,
  and in the conversations of the nodes. Under three letters it searches nothing and says so.
  It shows at most the 50 most recent matches, by when each task last changed state, and says
  how many there are in all so the user can narrow the text; it never loads more.

  @id:fewer-than-three-letters @bazel
  Scenario Outline: Under three letters nothing is searched
    When the view "<key>" is built in <language>
    Then it lists no task
    And its notice reads "<notice>"
    And the nodes' conversations are not searched

    Examples:
      | language | key            | notice                                |
      | Spanish  | search         | Escribe al menos 3 letras para buscar |
      | Spanish  | search?q=%20ab | Escribe al menos 3 letras para buscar |
      | English  | search?q=ab    | Type at least 3 letters to search     |

  @id:title-in-any-case @bazel
  Scenario: A match is the text inside a title, in any case
    Given the tasks "Pulir la TUI", "tui search" and "Inbox cards"
    When the view "search?q=Tui" is built
    Then it lists exactly "Pulir la TUI" and "tui search"

  @id:newest-first @bazel
  Scenario: Matches are listed by when each task last changed state, newest first
    Given tasks matching "tui" that last changed state at 2026-11-29 10:00, 2026-11-27 10:00 and 2026-11-28 10:00
    And an archived task matching "tui" with no recorded change, whose request was asked at 2026-11-28 12:00
    When the view "search?q=tui" is built
    Then they are listed as 2026-11-29 10:00, 2026-11-28 12:00, 2026-11-28 10:00 and 2026-11-27 10:00

  @id:fifty-most-recent @bazel
  Scenario Outline: More than 50 matches show the 50 most recent and how many there are
    Given 120 tasks whose titles hold "tarea"
    When the view "search?q=tarea" is built in <language>
    Then it lists the 50 that changed state last, newest first
    And its results section is titled "<heading>"
    And it has no more key

    Examples:
      | language | heading                                |
      | Spanish  | Las 50 más recientes de 120 resultados |
      | English  | The 50 most recent of 120 results      |

  @id:count-up-to-fifty @bazel
  Scenario Outline: Up to 50 matches, the heading says how many were found
    Given <n> tasks whose titles hold "tarea"
    When the view "search?q=tarea" is built in <language>
    Then its results section is titled "<heading>"

    Examples:
      | n  | language | heading                   |
      | 1  | Spanish  | 1 resultado encontrado    |
      | 50 | Spanish  | 50 resultados encontrados |
      | 7  | English  | 7 results found           |

  @id:no-match @bazel
  Scenario: A search that matches nothing says so
    When the view "search?q=zzz" is built in Spanish
    Then its notice reads "No se encontraron resultados"

  @id:conversation-matches @bazel
  Scenario: A task whose node's conversation holds the text is listed once
    Given a task titled "Fix the inbox" whose node's conversation holds "payload"
    And a task titled "payload limits" whose node's conversation also holds "payload"
    When the view "search?q=payload" is built
    Then it lists "Fix the inbox" and "payload limits", each once

  @id:search-within-budget @speed
  Scenario: The largest search fits the view budget
    Given 2200 tasks whose 200-character titles all hold "tarea"
    When the view "search?q=tarea" is built for the terminal and the Mac
    Then each encoded view is at most 761856 bytes
