@spec:session-recovery.never-starts
@decision:a-session-is-resumed-only-when-it-can-open
Feature: A session that does not open goes the way of the cause its provider gives
  A host may end before its session opens even when the launch check found the folder and the
  conversation. That host records a typed cause: the startup failure reason Claude's SDK gives,
  the JSON-RPC error code agy or Codex answers the resume with, or, when the provider gives
  none, the process's exit status or signal. That cause alone decides what follows, and Alondra
  never decides on the text of an error; only a work folder that cannot be used, or a session
  that never ran a turn, is replaced by a new host after a wait, bounded like any host
  replacement. A session the provider refused to resume goes on in a new session with the handover. A
  work folder Claude cannot use runs the launch check again, which recreates it. A cause the
  user fixes outside Alondra stops the task on a card that names it and keeps "Try again". A host
  that resumed the session and ended without a cause from its provider is followed by a new
  session, without a card. A new session whose host ends without a cause from its provider
  stops the task on a card that names the exit status or signal and offers another account or
  cancelling, never trying again. Hosts Alondra ends itself (a restart, a pause for memory, a
  stop) are no failure and lead to none of this. A signed-out account and a full disk keep their
  own paths. Out of scope: a task whose session never started, and a host that ends after its
  session opened.

  @id:startup-cause-recorded
  Scenario Outline: A host that ends before its session opens records the cause it ended with
    Given task "t1" with session "s1" whose host ends before its session opens
    When the host ends with <report>
    Then the lifecycle records the cause <cause> for that host

    Examples:
      | report                                                              | cause                                     |
      | Claude's startup failure reason "worktree_resume_refused"           | provider reason "worktree_resume_refused" |
      | agy refusing "session/resume" with the error code -32603            | provider error -32603                     |
      | the exit status 1 and no reason from its provider                   | exit status 1                             |
      | the signal 9 and no reason from its provider                        | signal 9                                  |

  @id:claude-startup-reasons-have-one-path
  Scenario Outline: Every startup failure reason Claude's SDK gives has exactly one path
    Given task "t1" with session "s1" whose host ends before its session opens with Claude's startup failure reason <reason>
    When Alondra handles the end of that host
    Then it takes the path <path>

    Examples:
      | reason                                 | path               |
      | "session_held_by_background"           | session refused    |
      | "worktree_resume_refused"              | session refused    |
      | "worktree_unverified"                  | session refused    |
      | "cwd_unavailable"                      | work folder        |
      | "org_pin_api_key_conflict"             | outside Alondra    |
      | "provider_not_allowed"                 | outside Alondra    |
      | "org_verify_failed"                    | outside Alondra    |
      | "org_pin_mismatch"                     | outside Alondra    |
      | "managed_settings_invalid"             | outside Alondra    |
      | "remote_settings_required_unavailable" | outside Alondra    |
      | "gateway_signin_required"              | outside Alondra    |
      | "gateway_access_denied"                | outside Alondra    |
      | "proxy_invalid"                        | outside Alondra    |
      | "temp_dir_unusable"                    | outside Alondra    |
      | "shell_tool_missing"                   | outside Alondra    |
      | "cli_version_too_old"                  | outside Alondra    |
      | "bypass_root"                          | outside Alondra    |
      | "org_config_required_unavailable"      | outside Alondra    |
      | "org_config_refused"                   | outside Alondra    |
      | a reason this version does not know    | outside Alondra    |

  @id:catalog-covered
  Scenario: The list of Claude's startup failure reasons is the SDK's
    Given the catalog of the SDK's startup failure reasons Alondra's agent protocol records
    When the reasons with a path are compared with it
    Then every reason in the catalog has a path and no path names a reason missing from it

  @id:refused-session-goes-anew
  Scenario: A session its provider refuses to resume goes on in a new session without a card
    Given task "t1" with session "s1", its folder and its transcript on disk
    When the host that resumes "s1" ends before its session opens with Claude's startup failure reason "worktree_resume_refused"
    Then the next host starts a session other than "s1" with the handover as its first input
    And the task reads "Sesión nueva: Claude no aceptó reanudar la anterior (worktree_resume_refused)" in Spanish and "New session: Claude refused to resume the earlier one (worktree_resume_refused)" in English
    And no host resumes "s1" again and the user has no new card

  @id:agy-refused-session-goes-anew
  Scenario: A session agy does not hold goes on in a new session without a card
    Given task "t1" on Antigravity with session "s1" whose agy offers no listing of its sessions
    When agy refuses to resume "s1" with the error code -32603
    Then a new agy session starts in the same worktree with the handover as its first input
    And the user has no new card

  @id:work-folder-cause-runs-the-check
  Scenario: A work folder Claude cannot use runs the launch check again
    Given task "t1" with session "s1" whose folder is deleted after the launch check and before Claude starts
    When the host ends before its session opens with Claude's startup failure reason "cwd_unavailable"
    Then the folder is recreated from the task's branch and a new session starts in it with the handover
    And the user has no new card

  @id:external-causes-keep-try-again
  Scenario Outline: A stop whose cause the user fixes outside Alondra names it and keeps "Try again"
    Given task "t1" titled "Publicar la versión" whose host stopped because <cause>
    Then exactly one card about "t1" is open for the user, offering "Reintentar" and "Cancelar la tarea"
    And <title>
    And no new session is started for "t1"

    Examples:
      | cause                                                        | title                                                                                                                                                                                                  |
      | its Claude account is not signed in                          | its title is the one of a Claude account that is not signed in                                                                                                                                         |
      | Claude gave the startup failure reason "cli_version_too_old" | in Spanish its title is "«Publicar la versión» se paró: Claude no arranca (cli_version_too_old)" and in English "“Publicar la versión” stopped: Claude does not start (cli_version_too_old)" |
      | Claude gave the startup failure reason "org_pin_mismatch"    | in Spanish its title is "«Publicar la versión» se paró: Claude no arranca (org_pin_mismatch)" and in English "“Publicar la versión” stopped: Claude does not start (org_pin_mismatch)"       |

  @id:external-cause-try-again-resumes
  Scenario: "Try again" on a stop the user fixed outside Alondra runs the launch again in the same session
    Given task "t1" with session "s1" stopped on the card of Claude's startup failure reason "cli_version_too_old"
    And the user updated Claude outside Alondra
    When the user answers "Reintentar"
    Then the card closes and a host runs the launch check and resumes "s1"

  @id:resumed-without-cause-goes-anew
  Scenario: A resumed session whose host ends without a cause from its provider goes on in a new session without a card
    Given task "t1" with session "s1", its folder and its transcript on disk
    When the host that resumes "s1" ends before its session opens with the exit status 1 and no reason from Claude
    Then the lifecycle records the fact "resumed_session_ended_without_cause" with the exit status 1 for "s1"
    And the next host starts a session other than "s1" with the handover as its first input
    And the task reads "Sesión nueva: la anterior terminó sin que Claude diera una causa (código de salida 1)" in Spanish and "New session: the earlier one ended without Claude giving a cause (exit status 1)" in English
    And no host resumes "s1" again and the user has no new card

  @id:delivered-resting-task
  Scenario: A delivered task resting with its host closed whose session ends without a cause goes on anew when the user writes to it
    Given task "t1" that delivered pull request #7 and rests with its host closed
    And a host that resumes its session ends before the session opens with the exit status 1 and no reason from Claude
    When the user tells "t1" "Rename the column to Amount"
    Then after that one host a new session starts in the task's folder
    And its first input holds the handover, pull request #7 and the text "Rename the column to Amount"
    And the user has no card about "t1"

  @id:new-session-without-cause-card
  Scenario: A new session whose host ends without a cause from its provider gets a card with its exit status and another way out
    Given task "t1" titled "Publicar la versión" on the Claude account "Work", with the Claude account "Personal" also signed in
    And Alondra started a new session for "t1" in place of one that could not open
    When the first host of that new session ends before the session opens with the exit status 1 and no reason from Claude
    Then exactly one card about "t1" is open for the user
    And in Spanish its title is "«Publicar la versión» se paró: su sesión nueva terminó sin que Claude diera una causa"
    And in English its title is "“Publicar la versión” stopped: its new session ended without Claude giving a cause"
    And its detail in Spanish says "El proceso de Claude terminó con el código de salida 1 en la cuenta «Work»."
    And its options are "Pasar a «Personal»" and "Cancelar la tarea" in Spanish, "Move to “Personal”" and "Cancel the task" in English
    And no option is "Reintentar" or "Try again"
    And no second host of that new session starts

  @id:new-session-signal-card
  Scenario: A new session whose host is ended by a signal names the signal
    Given task "t1" on the Claude account "Work" whose new session's first host ends before the session opens with the signal 9 and no reason from Claude
    Then its card's detail in Spanish says "El proceso de Claude terminó por la señal 9 en la cuenta «Work»."

  @id:card-move-option-moves
  Scenario: Choosing the other account on that card moves the task there
    Given the card of task "t1" whose new session ended without a cause, offering "Move to “Personal”"
    When the user answers "Move to “Personal”"
    Then the card closes and "t1" is moved to the Claude account "Personal"
    And a host starts for "t1" on "Personal" in a new session with the handover

  @id:card-without-other-account
  Scenario: With no other signed-in account of its provider the card offers only to cancel
    Given task "t1" on the Claude account "Work", the only signed-in Claude account
    When the first host of a new session of "t1" ends before the session opens with no reason from Claude
    Then its card offers only "Cancelar la tarea"
    And its detail in Spanish ends with "Inicia sesión en otra cuenta de Claude para poder pasarla a ella."

  @id:alondra-ends-are-no-failure
  Scenario Outline: A host Alondra ends itself leads to no new session and no card
    Given task "t1" with session "s1", its folder and its transcript on disk
    When <end> before the session of its host opens
    Then the next host resumes "s1"
    And the task records no new session and the user has no new card

    Examples:
      | end                                    |
      | the daemon restarts                    |
      | Alondra pauses "t1" for memory         |
      | Alondra stops the host of "t1"         |

  @id:new-session-cancelled-card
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

  @id:new-session-cancelled-without-other-account
  Scenario: With no other signed-in account of its provider that card offers only to cancel
    Given task "t1" on the Claude account "Work", the only signed-in Claude account
    And its session "s1" cannot open, so Alondra asks for a new session with the handover
    When that change is cancelled before any host starts
    Then its card offers only "Cancelar la tarea"
    And its detail in Spanish ends with "Inicia sesión en otra cuenta de Claude para poder pasarla a ella."

  @id:new-session-cancelled-later-launch
  Scenario: A later launch after that card still asks for a new session and never resumes the one that cannot open
    Given the card of task "t1" whose new session was cancelled before any host started
    When the user answers "Move to “Personal”"
    Then the card closes and a host starts for "t1" on "Personal" in a new session with the handover
    And no host resumes "s1"

  @id:folder-cannot-be-recreated-card
  Scenario: A folder git cannot recreate gets a card that says so and offers to cancel
    Given task "t1" titled "Publicar la versión" whose folder was deleted
    And git refuses to add the worktree with "fatal: not a git repository"
    When a host would launch for "t1"
    Then no host launches for "t1"
    And its card's title in Spanish is "«Publicar la versión» se paró: su carpeta de trabajo se borró y no se pudo recrear"
    And in English "“Publicar la versión” stopped: its work folder was deleted and could not be recreated"
    And its detail holds "fatal: not a git repository"
    And its only option is "Cancelar la tarea"

  @id:full-disk-waits
  Scenario: A folder that cannot be recreated because the disk is full waits for the disk without a card
    Given task "t1" whose folder was deleted and whose disk is full
    When a host would launch for "t1"
    Then "t1" waits for room on that disk and the user has no card about it
    And when the disk has room the folder is recreated and a new session starts
