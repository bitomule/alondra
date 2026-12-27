@spec:disk-gate.build-volume-reading
@decision:build-volumes-come-from-where-tasks-write
Feature: What Alondra reads of a folder's volumes
  What the gate watches comes from two readings of the file system: the volume a path is on, and
  where the links of a folder lead. A volume counts only while it can be read, is local and can
  be written, so one that cannot take a build never holds the queue.

  @id:links-at-the-root-and-in-hidden-folders @unit
  Scenario: Links to folders are found at the root and one level inside hidden folders
    Given a folder with a link to a folder at its root, another inside its hidden folder ".bazel-links", one inside the plain folder "docs", one inside ".git" and a link to a file
    When its links are read
    Then they are the link at the root and the link inside ".bazel-links"

  @id:missing-path-takes-its-nearest-folder @unit
  Scenario: A path that does not exist is on the volume of its nearest folder that does
    Given a folder that exists
    When the volume of "out/server.pid" inside it is read
    Then it is the volume of that folder

  @id:broken-link-is-nothing @unit
  Scenario: A link that leads nowhere is not followed
    Given a folder with a link whose target does not exist
    When its links are read
    Then none is given

  @id:only-local-writable-volumes @unit
  Scenario Outline: A volume that cannot take a build is not watched
    Given a volume that is <kind>
    When it is judged
    Then it <outcome>

    Examples:
      | kind                 | outcome          |
      | local and writable   | is watched       |
      | read-only            | is not watched   |
      | on the network       | is not watched   |
