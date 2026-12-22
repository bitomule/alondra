@spec:tui-copy.reader
@decision:a-drag-selects-inside-one-block-and-copies-its-source
Feature: Reading a card at full width
  An open card is read at the whole width of the terminal, the key bar of the task list takes one
  line, and a path written in a card can be opened without leaving it.

  @id:whole-width @unit
  Scenario: The reader keeps a long sentence on one line
    Given the reader shows a sentence of 105 characters
    When the screen is drawn at 120 columns
    Then the sentence is on one line of the screen
    And the screen shows no panel of comments and no panel of keys

  @id:o-opens-a-path @unit
  Scenario: o opens a path written in the text and stays in the reader
    Given the reader shows "The notes are in /etc/hosts for now."
    When the user presses o
    Then the file "/etc/hosts" is opened
    And the reader is still open

  @id:a-program-is-never-opened @unit
  Scenario: A program named in a document is never opened
    Given the reader shows "Run /usr/bin/true or /Applications/Notes.app please."
    When the user presses o and picks the first path, then presses o and picks the second one
    Then nothing is opened

  @id:one-line-key-bar @unit
  Scenario: The key bar of the task list takes one line
    Given the list of a task's screen has the focus on a 118-column terminal
    When the key bar is drawn
    Then it shows at most 8 keys on one line
    And the keys that left it are listed under the help
