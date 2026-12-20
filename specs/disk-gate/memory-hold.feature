@spec:disk-gate.memory-hold
Feature: A queue held by memory with no node working asks the user for help
  Memory can keep the gate from starting anything while no node of Alondra works or is starting.
  Waiting cannot fix that: the memory is held by the system or by other programs. The gate then
  tells the user who holds it and what they can do, and closes that card once it starts work
  again. It never waits in silence, and it never decides by a timer: the card follows what the
  gate measures. While a node works, memory only paces new starts and raises no card.

  Background:
    Given the task "Echo" waits to start, alone in the queue

  @id:card-names-who-holds-memory @unit
  Scenario: Memory holds the queue with no node working and the user gets a card
    Given no node works or starts
    And memory has no room for one more node
    And the system holds 8.5 GB, swap holds 8.6 GB and another program holds 2.1 GB
    When the gate looks at the queue
    Then the user sees one card that names the system memory, the swap and the other program with their sizes
    And the card says the user can restart the Mac or close those programs

  @id:one-card-while-held @unit
  Scenario: A queue that stays held keeps the same single card
    Given the card is open
    When the gate looks at the queue again and memory still has no room
    Then the user still sees exactly one card about memory

  @id:card-closes-when-admitting @unit
  Scenario: The card closes when the gate starts work again
    Given the card is open
    When memory has room and the gate admits "Echo"
    Then the card closes by itself

  @id:no-card-while-a-node-works @unit
  Scenario: Memory that only paces starts raises no card while a node works
    Given a node works
    And memory has no room for one more node
    When the gate looks at the queue
    Then the user sees no card about memory

  @id:next-is-not-blocked-by-dependencies @unit
  Scenario: A task that waits for another task is never the next to start
    Given the task "Alpha" waits for the task "Beta", which is not done, and was queued before "Echo"
    When the gate has room and chooses the next task
    Then it starts "Echo" and not "Alpha"
