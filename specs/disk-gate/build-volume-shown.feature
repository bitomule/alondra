@spec:disk-gate.build-volume-shown
Feature: The user reads which disk is full
  A task held by a build volume says which disk it is and how Alondra got to it, so the user can
  free space there, delete a link they no longer use or unmount the disk. The disk bar of the Mac
  shows the fullest low volume instead of the Mac's own disk.

  @id:line-names-volume-and-folder @unit
  Scenario: The task's line names the disk and the way to it, in English
    Given the task "Echo" waits alone for the disk "Build" with 32 MB free of 5.0 GB needed, reached through "~/code/app/bazel-out"
    When the user reads "Echo" in Tasks in English
    Then its waiting line reads "1st of 1 · Disk “Build” · 32 MB free of 5.0 GB needed · reached through ~/code/app/bazel-out"

  @id:line-names-volume-and-folder-spanish @unit
  Scenario: The task's line names the disk and the way to it, in Spanish
    Given the task "Echo" waits alone for the disk "Build" with 32 MB free of 5.0 GB needed, reached through "~/code/app/bazel-out"
    When the user reads "Echo" in Tasks in Spanish
    Then its waiting line reads "1.º de 1 · Disco «Build» · 32 MB libres de 5,0 GB necesarios · se llega por ~/code/app/bazel-out"

  @id:bar-shows-the-low-volume @unit
  Scenario: The disk bar reads the low volume
    Given the volume "Build" is low with 32 MB free of 1000 GB
    When the disk bar is drawn
    Then it reads "32 MB free on “Build”" in English and "32 MB libres en «Build»" in Spanish
    And it is drawn as nearly full

  @id:bar-shows-the-fullest-of-several @unit
  Scenario: With several low volumes the bar reads the one with least free
    Given the volumes "Build" with 32 MB free and "Work" with 1 GB free are low
    When the disk bar is drawn
    Then it names "Build"

  @id:bar-unchanged-with-room @unit
  Scenario: With every build volume with room the bar reads the Mac's own disk
    Given no build volume is low
    When the disk bar is drawn
    Then it reads the free space of the Mac's own disk as before
