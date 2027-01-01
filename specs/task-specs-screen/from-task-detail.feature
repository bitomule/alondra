@spec:task-specs-screen.from-task-detail
Feature: A task's specs open from its detail
  The detail of a task that has specs always has one button to them, in every client. In a project
  the previous engine reads, the button edits the proposed specs while the task's plan waits for
  approval, and once the plan is approved it shows the approved specs, read only. In a Probata
  project the button always says that it shows the specs, and what can be edited there is in
  "task-specs-screen.edits-on-the-map". The specs are shown as rules a person reads: each spec with
  its scenarios, never its raw syntax, and in the previous engine with its explanation. The
  task keeps that button after it is completed or cancelled, and the screen says when a change to
  those specs waits for the user.

  @id:one-button-per-state @bazel
  Scenario Outline: The detail of a task has one button to its specs, named by what it allows
    Given a task whose specs are <state>
    When the detail of that task is built
    Then its section "Specs" holds <button>

    Examples:
      | state                                                    | button                                                                                                                                           |
      | proposed with a plan that waits for approval, in a project the previous engine reads | exactly one button, "Edit the specs" in English and «Editar las specs» in Spanish, with the key "e", linking to the view "task_specs:<task>" |
      | proposed with a plan that waits for approval, in a Probata project | exactly one button, "See the specs" in English and «Ver las specs» in Spanish, with the key "e", linking to the view "task_specs:<task>" |
      | approved with the plan, in a project of either engine | exactly one button, "See the specs" in English and «Ver las specs» in Spanish, with the key "e", linking to the view "task_specs:<task>"      |
      | neither proposed nor approved, in a project with specs   | no button, and the view "task_specs:<task>" answers "not found"                                                                                  |

  @id:approved-specs-read-only @bazel
  Scenario: After approval the screen shows the approved specs as rules, read only
    Given a task "Partial refunds" of a project the previous engine reads, whose approved specs add "specs/billing/partial.feature" with 2 scenarios and change "specs/billing/refund.feature"
    When the view "task_specs:<task>" is built for a client that announces "spec_map"
    Then its title is "Specs of “Partial refunds”" in English and «Specs de «Partial refunds»» in Spanish
    And its map holds the spec of "specs/billing/partial.feature" marked "new" with its explanation and its 2 scenarios, and the spec of "specs/billing/refund.feature" marked "changed"
    And no node of the map holds the action "Edit", "Add", "Take out of the plan" or "Change the level"

  @id:finished-task-keeps-its-specs @bazel
  Scenario Outline: A finished task keeps its specs visible without its worktree
    Given a task with approved specs that is <state> and whose worktree no longer exists
    When the detail of that task and the view "task_specs:{task}" are built
    Then the detail holds the button "See the specs" and the view holds the same map as before the task ended, its components included

    Examples:
      | state     |
      | completed |
      | cancelled |

  @id:pending-change-notice @bazel
  Scenario: A change to the approved specs that waits for the user is named above them
    Given a task with approved specs and a change to them that waits for the user on its card
    When the view "task_specs:<task>" is built
    Then its first section holds the notice "A change to these specs waits for you" in English and «Un cambio de estas specs te espera» in Spanish, linking to that card
    And the approved specs follow it unchanged

  @id:every-client-shows-it @capture
  Scenario: The terminal, the iPhone and the Mac open the specs from the task's detail
    Evidence: docs/captures/task-specs-from-detail/*.png
    Criteria: the detail shows that button and the screen shows each spec as its title, explanation and scenarios with their steps
    Criteria: no capture shows a feature tag, an "@id:" tag or a "Feature:" or "Scenario:" keyword
    Given a task with approved specs in the terminal, the iPhone app and the Mac app, in English and in Spanish, and on the iPhone and the Mac in light and dark
    When its detail is opened and the button "See the specs" is pressed
    Then the detail shows that button and the screen shows each spec as its title, explanation and scenarios with their steps
    And no capture shows a feature tag, an "@id:" tag or a "Feature:" or "Scenario:" keyword
