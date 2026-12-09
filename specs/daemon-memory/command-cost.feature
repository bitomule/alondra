@spec:daemon-memory.command-cost
@decision:ended-tasks-live-on-disk
Feature: A command costs what it changes, not the size of the domain
  Each command used to copy the whole domain before applying, so a HOME with many tasks paid
  hundreds of megabytes per command and the daemon peaked at 3.8 GB. A command now allocates in
  proportion to what it changes, and no copy of the domain outlives the command that made it.

  @id:command-cost-independent-of-domain-size
  Scenario: The same command allocates the same on a small and on a realistic HOME
    Given a HOME with 100 tasks and the realistic HOME with 2,300 tasks, each with the running task "Echo" holding an open question
    And each with the same inbox: the 300 notices nobody read of ended tasks not archived
    When the question of "Echo" is answered on each
    Then committing the answer on the realistic HOME allocates at most 1 MB more than on the small HOME

  @id:no-copy-outlives-commands
  Scenario: A thousand commands on running tasks leave no copy of the domain behind
    Given the realistic HOME opened by the domain
    When 1,000 commands that only change the state of its 60 running tasks are committed
    Then the bytes kept allocated afterwards are at most 2 MB above those kept before them
