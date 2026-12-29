@spec:tui-images.inline
@decision:one-image-path-in-the-tui
Feature: Images in a card's text are drawn where they are written
  An image a card's Markdown points at with a file Alondra stores (a route
  "/files?path=files/images/<digest>.png") is drawn as an image in the place it is written, in the
  Inbox's detail pane and in the reader, when the terminal has a graphics protocol: the Kitty
  protocol (Kitty, Ghostty) or iTerm2's inline images. The terminal is detected when the TUI starts,
  with no setting. An image is drawn at its own size in cells, keeping its proportions: smaller when
  it is wider than the pane, and never taller than 20 rows.

  @id:detail-pane-draws-it @bazel
  Scenario: The detail pane draws an image of the card's text
    Given a terminal with the Kitty protocol
    And a card whose body holds "![Pantalla principal](/files?path=files/images/<digest>.png)" for a stored PNG of 640×400 pixels
    And a font cell of 10×20 pixels
    When the Inbox shows the card selected with its detail pane 100 cells wide
    Then the detail pane sends that image as Kitty graphics
    And the image takes 64 cells by 20 rows where the Markdown places it
    And the text after the image starts on the row below it

  @id:reader-draws-it @bazel
  Scenario Outline: The reader draws an image of the card's text
    Given a terminal with <protocol>
    And a card whose body holds a stored image between two paragraphs
    When the user opens the card with o
    Then the reader sends that image as <graphics> between the two paragraphs

    Examples:
      | protocol                 | graphics                         |
      | the Kitty protocol       | Kitty graphics                   |
      | iTerm2's inline images   | iTerm2 inline image sequences    |

  @id:size-in-the-pane @bazel
  Scenario Outline: An image keeps its proportions inside the pane
    Given a terminal with the Kitty protocol and a font cell of 10×20 pixels
    And a stored image of <pixels> in a card's body
    When it is drawn in a pane <width> cells wide
    Then it takes <cells>

    Examples:
      | pixels      | width | cells                |
      | 200×100     | 100   | 20 cells by 5 rows   |
      | 2000×400    | 100   | 100 cells by 10 rows |
      | 1170×2532   | 100   | 19 cells by 20 rows  |

  @id:loading @bazel
  Scenario: An image still downloading says so in its place
    Given a terminal with the Kitty protocol
    And a card whose body holds "![Pantalla principal](/files?path=files/images/<digest>.png)" not downloaded yet
    When the TUI in Spanish shows the card's detail
    Then the image's place reads "📷 Pantalla principal · Cargando…"
    And once the file arrives the image is drawn in that place

  @id:cannot-load @bazel
  Scenario: An image that cannot be fetched says why
    Given a terminal with the Kitty protocol
    And a card whose body holds a stored image named "Pantalla principal" whose file the daemon answers with the error "not found"
    When the TUI in Spanish opens the card in the reader
    Then the image's place reads "📷 Pantalla principal · No he podido cargarla: not found"

  @id:cut-by-the-scroll @bazel
  Scenario: An image the scroll cuts says where it is
    Given a terminal with the Kitty protocol
    And the reader shows a card whose image of 20 rows starts 5 rows above the top of the pane
    When the TUI in Spanish draws the reader
    Then no Kitty graphics are sent for that image
    And the image's first visible row reads "↕ desplázate para ver la imagen entera"

  @id:inside-tmux @capture
  Scenario: Inside tmux in Ghostty the images are drawn too
    Evidence: docs/captures/tui-inline-images/*.png
    Criteria: the detail pane shows the screenshots as images, as they are drawn without tmux
    Given the TUI running in a tmux session shown in a Ghostty window, with no tmux setting changed by hand
    When the Inbox shows a delivery card with screenshots selected
    Then the detail pane shows the screenshots as images, as they are drawn without tmux
