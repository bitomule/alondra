@spec:problem-cards.language
Feature: Problem cards read in the language of whoever reads them
  A card that says a task stopped, or cannot start, is worded when it is read, never
  kept in the language of the moment it was raised. The same card reads in Spanish on a
  Spanish device and in English on an English one: its title, its reason, its detail, its
  buttons, the task's line in lists and the notification that announces it.

  @id:stopped-session-card @unit
  Scenario: A task whose session could not be resumed reads in the reader's language
    Given a task titled "Publicar la versión" whose session could not be resumed
    When its card is read in Spanish
    Then its title is "«Publicar la versión» se paró: Alondra no pudo retomar su sesión"
    And no line under its title only names its kind: "Resuelve el problema" is not shown
    And in English its title is "“Publicar la versión” stopped: Alondra could not resume its session", without the line "Resolve the problem"

  @id:validator-does-not-start-card @unit
  Scenario: A validator that does not start reads in the reader's language
    Given a task titled "Publicar la versión" whose validator did not start
    When its card is read in Spanish
    Then its title is "El validador de «Publicar la versión» no arranca"
    And in English its title is "The validator of “Publicar la versión” does not start"

  @id:no-surface-keeps-english @unit
  Scenario Outline: Every place that shows the card uses the reader's language
    Given the card of a task whose validator did not start
    When it is read in Spanish as <surface>
    Then the text shown contains no English sentence of the card

    Examples:
      | surface                              |
      | the card on the home list            |
      | the card's detail                    |
      | the line of the task in its list     |
      | the push notification that announces it |
      | the buttons that answer it           |
