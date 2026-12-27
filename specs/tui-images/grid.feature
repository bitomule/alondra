@spec:tui-images.grid
@decision:one-image-path-in-the-tui
Feature: A table of screenshots is drawn as a grid
  A delivery card often holds its screenshots in a Markdown table: one column per appearance
  (light, dark) and one row per language. When every cell of the table after its first column holds
  one stored image or nothing, a terminal with a graphics protocol draws it as a grid: the header
  cells as captions over their columns, the first column's text at the top of its row, and the
  images side by side, each fitted to its column's width. A row is as tall as its tallest image,
  never more than 20 rows.

  @id:screenshots-table-is-a-grid @unit
  Scenario: Light and dark by language is drawn as a grid
    Given a terminal with the Kitty protocol
    And a card whose body holds this table, each image a stored PNG of 1170×2532 pixels
      | Idioma | Claro                                             | Oscuro                                             |
      | es     | ![es-claro.png](/files?path=files/images/<a>.png) | ![es-oscuro.png](/files?path=files/images/<b>.png) |
      | en     | ![en-claro.png](/files?path=files/images/<c>.png) | ![en-oscuro.png](/files?path=files/images/<d>.png) |
    When the Inbox shows the card with its detail pane 100 cells wide
    Then one row reads the captions "Claro" and "Oscuro", each over its column
    And the images "es-claro.png" and "es-oscuro.png" are drawn side by side in the row that starts with "es"
    And the images "en-claro.png" and "en-oscuro.png" are drawn side by side in the row below it, which starts with "en"
    And every image is drawn whole, no wider than its column and no taller than 20 rows

  @id:empty-cell @unit
  Scenario: A missing screenshot leaves its cell empty
    Given a terminal with the Kitty protocol
    And a screenshots table whose row "en" has an image under "Claro" and nothing under "Oscuro"
    When the card's detail is drawn
    Then the row "en" draws its image under "Claro"
    And the cell under "Oscuro" is blank

  @id:text-table-stays-a-table @unit
  Scenario: A table that also holds text stays a table
    Given a terminal with the Kitty protocol
    And a card whose body holds a table whose second column holds the text "ok" in one row and an image in another
    When the card's detail is drawn
    Then the table is drawn as a table of text, as it was before this change
    And no image of that table is sent as Kitty graphics

  @id:grid-in-the-reader @unit
  Scenario: The reader draws the same grid
    Given a terminal with the Kitty protocol
    And the card with the screenshots table of the scenario "Light and dark by language is drawn as a grid"
    When the user opens the card with o
    Then the reader draws the four images in two rows of two, under the captions "Claro" and "Oscuro"
