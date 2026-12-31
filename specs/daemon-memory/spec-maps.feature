@spec:daemon-memory.spec-maps
@bazel
Feature: The spec maps of open tasks weigh what their text weighs
  A task keeps the map of the specs it proposed, had approved and delivered, which its cards draw.
  Held as a tree of values, a map took about four times the memory of its text.

  Scenario: An open task holds its spec map in little more than its text
    Given an open task whose approved specs hold a map of 1 MB of text
    When the domain is opened
    Then the bytes kept allocated are at most 1.25 MB (1,310,720 bytes) above those of the same domain without that map

  Scenario: A map saved by an earlier version draws the same
    Given a HOME saved by the version before this one, with a task that waits for its specs to be approved and one that delivered
    When this version opens it
    Then the specs card and the delivery card of those tasks show the same map as before
