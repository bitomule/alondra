@spec:specs-without-stages.specs-without-stages
@decision:one-agent-may-validate-its-own-specs
Feature: A task without stages proposes and validates its own specs
  In a project whose alondra.toml turns specs on, a task without stages may change specs.
  Its own agent proposes them, the user approves them on the card of that agent's plan, and
  the same agent validates its work against them before it delivers. It is the cheaper way
  for simpler work: the user's approval is what gives specs their weight, so they always
  reach the user before the work is delivered.

  @id:told-at-start @unit
  Scenario: The agent is told the rule when it starts
    Given a project whose "alondra.toml" turns specs on
    And a task without stages
    When its first agent starts
    Then the agent's first input holds the section "## Specs in this project"
    And that section names "propose_specs", "ready_for_validation" and "record_validation"

  @id:nothing-added-without-specs @unit
  Scenario: A project without specs adds nothing
    Given a project whose "alondra.toml" leaves specs off
    And a task without stages
    When its first agent starts
    Then the agent's first input equals its mission

  @id:proposes-without-stages @unit
  Scenario: The agent of a task without stages proposes specs
    Given a task without stages in a project with specs
    When its agent calls "propose_specs" with level "light" and the feature file "specs/billing/refunds.feature"
    Then the task holds that proposal at level "light"
    And the card of the next plan the agent presents shows "specs/billing/refunds.feature" under "Specs"

  @id:refusal-names-the-way-out @unit
  Scenario: The refusal of a task without stages says how to go on
    Given a task without stages whose branch changed "specs/billing/refunds.feature" without the user's approval
    When its agent presents its final result
    Then the result is refused with "specs_differ"
    And the refusal tells the agent to propose the file with "propose_specs" and present a plan

  @id:proposes-what-it-wrote @unit
  Scenario: Specs already written are approved in the same task
    Given a task without stages whose delivery was refused with "specs_differ" for "specs/billing/refunds.feature"
    When its agent proposes that file as the worktree holds it and presents a plan
    And the user approves the plan
    Then the task's approved specs hold "specs/billing/refunds.feature" as proposed
    And the task has the same agent and no task was created for it

  @id:same-agent-goes-on @unit
  Scenario: Approving the plan keeps the same agent
    Given a task without stages whose plan carries proposed specs
    When the user approves the plan
    Then the task's approved specs are exactly the proposed files
    And the agent that presented the plan is told to commit them once Alondra writes them
    And the task records one execution

  @id:validates-itself @unit
  Scenario: The same agent validates its own work
    Given a task without stages with approved specs whose commit the engine lists as not validated
    When its agent calls "ready_for_validation"
    Then a validation round opens on that commit with that agent as its validator
    And "record_validation" from that agent is recorded in the round

  @id:unmet-comes-back-to-itself @unit
  Scenario: Work it finds unmet comes back to the same agent
    Given a task without stages whose agent validates its own round
    When it records "billing.refunds/full" as "unmet" and calls "end_validation"
    Then the round ends unmet
    And the same agent is told to fix "billing.refunds/full" and call "ready_for_validation" again
    And the task records one execution

  @id:delivery-waits-for-validation @unit
  Scenario: Delivery waits for the validation
    Given a task without stages with approved specs
    And the engine lists "billing.refunds/full" as not validated on the delivered commit
    When its agent presents its final result
    Then the result is refused with "validation_required"
    And the refusal tells the agent to call "ready_for_validation" and validate the work itself

  @id:delivery-says-same-agent @unit
  Scenario: The delivery of a task without stages says who validated it
    Given a task without stages whose final delivery passed its validation
    When its delivery card is shown in English and in Spanish
    Then its section "Specs" says "Validated by the same agent that did the work"
    And in Spanish it says "Validado por el mismo agente que hizo el trabajo"

  @id:delivery-says-separate-agent @unit
  Scenario: The delivery of a task in stages says a separate agent validated it
    Given a task in stages whose validator's delivery passed its validation
    When its delivery card is shown in English and in Spanish
    Then its section "Specs" says "Validated by a separate agent"
    And in Spanish it says "Validado por otro agente"

  @id:no-specs-delivered-as-before @unit
  Scenario: A task without stages that changes no spec is delivered as before when its commit is clean
    Given a task without stages in a project with specs whose branch changes no spec, boundary or decision
    And the task has no approved specs
    And the engine lists nothing as not validated on the delivered commit
    When its agent presents its final result
    Then the result is presented with no validation round

  @id:unvalidated-legacy-refused @unit
  Scenario: A task without approved specs is not delivered while the engine lists scenarios as not validated
    Given a task without stages in a project with specs whose branch changes no spec, boundary or decision
    And the task has no approved specs
    And the engine lists "legacy/owned-file" as not validated on the commit of its pull request
    When its agent presents its final result
    Then the result is refused with "validation_required"
    And the refusal names "legacy/owned-file" and tells the agent to call "ready_for_validation" and validate it itself
    And the task has no final presentation

  @id:validates-without-approved-specs @unit
  Scenario: A task without approved specs validates what the engine lists
    Given a task without stages in a project with specs whose delivery was refused with "validation_required"
    And the task has no approved specs
    When its agent calls "ready_for_validation"
    Then a validation round opens on that commit with that agent as its validator

  @id:validates-before-its-first-delivery @unit
  Scenario: A task without approved specs validates what its change left stale before it first delivers
    Given a task without stages in a project with specs whose branch changes no spec, boundary or decision
    And the task has no approved specs and has presented no result yet
    And its commit changes a file that validated judgments and tests read, so the engine lists them as not validated
    When its agent calls "ready_for_validation"
    Then a validation round opens on that commit with that agent as its validator
    And "record_validation" from that agent is recorded in the round
    And once the ledger is committed and pushed its final result is presented

  @id:nothing-listed-delivers @unit
  Scenario: A commit that lists nothing opens no round
    Given a task without stages in a project with specs and no approved specs
    And the engine lists nothing as not validated on its commit
    When its agent calls "ready_for_validation"
    Then it is refused with "nothing_to_validate"
    And the refusal tells the agent to deliver with "present_result"
    And the task has no validation round

  @id:record-before-round-names-the-way-in @unit
  Scenario: Recording before a round tells the agent to open its own
    Given a task without stages in a project with specs that has no round of validation
    When its agent calls "record_validation"
    Then it is refused with "no_validation"
    And the refusal tells the agent to call "ready_for_validation" first, which opens a round the agent of a task without stages validates itself

  @id:staged-only-implementer @unit
  Scenario: In a task in stages only the implementer asks for validation
    Given a task in stages whose author is at work
    When the author calls "ready_for_validation" on a commit the engine lists as not validated
    Then it is refused with "role_forbids_tool"
    And the refusal says the author plans the task and a new agent implements it
    And the task has no validation round

  @id:project-without-specs-unchanged @unit
  Scenario: A project without specs delivers as before
    Given a task without stages in a project whose "alondra.toml" leaves specs off
    When its agent presents its final result with a pull request
    Then the result is presented with no validation round
    And no reading of the commit lists anything as not validated

  @id:change-drafted-by-itself @unit
  Scenario: A change to approved specs is drafted by the same agent
    Given a task without stages with approved specs
    When its agent calls "request_spec_change" with a reason
    Then the same agent is told to draft the change with "propose_amendment"
    And once drafted the user decides it on the change's card
    And the task records one execution

  @id:old-tasks-still-read @unit
  Scenario: Tasks stored before this change still read
    Given a task without stages stored by version 0.3.72 with no proposed specs
    When Alondra reads it
    Then it reads as a task without stages, with no proposal and no validation round
