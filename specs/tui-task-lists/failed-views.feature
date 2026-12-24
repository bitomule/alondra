@spec:tui-task-lists.failed-views
Feature: A view the daemon refuses is not asked again on its own
  The terminal shows a refused view's error once and asks that view again only when the user
  asks for it again, so an error never sticks on the screen.

  @id:refused-search-asked-once @unit
  Scenario: A refused search is not asked again when other data changes
    Given the daemon refuses the view "search?q=tui" with "payload_too_large"
    When the user types "tui" in the search and then the daemon pushes 10 changes
    Then the daemon has been asked for "search?q=tui" once
    And the refusal shows on the status line once and is gone 4.5 seconds later

  @id:refused-page-asked-once @unit
  Scenario: A refused page is not asked again when the Tasks list changes
    Given the daemon refuses the view "tasks?section=finished&after=0"
    When the user opens Delivered and then the daemon pushes 10 changes to the Tasks list
    Then the daemon has been asked for "tasks?section=finished&after=0" once

  @id:asking-again-retries @unit
  Scenario: Asking for a refused view again asks the daemon again
    Given the view "tasks?section=finished&after=0" was refused once
    When the user folds Delivered and opens it again
    Then the daemon has been asked for "tasks?section=finished&after=0" twice
