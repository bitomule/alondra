@spec:task-screens.model-line
@decision:task-screens-name-things-by-title
Feature: One line says the model a task uses
  The detail of a task has one line about its model, in its options: the model in use by its
  name, and the effort in the reader's language. It does not say who chose the model, the model
  that was asked for, a change still pending or the router's reason, and it never shows the raw id
  of the model. The one exception is a task that runs elsewhere because no Codex account could
  take it: it also has the reason line that account-usage.unavailable-provider asks for.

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

  @id:codex-could-not-take-it
  Scenario: A task that could not use Codex keeps its reason beside the model line
    Given a task asked for Codex that runs on "Claude 2" because every Codex account is disabled
    And its node runs "claude-opus-5-5" at high effort
    When its detail is shown in Spanish
    Then its options have exactly one fact labelled "Modelo", with the value "Opus · alto"
    And exactly one fact labelled "Motivo", with the value "Codex desactivada: va en Claude 2"
    And none of its facts is labelled "Modelo efectivo", "Modelo solicitado" or "Modelo pendiente"
    And in English the facts are "Model" with "Opus · high" and "Reason" with "Codex is disabled: running on Claude 2"

  @id:no-reason-for-other-changes
  Scenario: A model changed for any other reason shows no reason line
    Given a task asked for Sonnet that the router moved to Opus with the reason "needs a stronger model"
    And its node runs "claude-opus-5-5" at high effort
    When its detail is shown in Spanish
    Then its options have exactly one fact labelled "Modelo", with the value "Opus · alto"
    And none of its facts is labelled "Motivo" or "Modelo solicitado"
