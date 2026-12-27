@spec:settings-screen.default-model
Feature: A role with no chosen model says whose model it uses
  A role with no model of the user's choice uses the one its provider takes by default. Settings
  says it in those words, and says when a choice is needed because the provider does not say which
  one that is.

  @id:names-the-providers-default @unit
  Scenario: The row of a role with no chosen model
    Given no model chosen for the role "Implementation" of Claude and a Claude model catalog with a default model
    When the model rows are read
    Then the row's line is "Claude's default model"
    And in Spanish it is "El modelo predeterminado de Claude"

  @id:before-the-models-are-read @unit
  Scenario: Before the provider's models have been read
    Given no model chosen for the role "Design" of Codex and no Codex model catalog read yet
    When the model rows are read
    Then the row's line is "Codex's default model"

  @id:no-default-known @unit
  Scenario: The provider's models are read and none is the default
    Given no model chosen for the role "Review" of Codex and every Codex model catalog read without a default model
    When the model rows are read
    Then the row's line is "Codex doesn't say which model it uses by default: choose one"
    And in Spanish it is "Codex no dice qué modelo usa por defecto: elige uno"

  @id:same-words-when-choosing @unit
  Scenario: Choosing a model uses the same words
    Given a Claude model catalog with a default model
    When the choices of a Claude role's model and of its reasoning effort are read
    Then the choice that leaves the model to the provider is "Claude's default model", in Spanish "El modelo predeterminado de Claude"
    And the choice that leaves the effort to the model is "The model's default", in Spanish "El predeterminado del modelo"
    And no choice, line or reason of these screens holds the words "native", "advertised", "nativo" or "comunica"
