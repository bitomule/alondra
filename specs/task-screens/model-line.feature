@spec:task-screens.model-line
@decision:task-screens-name-things-by-title
Feature: One line says the model a task uses
  The detail of a task has one line about its model, in its options: the model in use by its
  name, and the effort in the reader's language. It does not say who chose the model, the model
  that was asked for, a change still pending or the router's reason, and it never shows the raw id
  of the model.

  @id:one-line
  Scenario: The detail has one model line with the model in use and its effort
    Given a task launched with Sonnet, chosen by the orchestrator
    And its node runs "claude-opus-5-5" at high effort
    When its detail is shown in Spanish
    Then its options have exactly one fact labelled "Modelo", with the value "Opus · alto"
    And none of its facts is labelled "Modelo efectivo", "Modelo solicitado", "Modelo pendiente" or "Motivo"

  @id:english
  Scenario: The model line in English
    Given a task whose node runs "claude-opus-5-5" at high effort
    When its detail is shown in English
    Then its options have exactly one fact labelled "Model", with the value "Opus · high"

  @id:before-it-runs
  Scenario: A task that has not run yet shows the model it was launched with
    Given a task launched with Sonnet that has no node yet and no effort known
    When its detail is shown in Spanish
    Then its options have exactly one fact labelled "Modelo", with the value "Sonnet"
