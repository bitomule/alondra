@spec:spec-summaries.agents-words
@decision:spec-cards-speak-plainly
Feature: A summary of specs says that it is the agent's explanation
  What an agent tells about the specs on a card is its own reading of them, not a fact of the specs.
  Alondra says so on the card, so nobody takes one for the other.

  @id:marked @unit
  Scenario Outline: The summary of a card is marked
    Given <card> with a summary
    When its card is built in <language>
    Then the line "<line>" comes once, right before the first thing the summary says in the body, and what Alondra counts from the specs is above that line

    Examples:
      | card                             | language | line                                              |
      | a change to approved specs       | English  | The agent's explanation, not taken from the specs |
      | a proposed lasting decision      | English  | The agent's explanation, not taken from the specs |
      | a plan whose task proposed specs | English  | The agent's explanation, not taken from the specs |
      | a change to approved specs       | Spanish  | Explicación del agente, no sale de las specs      |
      | a proposed lasting decision      | Spanish  | Explicación del agente, no sale de las specs      |
      | a plan whose task proposed specs | Spanish  | Explicación del agente, no sale de las specs      |

  @id:no-summary @unit
  Scenario: A card without a summary holds no such line
    Given a change stored before summaries existed
    When its card is built in English
    Then its body does not hold "The agent's explanation, not taken from the specs"
