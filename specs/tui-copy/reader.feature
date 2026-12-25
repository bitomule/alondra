@spec:tui-copy.reader
@decision:a-drag-selects-inside-one-block-and-copies-its-source
Feature: Reading a card at full width
  An open card is read at the whole width of the terminal, the key bar of the task list takes one
  line, and a path written in a card can be opened without leaving it.

  A path follows the rule of the attachments: a file of a type that is only viewed (an image, a PDF,
  text, audio or video) opens with the Mac's app for it. Anything else, a folder or a file that can
  run is selected in the Finder without being opened. A link to another file counts as that file.

  @id:whole-width @unit
  Scenario: The reader keeps a long sentence on one line
    Given the reader shows a sentence of 105 characters
    When the screen is drawn at 120 columns
    Then the sentence is on one line of the screen
    And the screen shows no panel of comments and no panel of keys

  @id:o-opens-a-path @unit
  Scenario Outline: o opens a path written in the text, or shows it in the Finder, and stays in the reader
    Given the reader shows a text that names the path of <what>
    When the user presses o
    Then the Mac <does>
    And the reader is still open

    Examples:
      | what                                   | does                                      |
      | the image "shot.png"                   | opens "shot.png" with its app             |
      | the web page "page.html"               | selects "page.html" in the Finder, unopened |
      | the source file "main.rs"              | selects "main.rs" in the Finder, unopened |
      | the file "no-extension"                | selects "no-extension" in the Finder, unopened |
      | the folder "folder.pdf"                | selects "folder.pdf" in the Finder, unopened |
      | "app-link.txt", a link to "Tool.app"   | selects "Tool.app" in the Finder, unopened |

  @id:a-program-is-never-opened @unit
  Scenario: A program named in a document is shown in the Finder and never opened
    Given the reader shows "Run /usr/bin/true please."
    When the user presses o
    Then "/usr/bin/true" is selected in the Finder
    And nothing is opened

  @id:one-line-key-bar @unit
  Scenario: The key bar of the task list takes one line
    Given the list of a task's screen has the focus on a 118-column terminal
    When the key bar is drawn
    Then it shows at most 8 keys on one line
    And the keys that left it are listed under the help
