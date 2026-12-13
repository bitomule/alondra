@spec:disk-gate.answered-turn
@decision:an-answered-task-goes-on-over-the-cap
Feature: A task the user answers goes back to work before anything new starts
  A node that asks the user a question gives up its slot while it waits: a task waiting for the
  user holds no slot, however long the user takes, and the gate may start other work in it. When
  the answer arrives, the task goes back to work at once while its prompt cache is still alive:
  less than one hour since its last request to the model. It does so even when every slot is busy,
  going at most one task over the limit of working nodes, and it never stops a node that works.
  Memory and disk still hold it as they hold one more node. An answered task whose cache is gone,
  or that finds the one place over the limit taken, waits for a slot ahead of every task that has
  never started, whatever their priority. Every decision is taken when an event arrives (the
  answer, a slot freed, a node that ends) and compares the times it has: no timer decides.

  Background:
    Given the limit of working nodes is 3
    And the gate reads the time from a virtual clock

  @id:waiting-takes-no-slot
  Scenario: A task waiting for the user holds no slot
    Given the tasks "Alpha", "Bravo" and "Charlie" work
    And "Charlie" asks the user a question and waits for the answer
    And the task "Delta" has never started and waits in the queue
    When the gate looks at the queue
    Then the gate counts 2 working nodes
    And the gate admits "Delta"

  @id:answer-goes-over-the-cap
  Scenario: An answer within the cache's hour goes back to work with every slot busy
    Given the tasks "Alpha", "Bravo" and "Delta" work
    And "Charlie" waits for the user, with its last request to the model at 10:00
    When the user answers "Charlie" at 10:40
    Then the gate gives "Charlie" its turn at once
    And the gate counts 4 working nodes
    And "Alpha", "Bravo" and "Delta" go on working

  @id:over-the-cap-holds-new-starts
  Scenario: While a task works over the limit, nothing new starts
    Given "Charlie" works over the limit next to "Alpha", "Bravo" and "Delta"
    And the task "Echo" has never started and waits in the queue
    When "Alpha" ends its work
    Then the gate counts 3 working nodes
    And "Echo" still waits for a slot
    When "Bravo" ends its work
    Then the gate admits "Echo"

  @id:one-over-the-cap
  Scenario: Only one answered task goes over the limit at a time
    Given "Charlie" works over the limit next to "Alpha", "Bravo" and "Delta"
    And "Foxtrot" waits for the user, with its last request to the model at 10:30
    When the user answers "Foxtrot" at 10:45
    Then "Foxtrot" waits for a slot, first in the queue
    And the gate counts 4 working nodes

  @id:expired-cache-waits-for-a-slot
  Scenario: An answer after the cache's hour waits for a slot
    Given the tasks "Alpha", "Bravo" and "Delta" work
    And "Charlie" waits for the user, with its last request to the model at 10:00
    When the user answers "Charlie" at 11:00
    Then "Charlie" waits for a slot, first in the queue
    And the gate counts 3 working nodes

  @id:unknown-last-request-waits
  Scenario: An answered task whose last request is unknown waits for a slot
    Given the tasks "Alpha", "Bravo" and "Delta" work
    And "Charlie" waits for the user and no request of its session to the model is recorded
    When the user answers "Charlie"
    Then "Charlie" waits for a slot, first in the queue

  @id:answered-ahead-of-new-starts
  Scenario: An answered task takes a freed slot before a new start of higher priority
    Given the tasks "Alpha", "Bravo" and "Delta" work
    And the task "Echo" of high priority has never started and waits in the queue since 09:00
    And "Charlie" of normal priority was answered at 11:00 and waits for a slot
    When "Alpha" ends its work
    Then the gate gives the slot to "Charlie"
    And "Echo" still waits for a slot

  @id:answered-tasks-by-priority-then-age
  Scenario: Among answered tasks, priority goes first and then the oldest answer
    Given the tasks "Alpha", "Bravo" and "Delta" work
    And "Charlie" of normal priority was answered at 11:00 and waits for a slot
    And "Golf" of high priority was answered at 11:10 and waits for a slot
    And "Hotel" of normal priority was answered at 10:50 and waits for a slot
    When "Alpha", "Bravo" and "Delta" end their work
    Then the gate gives turns in the order "Golf", "Hotel", "Charlie"

  @id:permission-answer-goes-over-the-cap
  Scenario: An answer to a permission asked inside a turn goes on the same way
    Given the tasks "Alpha", "Bravo" and "Delta" work
    And "Charlie" holds a permission open inside its turn, with its last request to the model at 10:00
    When the user allows it at 10:05
    Then the gate gives "Charlie" its turn at once
    And the gate counts 4 working nodes

  @id:memory-holds-the-extra-place
  Scenario: Memory with no room for one more node holds the answered task
    Given the tasks "Alpha", "Bravo" and "Delta" work
    And memory has no room for one more node
    And "Charlie" waits for the user, with its last request to the model at 10:00
    When the user answers "Charlie" at 10:10
    Then "Charlie" waits, first in the queue
    And "Alpha", "Bravo" and "Delta" go on working

  @id:disk-holds-the-extra-place
  Scenario: A disk under its floor holds the answered task
    Given the tasks "Alpha", "Bravo" and "Delta" work
    And the disk "Charlie" writes to is under its floor
    And "Charlie" waits for the user, with its last request to the model at 10:00
    When the user answers "Charlie" at 10:10
    Then "Charlie" waits for the disk, first in the queue

  @id:right-survives-a-restart
  Scenario: The daemon restarts between the answer and the turn
    Given the tasks "Alpha", "Bravo" and "Delta" work
    And "Charlie" waits for the user, with its last request to the model at 10:00
    And the user answers "Charlie" at 10:10 while memory has no room for one more node
    When the daemon restarts at 10:20 and memory has room
    Then the gate gives "Charlie" its turn over the limit
    And the gate counts 4 working nodes

  @id:answer-arrives-twice
  Scenario: The same answer arriving twice gives one turn
    Given the tasks "Alpha", "Bravo" and "Delta" work
    And "Charlie" waits for the user, with its last request to the model at 10:00
    When the user's answer to "Charlie" arrives twice at 10:10
    Then the gate gives "Charlie" exactly one turn
    And the gate counts 4 working nodes
