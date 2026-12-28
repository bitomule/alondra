@spec:delivery-card.whole-card
Feature: The card of a delivery is whole and light
  The card of a final delivery carries the summary its agent wrote for it, complete, and never
  the description of its pull request. Of each spec it carries only how many scenarios are
  validated and how many are not; the scenarios and their tests are fetched when the reader opens
  that spec, in the iPhone, the Mac and the terminal. So the card weighs the same whatever the
  number of scenarios, and nothing the reader sees is cut. A card over the 744 KB an answer holds
  goes on in parts, as every card does.

  @id:own-summary-not-pr-description @unit
  Scenario: The pull request description stays out of the card
    Given a final delivery with the open pull request 12 whose summary is "## Qué cambia para ti"
    And whose pull request description is "Texto largo del pull request"
    When the card is drawn in Spanish for the iPhone
    Then the text "Qué cambia para ti" is in its sections
    And the text "Texto largo del pull request" is in none of them

  @id:summary-never-cut @unit
  Scenario: A very long summary arrives whole
    Given a final delivery whose summary is 600 KiB of text ending in "FIN-DEL-RESUMEN"
    When the card is drawn in English for the iPhone, the Mac and the TUI
    Then every client's card ends its summary with "FIN-DEL-RESUMEN"
    And no section holds the text "Shortened to fit here" or "more items are not shown here"

  @id:spec-row-counts-only @unit
  Scenario: Each spec is one row with its counts
    Given a final delivery whose validation shows the spec "task-flow.stalls" with 3 validated scenarios and 2 not validated
    When the card is drawn in English
    Then the section "specs" has one row titled with that spec's title and subtitled "3 validated · 2 not validated"
    And the row links to the view "delivery_spec:<card>:task-flow.stalls"
    And the card holds no scenario of that spec

  @id:six-hundred-scenarios @unit
  Scenario: A delivery of 600 scenarios still fits the card
    Given a final delivery whose validation shows 640 scenarios in 4 specs, each with 3 tests
    When the card is drawn in English for the iPhone, the Mac and the TUI
    Then the card serialized weighs less than 64 KiB in each client
    And its summary is whole
    And its section "specs" has 4 rows

  @id:spec-opens-on-demand @unit
  Scenario: Opening a spec brings its scenarios and tests
    Given a final delivery whose validation shows the spec "task-flow.stalls" with 160 scenarios
    When the view "delivery_spec:<card>:task-flow.stalls" is asked for
    Then it answers one spec sheet with all 160 scenarios, each with its state and its tests
    And no scenario is cut

  @id:spec-view-refuses-unknown @unit
  Scenario: A spec the delivery does not show is refused
    Given a final delivery whose validation shows the spec "task-flow.stalls"
    When the view "delivery_spec:<card>:other.spec" is asked for
    Then the answer is "not found"
    And when the view is asked for with a card that is not a final delivery the answer is "not found"
