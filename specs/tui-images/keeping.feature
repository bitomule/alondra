@spec:tui-images.keeping
@decision:one-image-path-in-the-tui
Feature: Images are fetched once, only when shown, and kept small
  The TUI fetches the images of the card it shows, never those of every card in the Inbox. Each
  stored file is fetched once while it is kept. What it keeps of an image is no bigger than the
  largest size it can draw (the pane's width and 20 rows, in pixels of the terminal's font), and it
  keeps at most 32 images: showing a 33rd drops the one shown longest ago, which is fetched again if
  it is shown again.

  @id:only-the-shown-card @unit
  Scenario: Only the selected card's images are fetched
    Given an Inbox of 10 cards, each with 2 stored images in its body
    When the Inbox shows the third card selected with its detail pane
    Then the TUI fetches exactly the 2 files of the third card

  @id:fetched-once @unit
  Scenario: Showing an image again does not fetch it again
    Given the Inbox showed a card with 4 stored images and they arrived
    When the user moves to the next card, back, and opens the card in the reader
    Then each of those 4 files was fetched once

  @id:same-image-in-two-places @unit
  Scenario: The same file in two places is fetched once
    Given a card whose body points at the same stored image twice
    When the card's detail is drawn
    Then that file is fetched once and drawn in both places

  @id:kept-small @unit
  Scenario: A large screenshot is kept at the size it can be drawn
    Given a terminal with the Kitty protocol and a font cell of 10×20 pixels
    And a stored PNG of 1170×2532 pixels in a card's body
    When it arrives
    Then what the TUI keeps of it is at most 185×400 pixels

  @id:at-most-32 @unit
  Scenario: At most 32 images are kept
    Given the TUI keeps 32 images
    When it shows a card with one more stored image
    Then it keeps 32 images
    And the image it drew longest ago is no longer kept
    And showing that image again fetches its file again
