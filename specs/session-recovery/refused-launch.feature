@spec:session-recovery.refused-launch
@decision:a-refused-launch-goes-on-in-a-new-session
Feature: A host launch Alondra refuses for a cause that repeats goes on in a new session, and then the user chooses
  Before it starts a host process, Alondra checks what it hands the host: its startup data must
  not be empty and must not exceed 256 KiB. A launch refused by one of those checks fails the same
  way every time it is tried with the same session, so it is recorded as a typed fact, the launch
  was refused with its cause, and never as a host that could not be reached. The task then goes
  on by itself in a new session that starts from the task's files, as after a reset, without a
  card and without trying the same launch again. Only when the launch of that new session is
  refused too does the user get a card: it says in plain words what failed and offers to move the
  task to another signed-in account of the same provider, which the user picks, or to cancel it.
  It never offers "Try again". A host that started and does not answer is not a refused launch: it
  counts as one more failure in a row, as `session-recovery.host-outcome` says, and raises no card.

  @id:refused-launch-goes-anew @unit
  Scenario: A launch refused for startup data over the limit goes on in a new session without a card
    Given task "t1" on the Antigravity account "Work" with session "s1"
    And the startup data of a host that resumes "s1" holds more than 256 KiB
    When a host launches for "t1"
    Then no host process is started with that startup data
    And the lifecycle records the fact "host_launch_refused" with the cause "startup_data_too_large" for "s1"
    And the next host starts a session other than "s1" with the handover as its first input
    And the task reads "Sesión nueva: su host no podía arrancar con la anterior" in Spanish and "New session: its host could not start with the earlier one" in English
    And the user has no new card

  @id:refused-new-session-card @unit
  Scenario: A new session whose launch is refused too gets a card with the cause and the other accounts
    Given task "t1" titled "Publicar la versión" on the Antigravity account "Work", with the Antigravity account "Personal" also signed in
    And every launch of a host of "t1" is refused because its startup data holds more than 256 KiB
    When a host launches for "t1" and then for its new session
    Then exactly one card about "t1" is open for the user
    And in Spanish its title is "No arranca ni en una sesión nueva"
    And in English its title is "It does not start even in a new session"
    And its detail in Spanish starts "Los datos con los que arranca superan el límite de 256 KB, y empezar una sesión nueva no lo arregló."
    And its last section is headed "Detalle técnico" in Spanish and "Technical detail" in English
    And its options are "Pasar a «Personal»" and "Cancelar la tarea" in Spanish, "Move to “Personal”" and "Cancel the task" in English
    And no option is "Reintentar" or "Try again"

  @id:refused-card-move-option-moves @unit
  Scenario: Choosing the other account on that card moves the task there in a new session
    Given the card of task "t1" whose new session's launch was refused, offering "Move to “Personal”"
    When the user answers "Move to “Personal”"
    Then the card closes and "t1" is moved to the Antigravity account "Personal"
    And a host starts for "t1" on "Personal" in a new session with the handover
    And no host resumes "s1"

  @id:refused-card-without-other-account @unit
  Scenario: With no other signed-in account of its provider the card offers only to cancel
    Given task "t1" on the Antigravity account "Work", the only signed-in Antigravity account
    And every launch of a host of "t1" is refused because its startup data holds more than 256 KiB
    When a host launches for "t1" and then for its new session
    Then its card offers only "Cancelar la tarea"
    And its detail in Spanish ends with "Inicia sesión en otra cuenta de Antigravity para poder pasarla a ella."

  @id:the-node-guide-fits @unit
  Scenario: The node guide Alondra ships fits the startup data with room to spare
    Given the node guide Alondra ships
    When a Codex node and an Antigravity node are configured with it
    Then the settings of each, the whole guide included, hold at most 128 KiB

  @id:the-host-reads-up-to-the-limit @unit
  Scenario: The host reads as much startup data as Alondra accepts
    Given startup data of 256 KiB
    When a host starts with it
    Then the host reads it whole

  @id:empty-startup-data-is-refused-too @unit
  Scenario: A launch refused for empty startup data goes on in a new session the same way
    Given task "t1" with session "s1" whose host's startup data would be empty
    When a host launches for "t1"
    Then the lifecycle records the fact "host_launch_refused" with the cause "startup_data_empty" for "s1"
    And the next host starts a session other than "s1" and the user has no new card

  @id:unreachable-host-counts-as-a-failure @unit
  Scenario: A host that started and never answers counts as one more failure, without a card
    Given task "t1" that owns a slot, with no failure in a row, whose new host started and never answered on its socket
    When Alondra gives up taking "t1" over
    Then the lifecycle records no fact "host_launch_refused"
    And 1 failure in a row is counted for "t1" and it still owns its slot
    And another host starts for "t1" once that one is proved dead
    And the user has no card about "t1"

  @id:two-launches-one-new-session @unit
  Scenario: Two launches refused at once for the same task start one new session
    Given task "t1" whose launches with session "s1" are refused because its startup data holds more than 256 KiB
    When the user answers "Try again" on a card of "t1" while its owner replaces its ended host
    Then exactly one new session starts for "t1"
    And exactly one host runs for "t1"

  @id:restart-after-refused-launch @unit
  Scenario: A restart after the refused launch and before the new session starts starts one new session
    Given task "t1" whose launch was refused and whose new session is requested and has not started yet
    When the daemon restarts
    Then exactly one new session starts for "t1" and no host resumes "s1"

  @id:old-try-again-card-goes-anew @unit
  Scenario: "Try again" on a card the previous version left for a refused launch starts a new session
    Given task "t1" stopped on a card "Alondra could not resume its session" with "Try again", written by the previous version after its launch was refused with "private bootstrap capacity"
    When the user answers "Try again"
    Then a host starts for "t1" in a new session with the handover
    And the card closes and the user has no new card

  @id:refused-launch-records-read-back @unit
  Scenario: The refused launch facts read back as written
    Given a lifecycle journal holding a fact "host_launch_refused" for each cause "startup_data_too_large" and "startup_data_empty"
    When each record is written and read again
    Then each record reads back equal to what was written
    And a journal written by the previous version, without those facts, reads back unchanged
