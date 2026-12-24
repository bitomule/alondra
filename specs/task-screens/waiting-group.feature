@spec:task-screens.waiting-group
@decision:three-task-counts
Feature: Every open task is in the inbox, working or queued
  An open task is in exactly one of three groups, and every surface (the task list, the header,
  the Mac window, the TUI, `alondra status` and the Live Activity) counts it in that one.
  «Bandeja»: it waits for the user (a question, an action, a test, a result or a plan to review)
  with nothing of its own running. «Trabajando»: it uses a slot of the working limit: a
  turn, a step Alondra takes for it, or commands that still run, even while a card of it waits for
  the user; that card is in the inbox of cards from the start. «En cola»: everything else that is
  open: it waits for a free slot, memory, disk, a usage limit, the provider's service, another task
  or a step, or the user paused it. A task that owns a slot and lends it while it waits does not use
  it; below, a task that holds a slot is one that uses it. A task that ended is in none. Each row
  still says what it waits for.

  @id:one-group @unit
  Scenario: With every slot taken, only the tasks that hold one are working
    Given the working limit is 3
    And 3 tasks hold a slot
    And 4 tasks wait for a free slot
    And 2 tasks wait for the user to answer a question
    When the task list is shown in Spanish
    Then its groups are exactly "Bandeja", "Trabajando" and "En cola", in that order
    And "Bandeja" holds 2 tasks, "Trabajando" holds 3 and "En cola" holds 4

  @id:header-counts-once @unit
  Scenario: The header counts every open task once, in one of three counts
    Given the working limit is 3
    And 3 tasks hold a slot
    And 4 tasks wait for a free slot
    And 2 tasks wait for the user to answer a question
    When the header is shown in Spanish
    Then its task counts are exactly "2 en bandeja", "3 trabajando" and "4 en cola"

  @id:group-title-per-language @unit
  Scenario Outline: The groups have one name in each language
    Given a task waits for the user, a task holds a slot and a task waits for a free slot
    When the task list is shown in <language>
    Then its groups are exactly "<inbox>", "<working>" and "<queued>"

    Examples:
      | language | inbox   | working    | queued  |
      | Spanish  | Bandeja | Trabajando | En cola |
      | English  | Inbox   | Working    | Queued  |

  @id:reviews-are-in-the-inbox @unit
  Scenario: A result or a plan that waits for the user's review is in the inbox
    Given a task delivered a result the user has not accepted
    And a task presented a plan the user has not approved
    When the task list is shown in Spanish
    Then the group "Bandeja" holds both tasks

  @id:question-while-commands-run @unit
  Scenario Outline: A task that waits for the user while its command runs is working until the command ends
    Given a task's node ended its turn with <card> while 1 of its commands still runs
    When the task list is shown in Spanish
    Then the task is in the group "Trabajando"
    And the header counts it in "1 trabajando" and not as "en bandeja"
    And the inbox of cards lists that card
    And after the command ends and the turn that reads its outcome ends, with the card still open, the task is in the group "Bandeja"
    And the header counts it in "1 en bandeja" and not as "trabajando"

    Examples:
      | card                             |
      | a question to the user           |
      | a result the user must review    |
      | a plan the user must approve     |

  @id:resumed-task-that-waits-for-room @unit
  Scenario: A task the user paused, or resumed while it waits for a slot, is queued
    Given the user paused a task
    And a task the user paused was resumed and waits for a free slot
    When the task list is shown in Spanish
    Then the group "En cola" holds both tasks
    And the row of the paused task reads "la pausaste"

  @id:row-says-what-it-waits-for @unit
  Scenario: A task that waits for room to start is queued and its row says for what
    Given a task waits for memory
    And a task waits for disk space
    And a task waits for its account's usage limit
    And a task waits for its provider's service
    When the task list is shown in Spanish
    Then the group "En cola" holds the four tasks
    And the row of the task that waits for disk space reads "Espacio en disco · se reanuda sola"

  @id:other-tasks-is-queued @unit
  Scenario: A task that waits for another task is queued
    Given a task waits for another task to end
    When the task list is shown in Spanish
    Then the task is in the group "En cola"

  @id:held-starts-said-on-the-group @unit
  Scenario: The queued group says why new starts are held
    Given the Mac is short of memory and new starts are held
    And a task waits for memory
    When the task list is shown in Spanish
    Then the group "En cola" has the subtitle "Los arranques nuevos esperan: el Mac va justo de memoria"

  @id:queued-row-never-says-working @unit
  Scenario: The row of a queued task says it waits for its turn
    Given the working limit is 1 and 1 task holds the slot
    And a task waits for a free slot
    When the task list is shown in Spanish
    Then the row of the waiting task reads "En cola · espera su turno"
    And the row of the task that holds the slot reads "Trabajando"

  @id:cleanup-turn-is-closing @unit
  Scenario: A task whose node cleans up before closing counts by its slot and its row says it is closing
    Given the user accepted the result of a task that owns its slot
    And the user accepted the result of another task, which owns no slot
    And the node of each runs the turn in which it cleans up before Alondra closes it
    When the task list is shown in Spanish
    Then the task that owns its slot is in the group "Trabajando"
    And the task that owns no slot is in the group "En cola"
    And the row of each says "Limpiando antes de cerrar", not "Trabajando"

  @id:commands-are-working @unit
  Scenario: A task whose commands still run is working
    Given the working limit is 2
    And a task's node ended its turn while 2 of its commands still run
    When the task list is shown in Spanish
    Then the task is in the group "Trabajando"
    And the header has the count "1 trabajando"

  @id:alondra-step-is-working @unit
  Scenario: A task Alondra is starting holds a slot and is working
    Given the working limit is 3
    And Alondra is starting the node of a task that got a slot
    When the task list is shown in Spanish
    Then the task is in the group "Trabajando"

  @id:every-open-task-once @unit
  Scenario: Every open task is counted once and an ended task is not counted
    Given any set of tasks in any state the domain can reach
    When the header is shown
    Then the three task counts add up to the number of open tasks
    And the "trabajando" count equals the number of tasks that use a slot
    And a task that owns a slot and lends it is not in the "trabajando" count

  @id:mac-subtitle @unit
  Scenario: The Mac window says the same three counts
    Given 2 tasks wait for the user, 3 tasks hold a slot and 4 tasks wait for a free slot
    When the Mac window is shown in Spanish
    Then its subtitle reads "2 en bandeja · 3 trabajando · 4 en cola"

  @id:tui-header @unit
  Scenario: The TUI header shows the same three counts
    Given 2 tasks wait for the user, 3 tasks hold a slot and 4 tasks wait for a free slot
    When the TUI header is drawn in Spanish
    Then it shows "2 en bandeja", "3 trabajando" and "4 en cola"
    And it shows no count "en espera" or "en pausa"

  @id:status-command @unit
  Scenario: alondra status prints the same three counts
    Given 2 tasks wait for the user, 3 tasks hold a slot and 4 tasks wait for a free slot
    When `alondra status --json` runs
    Then its `counts` carry `needs_you` 2, `working` 3 and `queued` 4
    And it carries no count `paused` or `other_waiting`

  @id:live-activity @unit
  Scenario: The Live Activity carries the same three counts as the header
    Given 2 tasks wait for the user, 3 tasks hold a slot and 4 tasks wait for a free slot
    When the Mac sends the Live Activity's counts to the iPhone
    Then they carry `needs_you` 2, `working` 3 and `queued` 4
    And they carry no count `paused` or `other_waiting`
