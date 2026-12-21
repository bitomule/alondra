@spec:tui-copy.selection
@decision:a-drag-selects-inside-one-block-and-copies-its-source
Feature: Selecting text in the TUI with the mouse
  The TUI captures the mouse and makes its own selection. A drag selects only inside the block or
  panel where it starts, and releasing copies the text as it was written, never what the screen
  drew around it. The wheel keeps scrolling, and Option or Shift with a drag still gives the
  terminal's own selection.

  @id:drag-copies-the-block-as-written @unit
  Scenario: A drag over a paragraph of the reader copies it whole
    Given the reader shows a paragraph that mentions a path of 60 characters in a reader 60 columns wide
    When the user drags from the first row of the paragraph to its last row
    Then the clipboard holds the paragraph exactly as written, with the path in one piece
    And the copy holds none of the characters │, ▌ or ╭

  @id:drag-stays-in-its-panel @unit
  Scenario: A drag in the detail never takes the list next to it
    Given a card open at 120 columns, with its list on the left and its detail on the right
    When the user drags from the top left of the detail to the bottom right of the screen
    Then the clipboard holds text of the detail only
    And it holds no row of the list and none of the characters │ or ╮

  @id:click-copies-nothing-double-click-copies-the-path @unit
  Scenario: A click copies nothing and a double click copies the path whole
    Given the reader shows the sentence "Open /Users/ana/Projects/alondra/docs/a-long-report-name.md now"
    When the user clicks once on the path
    Then nothing is copied

  @id:click-copies-nothing-double-click-copies-the-path-2 @unit
  Scenario: A click copies nothing and a double click copies the path whole (2)
    Given the reader shows the sentence "Open /Users/ana/Projects/alondra/docs/a-long-report-name.md now"
    And the user clicks once on the path
    And nothing is copied
    When the user clicks twice on the path
    Then the clipboard holds "/Users/ana/Projects/alondra/docs/a-long-report-name.md" and nothing more

  @id:keys-copy-the-block-and-its-link @unit
  Scenario: y copies the selected block as written and Shift-L its link
    Given the reader selects the block "See [the guide](https://docs.rs/alondra) for **more**."
    When the user presses y
    Then the clipboard holds "See the guide for more."

  @id:keys-copy-the-block-and-its-link-2 @unit
  Scenario: y copies the selected block as written and Shift-L its link (2)
    Given the reader selects the block "See [the guide](https://docs.rs/alondra) for **more**."
    And the user presses y
    And the clipboard holds "See the guide for more."
    When the user presses Shift-L
    Then the clipboard holds "https://docs.rs/alondra"
