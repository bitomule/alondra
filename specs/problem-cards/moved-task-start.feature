@spec:problem-cards.moved-task-start
Feature: A task moved to another account starts there by itself
  Once a task's move to another account is done, the node on the destination account belongs to
  the move: it starts as soon as the Mac has room for it, by itself. A task that waits for that
  start is not a task whose node the user closed, so it never gets the card asking to relaunch
  it or cancel it. While it waits it reads that it starts when there is room. This holds for a
  move the user asks for and for one Alondra makes when a usage limit holds the task.

  @id:moved-task-waits-for-a-slot-without-a-card @unit
  Scenario: A moved task waits for a free slot without a card
    Given at most 5 tasks work at once and 5 tasks work
    And a task on the Claude account "Work" that ran before and waits on its usage limit
    When the user moves it to the Claude account "Personal" and the move is done
    Then no card about the task is open for the user
    And the task reads "Arranca cuando haya sitio" in Spanish and "Starts when there is room" in English
    And when one of the 5 tasks ends, exactly one host starts for it, on "Personal"

  @id:moved-task-starts-at-once @unit
  Scenario: A moved task starts at once when there is room
    Given at most 5 tasks work at once and 1 task works
    And a task on the Claude account "Work" that ran before and waits on its usage limit
    When the user moves it to the Claude account "Personal" and the move is done
    Then exactly one host starts for it, on "Personal"
    And no card about the task is open for the user

  @id:moved-task-start-survives-a-restart @unit
  Scenario: A daemon restart while the moved task waits for a slot keeps it waiting without a card
    Given a task whose move to the Claude account "Personal" is done and that waits for a free slot
    When the daemon restarts
    Then no card about the task is open for the user
    And when a slot frees, exactly one host starts for it, on "Personal"
