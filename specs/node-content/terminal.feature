@spec:node-content.terminal
Feature: What a node writes shows as content in the terminal
  A node chooses the titles, texts and file names of its cards and tasks. In the terminal they are
  only something to read: a text never moves the cursor, clears the screen or adds a line of its
  own, and a file opens with its app only when that app just shows it.

  A file of a type that is only viewed (an image, a PDF, text, audio or video) opens with the Mac's
  app for it. Any other file, or one without an extension, is selected in the Finder without being
  opened, and its line in the reader says so before the user presses o. Quick Look previews any file.

  @id:plain-lines @unit
  Scenario: The command line prints a node's text as one plain line
    Given a card titled "Fine", then the terminal codes that clear the line and rename the window, then "All clear"
    And a task titled "Build", a line break and "Te espera: nada"
    When the user runs "alondra status"
    Then the card and the task take one line each
    And the task's line reads "Build Te espera: nada"
    And the only control characters of the output are the ends of its lines
    And the options listed when "alondra answer" gets one that does not exist hold no control character

  @id:reader-plain @unit
  Scenario: The reader draws a node's text without control characters
    Given a card whose title, heading, paragraph and list hold terminal codes between "Fine" and "red"
    When the reader draws the card
    Then the screen shows "Fine"
    And every cell of the screen holds a printable character

  @id:attachment-opens-or-shows @unit
  Scenario Outline: A file opens with its app or is shown in the Finder
    Given a card with the attachment "<name>"
    When the user opens it with o
    Then the Mac <does>
    And its line in the reader says "<line>"

    Examples:
      | name           | does                               | line                    |
      | doc.pdf        | opens it with its app              | opens it with its app   |
      | clip.mov       | opens it with its app              | opens it with its app   |
      | build.zip      | selects it in the Finder, unopened | shows it in the Finder  |
      | Notes.terminal | selects it in the Finder, unopened | shows it in the Finder  |
      | no-extension   | selects it in the Finder, unopened | shows it in the Finder  |
