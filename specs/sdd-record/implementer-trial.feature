@spec:sdd-record.implementer-trial
@decision:implementer-trial-alternates-sonnet-and-opus
Feature: The trial of Sonnet against Opus as implementer
  To learn whether Sonnet implements approved specs as well as Opus at less cost, the next 40 tasks
  whose plan is approved with specs at level light or full alternate the model of their implementer:
  Sonnet, then Opus, 20 each. The task's record says which arm it was in. The trial never overrides
  a model the user chose for the task, and it ends by itself after 40 tasks.

  @id:alternates
  Scenario: Consecutive approvals alternate the implementer's model
    Given the trial has assigned no task
    When 3 tasks have their plans approved with full specs, one after another
    Then their implementers run on sonnet, opus and sonnet
    And their records have "trial_arm" "sonnet", "opus" and "sonnet"

  @id:restart-keeps-count
  Scenario: The count survives a restart
    Given the trial has assigned 7 tasks, the last one to sonnet
    When Alondra restarts and the next plan with light specs is approved
    Then that task's implementer runs on opus

  @id:relaunch-keeps-arm
  Scenario: A task keeps its arm for every implementer it runs
    Given a task in the trial on arm opus
    When its implementer is launched again after a validation round fails
    Then the new implementer runs on opus
    And the trial count does not move

  @id:not-in-trial
  Scenario Outline: Some tasks stay out of the trial and use no place in it
    Given the trial has assigned 5 tasks
    When a plan is approved <for>
    Then its implementer runs on the model Alondra would choose without the trial
    And its record has "trial_arm" null
    And the trial has still assigned 5 tasks

    Examples:
      | for                                                  |
      | with specs at level none                             |
      | for a task whose model the user chose                |
      | for a task whose account does not offer the arm's model |

  @id:ends-after-forty
  Scenario: The trial ends after 40 tasks
    Given the trial has assigned 40 tasks
    When another plan with full specs is approved
    Then its implementer runs on the model Alondra would choose without the trial
    And its record has "trial_arm" null

  @id:effort-held
  Scenario: Both arms run at the same reasoning effort
    When a task in the trial is assigned either arm
    Then its implementer runs at the effort the implementer role uses for Sonnet
