@spec:problem-cards.start-problem-words
Feature: A card that a task cannot start says what happened and what each button does
  The card never opens with an internal refusal. It says in plain words what happened to the
  task, and each button says what it will do. The technical detail of the refusal stays
  apart under its own "Technical detail" heading, after the plain words.

  @id:plain-words-first @unit
  Scenario: A start refused by the task's own records is told in plain words
    Given a task whose validator was refused because its records did not allow the change
    When the card is read in English
    Then its detail starts "The task was in a state that did not allow this change. Nothing was lost: try again."
    And the detail contains neither "lifecycle" nor "InvalidState" nor "Admitted"

  @id:technical-detail-is-apart @unit
  Scenario: The raw reason stays under its own heading
    Given a task whose validator was refused with the reason "connection refused"
    When the card is read in English
    Then its detail starts with a plain sentence about what happened
    And its last section is headed "Technical detail" and holds "connection refused"

  @id:buttons-say-what-they-do @unit
  Scenario: Each button says what choosing it does
    Given the card of a task whose validator did not start
    When its buttons are read in English
    Then "Try again" says "Alondra starts the validator once more; if it does not start again, this card comes back"
    And "Cancel the task" says "The task is cancelled and its work stays in its worktree until it closes"
