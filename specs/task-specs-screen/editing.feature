@spec:task-specs-screen.editing
@decision:spec-cards-open-on-their-summary
Feature: While its plan waits, the specs are edited from their map
  While a task's plan waits for approval, each node of the map that can change carries the actions
  it allows, each with its key: e edits it with the forms the editor already had, a adds inside
  it, x takes it out of the plan after asking, and N changes the level. The daemon decides what
  each node allows; the clients only show it. There is no separate list of what to edit, and once
  the plan is approved no node allows anything.

  @id:edit-selected @unit
  Scenario Outline: The action Edit opens the form of the node, or of one of its parts
    Given a plan that waits for approval with proposed specs
    When the node of <node> is built for a client that announces "spec_map"
    Then it holds the action "Edit" in English and «Editar» in Spanish with the key "e", which <opens>

    Examples:
      | node                                   | opens                                                                                |
      | the spec "billing.partial"             | offers "The spec" and "Diagram “Refund flow”", each opening its form                |
      | the scenario "billing.partial/part"    | offers "The scenario" and "Mockup “Refund sheet”", each opening its form            |
      | the scenario "billing.partial/at-once" | opens the form of that scenario: its title, its steps and whether it is judged       |
      | the decision "refund-what-is-left"     | opens the form of that decision: its title, its four sections and what it supersedes |

  @id:add-inside @unit
  Scenario Outline: The action Add adds inside the node
    Given a plan that waits for approval with proposed specs
    When the node <node> is built for a client that announces "spec_map"
    Then it holds the action "Add" in English and «Añadir» in Spanish with the key "a", offering <choices>

    Examples:
      | node                          | choices                                  |
      | of the component "billing"    | "A spec"                                 |
      | of the spec "billing.partial" | "A scenario", "A diagram" and "A mockup" |
      | of a scenario                 | "A diagram" and "A mockup"               |
      | "Decisions"                   | "A decision"                             |
      | "Components"                  | "A spec in a new component"              |

  @id:take-out @unit
  Scenario: Taking a node out of the plan asks first
    Given a plan that waits, whose spec "billing.partial" has the scenarios "part", "more-than-left" and "at-once"
    When the node "billing.partial/at-once" is built
    Then it holds the action "Take out of the plan" in English and «Quitar del plan» in Spanish with the key "x", which asks "Take “Two refunds at the same time” out of the plan?" before it acts

  @id:take-out-2 @unit
  Scenario: Taking a node out of the plan asks first (2)
    Given a plan that waits, whose spec "billing.partial" has the scenarios "part", "more-than-left" and "at-once"
    And the node "billing.partial/at-once" is built
    And it holds the action "Take out of the plan" in English and «Quitar del plan» in Spanish with the key "x", which asks "Take “Two refunds at the same time” out of the plan?" before it acts
    When the user confirms it
    Then the proposal no longer holds that scenario and the map shows "Partial refunds" with 2 scenarios

  @id:change-level @unit
  Scenario: The level changes from the summary
    Given a plan that waits with the level "light"
    When the node "Summary" is built
    Then it holds the action "Change the level" in English and «Cambiar el nivel» in Spanish with the key "N", offering "None", "Light" and "Full", with "Light" marked as the current one

  @id:no-separate-list @unit
  Scenario: There is no separate list of what to edit
    Given a plan that waits with proposed specs
    When the view "task_specs:<task>" is built for a client that announces "spec_map"
    Then it holds no section "Choose what to edit" in English or «Elegir qué editar» in Spanish, and no other list of the files to edit
