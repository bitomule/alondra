@spec:card-reading.huge-content
@bazel
Feature: A huge card opens at once and hides nothing without saying so
  A node can send a card with thousands of lines of code, a paragraph of hundreds of kilobytes or a
  table of thousands of rows. The iPhone and Mac apps draw such a card in pieces, so no part of it
  comes out blank and opening it builds only what is near the screen.

  Nobody decides by reading thousands of lines inside a card, so a long block of code shows its
  start, says how much there is and opens whole in a reader of its own. A block of up to 100 lines,
  none over 1,000 characters, looks as it always has.

  Scenario Outline: Long code shows its start and a button that names its size
    Given a card with a block of code of <lines> lines of <characters> characters
    When the app shows the card
    Then the block shows its first <shown> lines, each up to its first <width> characters
    And under them there is <button>

    Examples:
      | lines | characters | shown | width | button                         |
      | 100   | 40         | 100   | 40    | no button                      |
      | 101   | 40         | 30    | 40    | a button "Show all 101 lines"  |
      | 8000  | 40         | 30    | 40    | a button "Show all 8000 lines" |
      | 40    | 1000       | 40    | 1000  | no button                      |
      | 40    | 6000       | 30    | 1000  | a button "Show all 40 lines"   |

  Scenario Outline: The reader draws the whole block of code
    Given a block of code of <lines> lines of <characters> characters open in its reader
    When the user scrolls to the end of its last line
    Then the last character of the block is drawn on the screen
    And "Copy" puts the <lines> lines whole on the clipboard

    Examples:
      | lines | characters |
      | 8000  | 40         |
      | 40    | 6000       |

  Scenario Outline: Code over 50 KB is drawn in one colour
    Given a block of Swift code of <bytes> bytes
    When the app draws it
    Then the code is drawn <colours>

    Examples:
      | bytes | colours                |
      | 50000 | with its syntax colours |
      | 50001 | in the text colour     |

  Scenario: A paragraph of 300 KB is drawn whole and stays one passage
    Given a card the user can comment on with one paragraph of 300,000 bytes
    When the user scrolls through the card
    Then the text is drawn at its start, at its middle and at its end
    And the pieces it is drawn in, joined, are the 300,000 bytes of the paragraph
    And a comment on any part of it is one comment on the whole paragraph

  Scenario Outline: Opening a long card builds only what is near the screen
    Given a card with <content>
    When the user opens it
    Then the app has built fewer than 100 of its <parts>
    And the last of its <parts> is drawn when the user scrolls to the end

    Examples:
      | content                                              | parts      |
      | 1,000 paragraphs the user only reads                 | paragraphs |
      | a table of 3,000 rows the user only reads            | rows       |
      | a table of 3,000 rows the user can comment on        | rows       |
