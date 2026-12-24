@spec:tui-images.without-graphics
@decision:one-image-path-in-the-tui
Feature: Without a graphics protocol an image is a line that opens it
  A terminal with no graphics protocol (Terminal.app, or a tmux that lets no image through) never
  shows an image as its name alone: each image is one line with its name, what it is and the key
  that opens it in the Mac's image viewer. No approximation in coloured blocks is drawn.

  @id:detail-line @unit
  Scenario Outline: The detail pane says how to see the image
    Given a terminal with no graphics protocol
    And a card whose body holds "![Pantalla principal](/files?path=files/images/{digest}.png)"
    When the TUI in <language> shows the card's detail
    Then the image's place reads "<line>"
    And no cell of the detail is drawn with half blocks

    Examples:
      | language | line                                                            |
      | Spanish  | 📷 Pantalla principal · Imagen · o abre la tarjeta para verla |
      | English  | 📷 Pantalla principal · Image · o opens the card to see it    |

  @id:reader-line-opens-it @unit
  Scenario: In the reader the image's line opens it
    Given a terminal with no graphics protocol
    And the reader in Spanish shows a card whose body holds a stored image named "Pantalla principal"
    When the user selects the image's line and presses v
    Then the line reads "📷 Pantalla principal · Imagen · v la abre en Vista Previa"
    And the TUI downloads that file and opens it with the Mac's default app for images

  @id:unnamed-image @unit
  Scenario: An image without alt text is named by what it is
    Given a terminal with no graphics protocol
    And a card whose body holds "![](/files?path=files/images/<digest>.png)"
    When the TUI in Spanish shows the card's detail
    Then the image's place reads "📷 imagen · Imagen · o abre la tarjeta para verla"

  @id:table-opens-each-image @unit
  Scenario: A screenshots table lists its images to open them
    Given a terminal with no graphics protocol
    And the reader in Spanish shows a card with a screenshots table of four stored images
    When the user selects the table
    Then the table is drawn as text, each image cell reading "📷" and the image's name
    And the list under it numbers the four images from 1 to 4
    And pressing 3 opens the third image with the Mac's default app for images
