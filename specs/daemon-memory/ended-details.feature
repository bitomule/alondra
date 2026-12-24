@spec:daemon-memory.ended-details
@decision:ended-tasks-live-on-disk
@decision:ended-task-cards-keep-their-text
Feature: An ended task keeps a summary in memory and its details on disk
  A done or cancelled task keeps in memory what lists and the read index show of it: its title,
  state, dates, pull requests and the cards that still wait in the inbox. Its other cards, its
  validation, its specs and its stages stay on disk. They are read when someone opens the task, its
  specs or one of its cards, when a command names them and when the task is reopened, and they
  leave memory again once that is over.

  @id:ended-details-hold-no-memory @unit
  Scenario: Ended tasks' cards, validations, specs and stages take no memory once loaded
    Given the realistic HOME
    And the same HOME without the cards, validations, specs and stages of its ended tasks
    When the domain is opened on each
    Then the bytes kept allocated on the realistic HOME are at most 2 MB above those of the HOME without them

  @id:task-ending-releases-details @unit
  Scenario: A task that ends releases its details
    Given the running task "Echo" with 200 answered cards, a validation of 2 MB, specs of 200 KB and 10 stage runs
    When "Echo" is done
    Then the bytes kept allocated drop by at least 90% of what those cards, validation, specs and stages took

  @id:waiting-card-stays @unit
  Scenario: A card of an ended task that still waits stays in memory and in the inbox
    Given the ended task "Echo", not archived, with the unread notice "Build finished" and 20 answered cards
    When the domain is opened
    Then the inbox shows "Build finished" and "Build finished" is in memory
    And the 20 answered cards of "Echo" are not in memory
    And once the user reads "Build finished" it leaves memory and is recorded as read on disk

  @id:screens-read-disk @unit
  Scenario: The screens of an ended task show what they showed with it in memory
    Given the ended task "Echo" with answered cards, a final result, a validation, specs and stages
    When the screen of "Echo", the screen of its specs and the screen of its final result are built
    Then each screen equals the one built by a domain that keeps "Echo"'s cards, validation, specs and stages in memory
    And the bytes kept allocated after the screens are built are at most 64 KB above those kept before

  @id:command-on-ended-card @unit
  Scenario: A command that names a card of an ended task gets the outcome it got with the card in memory
    Given the ended task "Echo" with the answered question "Pick a database"
    When the user answers "Pick a database" again
    Then the command is refused with the same code and message as by a domain that keeps "Echo"'s cards in memory
    And afterwards the cards of "Echo" are not in memory

  @id:reopened-task-has-its-details @unit
  Scenario: A reopened task goes on with all its details
    Given the task "Echo" ended with 30 cards, a validation, specs and stages, all of them out of memory
    When "Echo" is reopened and told "Go on"
    Then "Echo"'s cards, validation, specs and stages in memory equal those it had when it ended
    And once "Echo" is done again its cards, validation, specs and stages leave memory

  @id:restart-keeps-details-on-disk @unit
  Scenario: After a restart an ended task's details stay on disk and still reopen
    Given the task "Echo" ended with 30 cards, a validation, specs and stages
    When the daemon restarts and opens the domain
    Then "Echo"'s cards, validation, specs and stages are not in memory
    And reopening "Echo" brings back the same cards, validation, specs and stages it had before the restart

  @id:related-tasks-read-ended-details @unit
  Scenario: A task that builds on an ended one reads its validation and final result from disk
    Given the ended task "Echo" with 12 validation records and the final result "Echo landed"
    And the task "Foxtrot" that continues "Echo" and the task "Golf" that depends on "Echo"
    When "Foxtrot" delivers its work and "Golf" starts
    Then "Foxtrot"'s validation counts "Echo"'s 12 records, as with "Echo"'s details in memory
    And the context "Golf" starts from quotes "Echo landed"

  @id:ended-cards-keep-their-text @unit
  Scenario: A card of an ended task keeps its whole text
    Given the task "Echo" whose final result is 9,000 characters long
    When "Echo" is done and the retention pass runs
    Then "Echo"'s final result read back from disk keeps its 9,000 characters
