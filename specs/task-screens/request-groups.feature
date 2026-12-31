@spec:task-screens.request-groups @bazel
Feature: A group of several tasks is a heading, never a detail
  A request with several tasks in the list shows them under one row with the request's title.
  That row opens no detail of its own, so its title never disagrees with a detail: each task under
  it opens its own. A group whose tasks are hidden shows them when opened. A group that ended counts
  its tasks by how they ended, never as one total that mixes done and cancelled.

  @id:counts-by-ending
  Scenario Outline: A group that ended counts its tasks by how they ended
    Given a request with <done> done tasks and <cancelled> cancelled tasks
    When its row is shown in the TUI in <language>
    Then the row's badge reads "<badge>"

    Examples:
      | done | cancelled | language | badge                    |
      | 2    | 6         | Spanish  | 2 hechas · 6 canceladas  |
      | 1    | 1         | Spanish  | 1 hecha · 1 cancelada    |
      | 3    | 0         | Spanish  | 3 hechas                 |
      | 0    | 4         | Spanish  | 4 canceladas             |
      | 2    | 6         | English  | 2 done · 6 cancelled     |

  @id:group-opens-no-detail
  Scenario Outline: A group's row opens no detail on any client
    Given a request titled "Ship it" with two tasks at work
    When the task list is shown on <client>
    Then the group's row is titled "Ship it" and has no link
    And each of its two tasks links to its own detail

    Examples:
      | client |
      | TUI    |
      | iPhone |
      | Mac    |

  @id:selection-skips-the-group
  Scenario: In the TUI the selection goes from the row above the group to its first task
    Given a request with two tasks at work listed under one group
    And the selection is on the row above the group
    When the user moves the selection down
    Then the selection is on the group's first task

  @id:folded-group-shows-its-tasks
  Scenario: Opening a group whose tasks are hidden shows them and stays on the list
    Given a request that ended with two tasks, whose row hides them
    And the selection is on that row in the TUI
    When the user presses Enter
    Then the two tasks are shown under the row
    And the screen is still the task list
