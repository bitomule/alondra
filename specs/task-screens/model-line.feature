@spec:task-screens.model-line
@decision:task-screens-name-things-by-title
Feature: One line says the provider and model a task uses
  The detail of a task has one line about its model, in its options: the provider the task works
  on (Claude, Codex...), the model in use by its name and exact version, and the effort in the
  reader's language. The version comes from the id the provider reports once the node runs, so two
  tasks on two versions of a model never read the same. Before it runs only the name it was
  launched with is known. The provider and the model always belong together: a task moved to
  another provider never shows the model it ran on the previous one. Claude's own recommended
  model, which Claude names "default", reads as the recommended model, and an automatic effort
  says it is the effort. The line does not say who chose the model, the model that was asked for,
  a change still pending or the router's reason, and it never shows the raw id of the model. The
  one exception is a task that runs on another account because the provider it asked for could not
  take it, whichever provider that is: it also has a reason line with the state of that
  provider's accounts and the account it runs on. A task that goes in stages also lists its
  executions, each with the exact version it ran on.

  @id:one-line @unit
  Scenario: The detail has one model line with the provider, the model in use, its version and its effort
    Given a task launched with Sonnet, chosen by the orchestrator
    And its node on Claude runs "claude-opus-5-5" at high effort
    When its detail is shown in Spanish
    Then its options have exactly one fact labelled "Modelo", with the value "Claude · Opus 5.5 · alto"
    And none of its facts is labelled "Modelo efectivo", "Modelo solicitado", "Modelo pendiente" or "Motivo"

  @id:english @unit
  Scenario: The model line in English
    Given a task whose node on Claude runs "claude-opus-5-5" at high effort
    When its detail is shown in English
    Then its options have exactly one fact labelled "Model", with the value "Claude · Opus 5.5 · high"

  @id:before-it-runs @unit
  Scenario: A task that has not run yet shows the provider and the model it was launched with
    Given a Claude task launched with Sonnet that has no node yet and no effort known
    When its detail is shown in Spanish
    Then its options have exactly one fact labelled "Modelo", with the value "Claude · Sonnet"

  @id:recommended-model @unit
  Scenario: Claude's recommended model and an automatic effort read in words
    Given a Claude task whose node reports the model "default" at automatic effort
    When its detail is shown in Spanish
    Then its options have exactly one fact labelled "Modelo", with the value "Claude · modelo recomendado · esfuerzo automático"
    And in English the value of "Model" is "Claude · recommended model · automatic effort"

  @id:moved-to-another-provider @unit
  Scenario: A task moved from Codex to Claude never shows the Codex model
    Given a task that ran "gpt-5.5-codex" on Codex and was moved to Claude
    And its node on Claude has not started yet and no Claude model or effort is known
    When its detail is shown in Spanish
    Then its options have exactly one fact labelled "Modelo", with the value "Claude"
    And no fact of its options contains "GPT"

  @id:exact-version @unit
  Scenario Outline: The version is the one the node reports
    Given a task launched with "<launched>" whose node on Claude reports the model "<model id>" at high effort
    When its detail is shown in Spanish
    Then its options have exactly one fact labelled "Modelo", with the value "<value>"

    Examples:
      | launched | model id                  | value                      |
      | opus     | claude-opus-5-5           | Claude · Opus 5.5 · alto   |
      | opus     | claude-opus-5-6           | Claude · Opus 5.6 · alto   |
      | sonnet   | claude-sonnet-5-6[1m]     | Claude · Sonnet 5.6 · alto |
      | haiku    | claude-haiku-4-5-20251001 | Claude · Haiku 4.5 · alto  |

  @id:executions-say-their-version @unit
  Scenario: Each execution of a task in stages says the exact version it ran on
    Given a task in stages whose author was launched with "opus" and ran "claude-opus-5-6"
    And whose implementer was launched with "sonnet" and ran "claude-sonnet-5-5"
    And whose validator was launched with "opus" and has not reported a model
    When its detail is shown in Spanish
    Then the fact "1. Autor" starts with "Opus 5.6 · "
    And the fact "2. Implementador" starts with "Sonnet 5.5 · "
    And the fact "3. Validador" starts with "Opus · "

  @id:requested-provider-could-not-take-it @unit
  Scenario Outline: A task whose requested provider could not take it keeps its reason beside the model line
    Given a task asked for <provider> that runs on "<account>" because <provider> could not take it
    And the <provider> accounts are <state>
    And its node runs "<model id>" at high effort
    When its detail is shown in Spanish
    Then its options have exactly one fact labelled "Modelo", with the value "<runs on> · <model> · alto"
    And exactly one fact labelled "Motivo", with the value "<spanish>: va en <account>"
    And none of its facts is labelled "Modelo efectivo", "Modelo solicitado" or "Modelo pendiente"
    And in English the facts are "Model" with "<runs on> · <model> · high" and "Reason" with "<english>: running on <account>"

    Examples:
      | provider | runs on | account  | state                          | model id        | model         | spanish                          | english                         |
      | Codex    | Claude  | Claude 2 | all disabled                   | claude-opus-5-5 | Opus 5.5      | Codex desactivado                | Codex is disabled               |
      | Claude   | Codex   | Codex 1  | at their limit, back in 2 days | gpt-5.5-codex   | GPT-5.5 Codex | Claude sin margen, vuelve en 2 d | Claude has no room, back in 2 d |

  @id:no-reason-for-other-changes @unit
  Scenario: A model changed for any other reason shows no reason line
    Given a task asked for Sonnet that the router moved to Opus with the reason "needs a stronger model"
    And its node on Claude runs "claude-opus-5-5" at high effort
    When its detail is shown in Spanish
    Then its options have exactly one fact labelled "Modelo", with the value "Claude · Opus 5.5 · alto"
    And none of its facts is labelled "Motivo" or "Modelo solicitado"
