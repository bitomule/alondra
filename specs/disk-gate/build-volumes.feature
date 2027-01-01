@spec:disk-gate.build-volumes
@decision:build-volumes-come-from-where-tasks-write @bazel
Feature: A full disk that builds write to holds the tasks that write there
  Builds and worktrees may live on other volumes than the Mac's own disk. The gate watches, for
  each task, the volume of its project's checkout, of the worktrees of its project's open tasks
  and of the chosen worktrees folder, the volumes that the links of those checkouts and worktrees
  lead to (links at their root and in their hidden folders) and the volume of every path its node
  named when it waited for the disk. Such a volume is low with the lines of the Mac's own disk:
  under 5 GB usable or 2 GB free, and once low it needs 7 GB and 3 GB. A low one holds only the
  tasks that write there, which wait behind the rest of the queue. Nodes already at work are not
  touched.

  Background:
    Given the Mac's own disk has 100 GB free
    And the volume "Build" has 32 MB free
    And the task "Echo" of the project "app" waits to start

  @id:volume-of-a-task-folder
  Scenario Outline: A task waits when a folder it writes to is on a low volume
    Given <source> is on "Build"
    When the gate looks at the queue
    Then "Echo" does not start
    And the gate says the disk "Build" has 32 MB free of 5.0 GB needed

    Examples:
      | source                                    |
      | the checkout of "app"                     |
      | the worktree of another open task of "app" |
      | the chosen worktrees folder               |

  @id:volume-a-link-leads-to
  Scenario: A task waits when a link of its project's checkout leads to a low volume
    Given the checkout of "app" has a link that leads to a folder on "Build"
    When the gate looks at the queue
    Then "Echo" does not start
    And the gate names that link as the way to "Build"

  Scenario Outline: A task waits when a link of another open worktree leads to a low volume
    Given the worktree of another open task of "app" has a link <where> that leads to a folder on "Build"
    When the gate looks at the queue
    Then "Echo" does not start
    And the gate names that link as the way to "Build"

    Examples:
      | where                                |
      | at its root                          |
      | inside its hidden folder ".bazel-links" |

  @id:other-projects-go-ahead
  Scenario: A task that does not write to the low volume goes ahead of the one that does
    Given only the project "app" writes to "Build"
    And the task "Foxtrot" of the project "web" was queued after "Echo"
    When the gate chooses the next task
    Then "Foxtrot" starts
    And "Echo" keeps waiting for "Build"

  @id:running-nodes-go-on
  Scenario: A low build volume holds no turn of a node at work
    Given a node of "app" is at work
    When the Mac is read
    Then no turn of that node waits for the disk

  @id:recovery-needs-margin
  Scenario: A volume that was low needs margin to count as having room
    Given the checkout of "app" is on "Build"
    And the gate held "Echo" for it
    When "Build" has 6 GB free and the Mac is read
    Then "Echo" does not start

  @id:recovery-needs-margin-2
  Scenario: A volume that was low needs margin to count as having room (2)
    Given the checkout of "app" is on "Build"
    And the gate held "Echo" for it
    And "Build" has 6 GB free and the Mac is read
    And "Echo" does not start
    When "Build" has 7 GB free and the Mac is read
    Then "Echo" starts

  Scenario Outline: A volume with little free right now is low even if macOS can free more
    Given the checkout of "app" is on "Build"
    And "Build" <before>
    When "Build" has <free> free and 14 GB more that macOS can free, and the Mac is read
    Then "Echo" <outcome>

    Examples:
      | before      | free   | outcome        |
      | was not low | 1.9 GB | does not start |
      | was not low | 2 GB   | starts         |
      | was low     | 2.9 GB | does not start |
      | was low     | 3 GB   | starts         |

  @id:unreadable-volume-never-holds
  Scenario: A volume that stops being readable stops holding
    Given the checkout of "app" has a link that leads to a folder on "Build"
    And the gate held "Echo" for it
    When "Build" can no longer be read and the Mac is read
    Then "Echo" starts

  @id:named-path-keeps-the-node-waiting
  Scenario: A node that waited for the disk comes back only once the volume of the path it named has room
    Given no folder or link of "app" leads to "Build"
    And the node of "Echo" waited for the disk naming a file that does not exist yet in a folder on "Build"
    When the gate looks at the queue
    Then the node does not come back and is told nothing
    And the gate says the disk "Build" has 32 MB free of 5.0 GB needed

  @id:named-path-keeps-the-node-waiting-2
  Scenario: A node that waited for the disk comes back only once the volume of the path it named has room (2)
    Given no folder or link of "app" leads to "Build"
    And the node of "Echo" waited for the disk naming a file that does not exist yet in a folder on "Build"
    And the gate looks at the queue
    And the node does not come back and is told nothing
    And the gate says the disk "Build" has 32 MB free of 5.0 GB needed
    When "Build" has 12 GB free and the Mac is read
    Then the node comes back

  @id:named-path-lasts-as-its-task
  Scenario: The path a node named is watched until its task ends, also after a restart
    Given the node of "Alpha", of "app", waited for the disk naming a path on "Build"
    When the daemon restarts
    Then "Alpha" still waits for "Build"

  @id:named-path-lasts-as-its-task-2
  Scenario: The path a node named is watched until its task ends, also after a restart (2)
    Given the node of "Alpha", of "app", waited for the disk naming a path on "Build"
    And the daemon restarts
    And "Alpha" still waits for "Build"
    When "Alpha" is cancelled
    Then "Build" is no longer watched

  @id:launch-refusal-names-the-volume
  Scenario: A launch outside the queue into a folder with a low build volume is refused by name
    Given the folder of a launch has a link that leads to a folder on "Build"
    When the launch is asked for
    Then it is refused with a reason that names the disk "Build", its 32 MB free and the link

  @id:reads-each-folder-once-per-reading
  Scenario: The gate reads the links of each folder once between two readings of the Mac
    Given three tasks of "app" wait to start
    When the gate looks at the queue 10 times between two readings of the Mac
    Then the links of each folder were read once

  @id:reads-each-folder-once-per-reading-2
  Scenario: The gate reads the links of each folder once between two readings of the Mac (2)
    Given three tasks of "app" wait to start
    And the gate looks at the queue 10 times between two readings of the Mac
    And the links of each folder were read once
    When the Mac is read again and the gate looks at the queue
    Then the links of each folder were read twice

  @id:measures-each-volume-once
  Scenario: The space of a volume is measured once per reading, however many folders are on it
    Given three tasks of "app" wait to start, each with a worktree of its own on "Build"
    And the checkout of "app" is on the Mac's own disk
    When the Mac is read and the gate looks at the queue 10 times
    Then the space of "Build" was measured once
    And the space of the Mac's own disk was not measured for them

  @id:reading-holds-nobody
  Scenario: While the volumes are read, the gate and the screens go on with the latest reading
    Given the checkout of "app" is on "Build"
    And the gate held "Echo" for it
    When "Build" has 500 GB free and the Mac is read
    Then while the space of "Build" is measured the gate is free
    And the screens still show "Build" as low
    And once it is measured "Echo" starts
