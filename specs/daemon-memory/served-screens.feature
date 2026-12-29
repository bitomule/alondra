@spec:daemon-memory.served-screens @bazel
Feature: Serving screens does not grow the daemon's memory
  Each screen is drawn from a whole copy of the live data: what every node does, the pull
  requests, the times of the inbox. That copy weighs megabytes on a HOME that has known thousands
  of nodes. The daemon used to keep one per screen and per change of the domain, up to 64 of them,
  so a phone that asked for its screens in a loop took it past 1 GB. The daemon now keeps only the
  parts those copies share, and each whole copy is freed with the request it was made for.

  @id:phone-loop-stays-small
  Scenario: A phone that asks for its screens after every change leaves at most 8 MB behind
    Given a domain with 1,000 nodes and 25 open tasks
    When 25 times the domain changes and a phone then asks for the changes feed, Home, Tasks and the detail of one task, a different task each time
    Then the bytes the daemon keeps allocated after the 25th time are at most 8 MB (8,388,608 bytes) above those kept after the first
