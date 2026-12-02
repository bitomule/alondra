@spec:spec-map-apps.editing
@decision:specs-open-as-one-map
Feature: In the apps a node of the map is edited in place, with the path of its levels
  While the plan waits, "Edit" on a node opens its editor where the node is: on the iPhone it is
  pushed as one more screen over the node, on the Mac it takes the place of the detail while the
  sidebar keeps the node selected. Above the form the editor says where it is, the path from the
  component to the node, and the explanation of the spec, so the reader never edits a scenario
  without knowing whose it is. Steps are edited one per row, in their lanes. Saving shows the
  change at once and the daemon confirms it behind.

  @id:opens-in-place
  Scenario Outline: Edit opens the node's editor in place
    Given a plan that waits, whose scenario "billing.partial/at-once" is titled "Two refunds at the same time"
    When "Edit" is chosen on that scenario in the <app>
    Then <where>
    And above the form it shows the path "billing › Partial refunds › Two refunds at the same time" and the explanation of "Partial refunds"

    Examples:
      | app        | where                                                                                   |
      | iPhone app | the editor is pushed over the scenario's screen, and going back shows the scenario      |
      | Mac app    | the editor replaces the detail, and the sidebar keeps "Two refunds at the same time" selected |

  @id:several-parts
  Scenario: A node with several parts asks which one to edit
    Given the scenario "billing.partial/part", which cites the mockup "Refund sheet"
    When "Edit" is chosen on it
    Then the app offers "The scenario" and "Mockup “Refund sheet”", as the daemon sent them, and opens the editor of the one chosen

  @id:steps-by-lane
  Scenario: Steps are edited one per row, in their lanes
    Given the editor of the scenario "billing.refunds/full", with 1 step in "Given", 1 in "When" and 2 in "Then"
    When a step is added to "Then", the first step of "Then" is deleted, and the remaining two are swapped
    Then the editor shows the lanes "Given", "When" and "Then" with 1, 1 and 2 rows, in the new order
    And saving sends the 4 steps in that order, each in its lane

  @id:save-shows-at-once
  Scenario: Saving shows the change at once
    Given the editor of the scenario "billing.partial/at-once"
    When its title is changed to "Two refunds at once" and it is saved
    Then before the daemon answers, the node reads "Two refunds at once" in the map with the word "Saving" in English and «Guardando» in Spanish
    And once the daemon sends the new map, the word "Saving" goes away

  @id:refused-save-reopens
  Scenario: A save the daemon refuses reopens the editor with its reason
    Given a save of the scenario "billing.partial/at-once" that the daemon refuses with "A scenario needs at least one step"
    When the refusal arrives
    Then the map shows the scenario as it was before
    And the editor opens again with the text that was typed and the message "A scenario needs at least one step"

  @id:leaving-unsaved
  Scenario: Leaving an editor with changes asks first
    Given the editor of a scenario with a changed title that is not saved
    When the reader goes back on the iPhone or selects another node on the Mac
    Then the app asks "Discard your changes?" in English and «¿Descartar los cambios?» in Spanish, with "Discard" and "Keep editing"

  @id:approved-allows-nothing
  Scenario: Once the plan is approved nothing is edited
    Given the map of a task whose plan was approved
    When any of its nodes is drawn in the iPhone app or the Mac app
    Then it shows no "Edit", "Add", "Take out of the plan" or "Change the level"
