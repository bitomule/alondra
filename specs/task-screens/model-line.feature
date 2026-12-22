@spec:task-screens.model-line
@decision:task-screens-name-things-by-title
Feature: One line says the model a task uses
  The detail of a task has one line about its model, in its options: the model in use by its
  name, and the effort in the reader's language. It does not say who chose the model, the model
  that was asked for, a change still pending or the router's reason, and it never shows the raw id
  of the model. The one exception is a task that runs on another account because the provider it
  asked for could not take it, whichever provider that is: it also has a reason line with the
  state of that provider's accounts and the account it runs on.

  @id:one-line @unit
  Scenario: The detail has one model line with the model in use and its effort
    Given a task launched with Sonnet, chosen by the orchestrator
    And its node runs "claude-opus-5-5" at high effort
    When its detail is shown in Spanish
    Then its options have exactly one fact labelled "Modelo", with the value "Opus · alto"
    And none of its facts is labelled "Modelo efectivo", "Modelo solicitado", "Modelo pendiente" or "Motivo"

  @id:english @unit
  Scenario: The model line in English
    Given a task whose node runs "claude-opus-5-5" at high effort
    When its detail is shown in English
    Then its options have exactly one fact labelled "Model", with the value "Opus · high"

  @id:before-it-runs @unit
  Scenario: A task that has not run yet shows the model it was launched with
    Given a task launched with Sonnet that has no node yet and no effort known
    When its detail is shown in Spanish
    Then its options have exactly one fact labelled "Modelo", with the value "Sonnet"

  @id:requested-provider-could-not-take-it @unit
  Scenario Outline: A task whose requested provider could not take it keeps its reason beside the model line
    Given a task asked for <provider> that runs on "<account>" because <provider> could not take it
    And the <provider> accounts are <state>
    And its node runs "<model id>" at high effort
    When its detail is shown in Spanish
    Then its options have exactly one fact labelled "Modelo", with the value "<model> · alto"
    And exactly one fact labelled "Motivo", with the value "<spanish>: va en <account>"
    And none of its facts is labelled "Modelo efectivo", "Modelo solicitado" or "Modelo pendiente"
    And in English the facts are "Model" with "<model> · high" and "Reason" with "<english>: running on <account>"

    Examples:
      | provider | account  | state                            | model id        | model | spanish                          | english                        |
      | Codex    | Claude 2 | all disabled                     | claude-opus-5-5 | Opus  | Codex desactivado                | Codex is disabled              |
      | Claude   | Codex 1  | at their limit, back in 2 days   | gpt-5.5-codex   | GPT-5.5 Codex | Claude sin margen, vuelve en 2 d | Claude has no room, back in 2 d |

  @id:no-reason-for-other-changes @unit
  Scenario: A model changed for any other reason shows no reason line
    Given a task asked for Sonnet that the router moved to Opus with the reason "needs a stronger model"
    And its node runs "claude-opus-5-5" at high effort
    When its detail is shown in Spanish
    Then its options have exactly one fact labelled "Modelo", with the value "Opus · alto"
    And none of its facts is labelled "Motivo" or "Modelo solicitado"
