@spec:delivery-card.order @bazel
Feature: The summary of a delivery comes before its specs
  The person reviewing a delivery first reads what changes for them, in the words the
  agent wrote, and only then how it was validated. The card of a final delivery shows
  the card itself, then the summary the agent sent with the result, then what the agent decided without asking,
  when it said something, then the buttons the agent offers, when it offers any, then the delivery's own
  content (its own text, never the description of its pull request), then the section "Specs",
  then the points of the approved plan, then the rest as before.

  @id:summary-before-specs
  Scenario Outline: Sections of a final delivery
    Given a task with approved specs whose final delivery "i-3" has a summary and says "## Qué cambia para ti" <with>
    And whose validation shows 26 scenarios
    When the card "i-3" is drawn in Spanish for the <client>
    Then its sections come in the order "card", "summary", <content>, "specs", "plan"
    And the text "Qué cambia para ti" comes before the first spec row

    Examples:
      | with                          | content                   | client |
      | without a pull request        | "content"                 | TUI    |
      | with the open pull request 12 | the pull request sections | iPhone |
      | with the open pull request 12 | the pull request sections | Mac    |
