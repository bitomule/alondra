@spec:tui-task-lists.pages
Feature: The terminal loads the pages of a group as the cursor reaches them
  Delivered and Cancelled open with their 20 requests that ended last. Moving past the last
  loaded row loads the next page, and G marks the last row of the list, loading first the pages
  left in the group that row belongs to.

  @id:open-shows-first-page @unit
  Scenario: Opening Delivered shows its 20 requests that ended last
    Given 45 delivered requests
    When the user opens Delivered
    Then the view "tasks?section=finished&after=0" is asked once
    And Delivered shows the 20 requests that ended last, newest first

  @id:down-past-the-last-loads-the-next @unit
  Scenario: ↓ on the last loaded row loads the next page and moves into it
    Given Delivered open with 45 requests and its first page loaded
    When the cursor is on its 20th request and the user presses "↓"
    Then the view "tasks?section=finished&after=20" is asked once
    And the 21st request is marked

  @id:g-on-a-folded-last-group @unit
  Scenario: G marks the header of a folded last group without loading pages
    Given Delivered open with 45 requests and its first page loaded, and Cancelled folded
    When the user presses "G"
    Then the header of Cancelled is marked
    And no page of Delivered beyond the first has been asked

  @id:g-in-an-open-last-group @unit
  Scenario: G inside an open last group loads its pages left and marks its last request
    Given Cancelled open with 45 requests and its first page loaded
    When the user presses "G"
    Then the views "tasks?section=cancelled&after=20" and "tasks?section=cancelled&after=40" are asked once each
    And the 45th cancelled request is marked

  @id:gg-goes-to-the-top @unit
  Scenario: gg marks the first row of the list
    Given Delivered open with its third page loaded and its 50th request marked
    When the user presses "g" twice
    Then the first row of the Tasks list is marked
