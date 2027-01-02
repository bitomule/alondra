@spec:delivery-card.captures
@decision:delivery-captures/pr-captures-are-uploads
Feature: The captures of a delivery show from Alondra's own copy
  The card of a final delivery shows the captures the delivery attached, from the copies
  Alondra keeps, in the TUI, on the iPhone and on the Mac. Nothing is asked of the
  provider to draw them, so they show while it is down, after it limits requests, after
  the branch is deleted and after a restart. A delivery recorded before this change shows
  what it recorded.

  @id:shows-without-provider @bazel
  Scenario: Captures show while the provider cannot be reached
    Given an accepted final delivery with 39 captures
    And the daemon restarted and the provider does not answer
    When its card is drawn
    Then it shows the 39 images in the order the delivery recorded them, each with its file name

  @id:older-delivery-unchanged @bazel
  Scenario: A delivery recorded before captures were attached
    Given a final delivery recorded with no attachments
    When its card is drawn
    Then it shows no capture and no line about captures

  @id:captures-in-every-client @bazel
  Scenario: The TUI, the iPhone and the Mac draw each capture whole with its file name
    Given the card of a final delivery with an open pull request and 8 captures of light and dark screens
    When it is drawn in the TUI, on the iPhone and on the Mac
    Then each of the 8 captures is drawn as a whole image with its file name
