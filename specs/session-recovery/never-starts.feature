@spec:session-recovery.never-starts
@decision:a-session-is-resumed-only-when-it-can-open
Feature: A session Claude never starts in is replaced by a new one, and then the user is told why
  Even when the folder and the transcript are there, Claude may never start in a resumed
  session: each new host ends before Claude says anything. After 4 such hosts in a row Alondra
  records a typed fact, the resumed session never started, and the task goes on in a new
  session that inherits its mission, approved plan, branch and pull requests. It neither asks
  the user nor tries the same session again. Only when Claude does not start in 4 hosts in a
  row of that new session either does the user get a card, which names that cause and offers
  something other than trying again: move the task to another account of the same provider, or
  cancel it. A task resting after its delivery gets the same transition the next time a host
  launches for it. Hosts that end because the account is signed out or the disk is full are not
  counted here: those have their own cards.

  @id:resumed-never-starts-goes-anew @unit
  Scenario: A resumed session Claude never starts in is replaced by a new session without a card
    Given task "t1" with session "s1", its folder and its transcript on disk
    And Claude never says anything in a host that resumes "s1"
    When 4 hosts in a row that resume "s1" end before Claude said anything
    Then the lifecycle records the fact "resumed_session_never_started" for "s1"
    And the next host starts a session other than "s1" with the handover as its first input
    And the task reads "Sesión nueva: Claude no arrancaba en la anterior" in Spanish and "New session: Claude did not start in the earlier one" in English
    And no host resumes "s1" again and the user has no new card

  @id:delivered-resting-task @unit
  Scenario: A delivered task resting with its host closed whose session never starts goes on anew when the user writes to it
    Given task "t1" that delivered pull request #7 and rests with its host closed
    And Claude never says anything in a host that resumes its session
    When the user tells "t1" "Rename the column to Amount"
    Then after 4 silent hosts a new session starts in the task's folder
    And its first input holds the handover, pull request #7 and the text "Rename the column to Amount"
    And the user has no card about "t1"

  @id:new-session-never-starts-card @unit
  Scenario: A new session Claude never starts in either gets a card with that cause and another way out
    Given task "t1" titled "Publicar la versión" on the Claude account "Work", with the Claude account "Personal" also signed in
    And Claude never says anything in any host of "t1"
    When 4 hosts resume its session in a row, and then 4 hosts of its new session in a row, all end before Claude said anything
    Then exactly one card about "t1" is open for the user
    And in Spanish its title is "«Publicar la versión» se paró: Claude no arranca ni en una sesión nueva"
    And in English its title is "“Publicar la versión” stopped: Claude does not start even in a new session"
    And its detail in Spanish says "Alondra empezó una sesión nueva con todo su contexto y Claude tampoco arrancó en 4 intentos seguidos en la cuenta «Work»."
    And its options are "Pasar a «Personal»" and "Cancelar la tarea" in Spanish, "Move to “Personal”" and "Cancel the task" in English
    And no option is "Reintentar" or "Try again"

  @id:card-move-option-moves @unit
  Scenario: Choosing the other account on that card moves the task there
    Given the card of task "t1" whose new session never started, offering "Move to “Personal”"
    When the user answers "Move to “Personal”"
    Then the card closes and "t1" is moved to the Claude account "Personal"
    And a host starts for "t1" on "Personal" in a new session with the handover

  @id:card-without-other-account @unit
  Scenario: With no other signed-in account of its provider the card offers only to cancel
    Given task "t1" on the Claude account "Work", the only signed-in Claude account
    When 4 hosts resume its session and then 4 hosts of its new session all end before Claude said anything
    Then its card offers only "Cancelar la tarea"
    And its detail in Spanish ends with "Inicia sesión en otra cuenta de Claude para poder pasarla a ella."

  @id:new-session-cancelled-card @unit
  Scenario: A new session asked for because the earlier one cannot open, and cancelled before any host starts, gets a card with the cause
    Given task "t1" titled "Publicar la versión" on the Claude account "Work", with the Claude account "Personal" also signed in
    And its session "s1" cannot open, so Alondra asks for a new session with the handover
    When that change is cancelled with the cause "could not prepare the handover" before any host starts
    Then exactly one card about "t1" is open for the user
    And in Spanish its title is "«Publicar la versión» se paró: no se pudo empezar una sesión nueva"
    And in English its title is "“Publicar la versión” stopped: a new session could not be started"
    And its detail holds "could not prepare the handover"
    And its options are "Pasar a «Personal»" and "Cancelar la tarea" in Spanish, "Move to “Personal”" and "Cancel the task" in English
    And no option is "Reintentar" or "Try again"
    And Alondra does not ask for the new session again until a host launches for "t1"

  @id:new-session-cancelled-without-other-account @unit
  Scenario: With no other signed-in account of its provider that card offers only to cancel
    Given task "t1" on the Claude account "Work", the only signed-in Claude account
    And its session "s1" cannot open, so Alondra asks for a new session with the handover
    When that change is cancelled before any host starts
    Then its card offers only "Cancelar la tarea"
    And its detail in Spanish ends with "Inicia sesión en otra cuenta de Claude para poder pasarla a ella."

  @id:new-session-cancelled-later-launch @unit
  Scenario: A later launch after that card still asks for a new session and never resumes the one that cannot open
    Given the card of task "t1" whose new session was cancelled before any host started
    When the user answers "Move to “Personal”"
    Then the card closes and a host starts for "t1" on "Personal" in a new session with the handover
    And no host resumes "s1"

  @id:folder-cannot-be-recreated-card @unit
  Scenario: A folder git cannot recreate gets a card that says so and offers to cancel
    Given task "t1" titled "Publicar la versión" whose folder was deleted
    And git refuses to add the worktree with "fatal: not a git repository"
    When a host would launch for "t1"
    Then no host launches for "t1"
    And its card's title in Spanish is "«Publicar la versión» se paró: su carpeta de trabajo se borró y no se pudo recrear"
    And in English "“Publicar la versión” stopped: its work folder was deleted and could not be recreated"
    And its detail holds "fatal: not a git repository"
    And its only option is "Cancelar la tarea"

  @id:full-disk-waits @unit
  Scenario: A folder that cannot be recreated because the disk is full waits for the disk without a card
    Given task "t1" whose folder was deleted and whose disk is full
    When a host would launch for "t1"
    Then "t1" waits for room on that disk and the user has no card about it
    And when the disk has room the folder is recreated and a new session starts

  @id:external-causes-keep-try-again @unit
  Scenario Outline: A stop whose cause the user fixes outside Alondra keeps "Try again"
    When task "t1" whose host stopped because <cause>
    Then its card offers "Reintentar" and "Cancelar la tarea"

    Examples:
      | cause                                |
      | its Claude account is not signed in  |

  @id:silent-hosts-reset @unit
  Scenario: A host in which Claude speaks resets the count of silent hosts
    Given task "t1" whose last 3 hosts that resumed "s1" ended before Claude said anything
    When the next host resumes "s1" and Claude answers
    Then the task keeps session "s1" and no new session is recorded
    And 3 later silent hosts in a row do not start a new session
