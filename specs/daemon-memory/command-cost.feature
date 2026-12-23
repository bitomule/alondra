@spec:daemon-memory.command-cost
@decision:ended-tasks-live-on-disk
Feature: A command costs what it changes, not the size of the domain
  Each command used to copy the whole domain before applying, so a HOME with many tasks paid
  hundreds of megabytes per command and the daemon peaked at 3.8 GB. A command now allocates in
  proportion to what it changes, and no copy of the domain outlives the command that made it.

  Its time followed the size of the domain too: telling a node took about 1 ms on a HOME of 100
  tasks and between 19 and 41 ms on one of 2,300, because each commit compared, checked and
  rebuilt every task, card and validation. A command now spends much less of its time on the size
  of the domain, but not none yet: the read index, many rules and the saving of a task's history
  still read more on the realistic HOME. The limit is a ratchet: on the realistic HOME asking and
  answering costs at most four times what it costs on a HOME of 100 tasks, each change that makes
  a command cost less of the domain lowers that limit, and the goal is three times. A command
  finds the task each node works on without a look at every task per running node. Every
  invariant the domain checks is still checked, and what the daemon serves still equals what a
  rebuild from the whole domain gives.

  @id:command-cost-independent-of-domain-size @unit
  Scenario: The same command allocates the same on a small and on a realistic HOME
    Given a HOME with 100 tasks and the realistic HOME with 2,300 tasks, each with the running task "Echo" holding an open question
    And each with the same inbox: the 300 notices nobody read of ended tasks not archived
    When the question of "Echo" is answered on each
    Then committing the answer on the realistic HOME allocates at most 1 MB more than on the small HOME

  @id:no-copy-outlives-commands @unit
  Scenario: A thousand commands on running tasks leave no copy of the domain behind
    Given the realistic HOME opened by the domain
    When 1,000 commands that only change the state of its 60 running tasks are committed
    Then the bytes kept allocated afterwards are at most 2 MB above those kept before them

  @id:tell-time-independent-of-domain-size @unit
  Scenario: Telling a running node allocates at most 2.5 KB more per extra task of the domain
    Given a HOME with 100 tasks and the realistic HOME with 2,300 tasks, each with 60 running tasks
    And 60 "TellNode" commands already committed on each, one per running task
    When 20 "TellNode" commands to the running tasks are committed on each
    Then the bytes the process allocates per command on the realistic HOME are at most 2.5 KB per extra task more than on the small HOME
    And the count does not depend on how busy the Mac is, because bytes allocated are counted, not time

  @id:question-time-independent-of-domain-size @unit
  Scenario: Asking and answering a question costs at most four times more on the realistic HOME than on a small one
    Given a HOME with 100 tasks and the realistic HOME with 2,300 tasks, each with 60 running tasks
    When the node of a running task asks a question and the user answers it, 100 times on each HOME, in 10 rounds that alternate between the two HOMEs
    Then the median over the rounds of the processor time per command on the realistic HOME is at most 4 times the one on the small HOME

  @id:node-tasks-found-without-a-look-per-node @unit
  Scenario: Telling a node does not look through every task once per running node
    Given a HOME with 2,300 tasks, 60 of them running, each on a node of its own that runs through the Agent SDK
    When one "TellNode" command to a running task is committed and the read index is built after it
    Then the tasks looked at to find the task of a node are at most 10 per task of the domain, 23,000 in all

  @id:every-invariant-still-checked @unit
  Scenario: Every command on the realistic HOME leaves a domain that passes the check over the whole domain
    Given the realistic HOME opened by the domain
    When 300 commands are committed, mixing "TellNode", "AskQuestion", "AnswerQuestion" and "CancelTask" on its running tasks
    Then after each command the check of every invariant over the whole domain accepts the domain the command left
    And after each command the inbox, its counts and the read index equal the ones built from scratch from that domain

  @id:breaking-an-invariant-still-refused @unit
  Scenario: A change that breaks an invariant is refused on the realistic HOME
    Given the realistic HOME opened by the domain, with the running task "running-7" holding an open worktree
    When a change that leaves "running-7" cancelled with that worktree still open is committed
    Then the commit is refused with "Task running-7 ended with a worktree of its own still there"
    And the domain keeps the revision it had before the change
