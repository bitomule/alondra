@spec:tui-task-lists.search
@decision:task-lists/search-needs-three-letters-and-shows-fifty
Feature: Search in the terminal lists its results in the left list
  In Tasks, / opens a search line. From three letters on, the left list shows only the results
  with the first one marked, ↑ and ↓ walk them while typing, and the detail shows the marked
  task. ⏎ or Esc closes the search and leaves that task selected in the Tasks list, opening its
  group and loading its page when needed.

  @id:nothing-asked-under-three @bazel
  Scenario: Under three letters the list stays and nothing is asked
    Given the Tasks screen in Spanish
    When the user presses "/" and types "ab"
    Then no search view has been asked
    And the left list still shows Tasks
    And the search line reads "Escribe al menos 3 letras para buscar"

  @id:results-replace-the-list @bazel
  Scenario: From three letters the left list shows the results with the first marked
    Given the tasks "Pulir la TUI", which changed state last, and "tui search"
    When the user presses "/" and types "tui"
    Then the view "search?q=tui" is asked once
    And the left list shows exactly "Pulir la TUI" and "tui search", in that order, with "Pulir la TUI" marked
    And the detail shows the task "Pulir la TUI"

  @id:down-walks-results @bazel
  Scenario: ↓ marks the next result while the search line keeps taking letters
    Given the results of "tui" are listed with "Pulir la TUI" marked
    When the user presses "↓"
    Then "tui search" is marked and the detail shows the task "tui search"
    And the search line still reads "tui" and the next letter typed is added to it

  @id:up-walks-results @bazel
  Scenario: ↑ marks the previous result
    Given the results of "tui" are listed with "tui search" marked
    When the user presses "↑"
    Then "Pulir la TUI" is marked and the detail shows the task "Pulir la TUI"

  @id:closing-selects-the-task @bazel
  Scenario Outline: ⏎ or Esc closes the search with the marked task selected
    Given the results of "tui" are listed with "tui search" marked
    When the user presses "<key>"
    Then the search line is gone and the left list shows Tasks
    And the row of "tui search" is selected and the detail shows the task "tui search"

    Examples:
      | key |
      | ⏎   |
      | Esc |

  @id:selects-inside-a-folded-group @bazel
  Scenario: A task in a later page of a folded group is reached
    Given 45 delivered requests with Delivered folded
    And the results of "vieja" marking a task of the 30th request that ended last
    When the user presses "⏎"
    Then Delivered is open with its first 40 requests loaded
    And the row of that task is selected

  @id:cleared-task-keeps-the-detail @bazel
  Scenario: A cleared task stays in the detail while the list keeps its place
    Given the cursor was on "Pulir la TUI" before searching
    And the results of "antigua" marking a cleared task
    When the user presses "⏎"
    Then the left list shows Tasks with "Pulir la TUI" selected
    And the detail shows the cleared task until the cursor moves

  @id:no-results-esc-restores @bazel
  Scenario: Without results Esc goes back to where the cursor was
    Given the cursor was on "Pulir la TUI" before searching
    And the search "zzz" found nothing and the left list reads "No se encontraron resultados"
    When the user presses "Esc"
    Then the left list shows Tasks with "Pulir la TUI" selected

  @id:typing-asks-again @bazel
  Scenario: Typing another letter asks again and marks the first result
    Given the results of "tui" are listed with the second result marked
    When the user types "s"
    Then the view "search?q=tuis" is asked
    And the first result of "tuis" is marked

  @id:search-reads-well @capture
  Scenario: The terminal's search reads well in both languages
    Evidence: docs/captures/tui-task-lists/*.png
    Criteria: the left list shows the results with one marked, the detail shows that task, and the key hints say how to walk, choose and leave
    Given the terminal at 140 by 40 with seeded tasks
    When the user searches for a word that matches several tasks, in Spanish and in English
    Then the left list shows the results with one marked, the detail shows that task, and the key hints say how to walk, choose and leave
