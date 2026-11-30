@spec:task-specs-screen.from-task-detail
Feature: A task's specs open from its detail
  The detail of a task that has specs always has one button to them, in every client. While
  the task's plan waits for approval the button edits the proposed specs; once the plan is
  approved it shows the approved specs, read only, as rules a person reads: each spec as its
  explanation and its scenarios, never its raw syntax. The task keeps that button after it is
  completed or cancelled, and the screen says when a change to those specs waits for the user.

  @id:one-button-per-state
  Scenario Outline: The detail of a task has one button to its specs, named by what it allows
    Given a task whose specs are <state>
    When the detail of that task is built
    Then its section "Specs" holds <button>

    Examples:
      | state                                                    | button                                                                                                                                           |
      | proposed with a plan that waits for approval             | exactly one button, "Edit the specs" in English and «Editar las specs» in Spanish, with the key "e", linking to the view "task_specs:<task>" |
      | approved with the plan                                   | exactly one button, "See the specs" in English and «Ver las specs» in Spanish, with the key "e", linking to the view "task_specs:<task>"      |
      | neither proposed nor approved, in a project with specs   | no button, and the view "task_specs:<task>" answers "not found"                                                                                  |

  @id:approved-specs-read-only
  Scenario: After approval the screen shows the approved specs as rules, read only
    Given a task "Partial refunds" whose approved specs add "specs/billing/partial.feature" with 2 scenarios and change "specs/billing/refund.feature"
    When the view "task_specs:<task>" is built
    Then its title is "Specs of “Partial refunds”" in English and «Specs de «Partial refunds»» in Spanish
    And its section "Specs" holds one spec sheet per approved spec, with its explanation and its 2 scenarios, marked "new" for "specs/billing/partial.feature" and "changed" for "specs/billing/refund.feature"
    And the screen offers no link to edit a spec, scenario, decision or part, no "Take out of the plan" menu and no "Change the level" menu

  @id:finished-task-keeps-its-specs
  Scenario Outline: A finished task keeps its specs visible without its worktree
    Given a task with approved specs that is <state> and whose worktree no longer exists
    When the detail of that task and the view "task_specs:<task>" are built
    Then the detail holds the button "See the specs" and the view holds the same spec sheets as before the task ended

    Examples:
      | state     |
      | completed |
      | cancelled |

  @id:pending-change-notice
  Scenario: A change to the approved specs that waits for the user is named above them
    Given a task with approved specs and a change to them that waits for the user on its card
    When the view "task_specs:<task>" is built
    Then its first section holds the notice "A change to these specs waits for you" in English and «Un cambio de estas specs te espera» in Spanish, linking to that card
    And the approved spec sheets follow it unchanged

  @id:every-client-shows-it @judged:capture @evidence:docs/captures/task-specs-from-detail/*.png
  Scenario: The terminal, the iPhone and the Mac open the specs from the task's detail
    Given a task with approved specs in the terminal, the iPhone app and the Mac app, in English and in Spanish, and on the iPhone and the Mac in light and dark
    When its detail is opened and the button "See the specs" is pressed
    Then the detail shows that button and the screen shows each spec as its title, explanation and scenarios with their steps
    And no capture shows a feature tag, an "@id:" tag or a "Feature:" or "Scenario:" keyword
