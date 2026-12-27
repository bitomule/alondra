@spec:sdd-record.implementer-trial
@decision:implementer-trial-alternates-configured-models
Feature: The trial that alternates configured models as implementer
  The user can configure a trial of implementers in Alondra's options: two or more arms, each a
  provider, a model and a reasoning effort, in order, and how many tasks the trial takes. While it
  has room, every task in stages whose plan was approved with light or full specs takes the next
  arm in turn when it passes to its implementer, so the records compare those models on work with
  approved specs. Alondra keeps in its domain how many tasks the trial has taken. Each task in the
  trial keeps its arm's model and effort every time it returns to its implementer, and its record
  names the arm's model in "trial_arm". A task the due arm cannot run, because no account offers
  that model at that effort, the task runs on another provider or the user chose its implementer's
  model by hand, goes on with its usual model, stays out of the trial and does not use up a turn:
  the next task gets the arm that was due. Tasks without stages, with no specs or with level none
  never enter a trial. Nothing about any model is built in: the arms are only what the options say.

  Background:
    Given the options configure an implementer trial of 40 tasks with the arms "claude" "model-a" at effort "high" and "claude" "model-b" at effort "high", in that order
    And the user's implementation profile for "claude" names "model-c"

  @id:alternates @unit
  Scenario: Tasks with approved specs take the arms in turn, in their order
    Given the trial has taken no task yet
    When four tasks in stages with plans approved at level light or full pass to their implementer, one after another
    Then their implementers run on "model-a", "model-b", "model-a" and "model-b", each at reasoning effort "high"
    And their records have "trial_arm" "model-a", "model-b", "model-a" and "model-b"
    And the trial has taken 4 tasks

  @id:only-light-and-full @unit
  Scenario Outline: Only tasks in stages with light or full specs enter the trial
    Given the trial has taken 3 tasks
    When a task <kind> passes to its implementer or starts
    Then it runs on "model-c"
    And its record has "trial_arm" null
    And the trial has still taken 3 tasks

    Examples:
      | kind                                           |
      | in stages with its plan approved at level none |
      | in stages with no approved specs               |
      | without stages, with full specs                |

  @id:stops-at-its-size @unit
  Scenario: The trial ends once it has taken its number of tasks
    Given the trial has taken 40 tasks
    When a task in stages with full specs passes to its implementer
    Then its implementer runs on "model-c"
    And its record has "trial_arm" null
    And the trial has still taken 40 tasks

  @id:out-of-trial-keeps-turn @unit
  Scenario Outline: A task the due arm cannot run goes on with its usual model and keeps the turn
    Given the trial has taken 2 tasks, so the next one is due "model-a"
    When a task in stages with full specs passes to its implementer, <why>
    Then its implementer runs as it would without the trial
    And its record has "trial_arm" null
    And the trial has still taken 2 tasks
    And the next task in stages with full specs that passes to its implementer runs on "model-a" at effort "high"

    Examples:
      | why                                                        |
      | and no connected account offers "model-a" at effort "high" |
      | and the task runs on "codex"                               |
      | and the user chose the model of its implementer by hand    |

  @id:returns-keep-the-model @unit
  Scenario: A task sent back to its implementer keeps the model of its arm
    Given a task in the trial on the arm "model-a", whose implementer ran on "model-a" at effort "high"
    And the trial has taken 5 tasks
    When its validation sends the work back and the task passes to its implementer again
    Then the new implementer runs on "model-a" at effort "high"
    And the trial has still taken 5 tasks
    And its record has "trial_arm" "model-a"

  @id:kept-across-restarts @unit
  Scenario: The count of the trial survives a restart
    Given the trial has taken 7 tasks
    When Alondra restarts
    And a task in stages with light specs passes to its implementer
    Then its implementer runs on "model-b" at effort "high"
    And the trial has taken 8 tasks

  @id:two-at-once @unit
  Scenario: Two tasks passing to their implementers at the same time get different arms
    Given the trial has taken 10 tasks
    When two tasks in stages with full specs pass to their implementers at the same time, both picked while the trial had taken 10
    Then the first one recorded is on the arm "model-a"
    And the second one is refused as stale, picked again, and runs on "model-b"
    And the trial has taken 12 tasks

  @id:options-change @unit
  Scenario Outline: Changing the trial in the options
    Given the trial has taken 6 tasks
    When the options <change>
    Then the trial has taken <taken> tasks
    And the next task in stages with full specs that passes to its implementer runs on <next>

    Examples:
      | change                                                         | taken | next                    |
      | raise its number of tasks to 60, with the same arms            | 6     | "model-a" at "high"     |
      | replace "model-b" with "model-d" at effort "high"              | 0     | "model-a" at "high"     |
      | no longer configure a trial                                    | 6     | "model-c"               |

  @id:invalid-trial @unit
  Scenario Outline: An options file with an invalid trial is refused and the trial in force stays
    Given the trial has taken 6 tasks
    When the options are changed to a trial <wrong>
    Then reading the options fails with "<message>"
    And the trial in force is still the one of 40 tasks that has taken 6

    Examples:
      | wrong                                  | message                                                      |
      | with a single arm                      | An implementer trial has at least two arms                   |
      | whose two arms name the same model     | Each arm of the implementer trial names a different model    |
      | of 0 tasks                             | An implementer trial takes at least one task                 |
      | whose arm has no reasoning effort      | Each arm of the implementer trial names its reasoning effort |

  @id:no-trial @unit
  Scenario: Without a trial in the options implementers run as before
    Given the options configure no implementer trial
    When a task in stages with full specs passes to its implementer
    Then its implementer runs on "model-c"
    And its record has "trial_arm" null
