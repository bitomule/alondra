@spec:spec-map-apps.map
@decision:specs-open-as-one-map
@diagram:navigation-levels.mmd
Feature: The apps draw the map of the specs with native views
  The iPhone moves through the map as a stack of screens: summary, component, spec, scenario, each
  pushed over the one before with the system's back gesture. The Mac shows the tree of the map in
  a sidebar and the selected node in the detail beside it. Both draw what the daemon put in each
  node: its mark and its word, its note and state, its facts, prose, diagrams drawn from their
  Mermaid text, mockups as images, steps by lane with what each step removes or adds, and the
  actions it allows. Moving through the map asks the daemon for nothing, and a new version of the
  map keeps the reader where they were.

  @id:iphone-stack
  Scenario: On the iPhone each level is a screen pushed over the one before
    Given the map of a plan whose component "billing" holds the spec "Refunds" with the scenario "Full refund"
    When the iPhone app opens the tab "Specs" and taps "billing", then "Refunds", then "Full refund"
    Then the screens pushed are, in order, "Summary", "billing", "Refunds" and "Full refund"
    And each screen's title is its node's title and the back button names the screen below
    And going back three times shows "Summary" again

  @id:mac-sidebar
  Scenario: On the Mac the tree is in the sidebar and the node in the detail
    Given the same map, open in the Mac app
    When "Full refund" is selected in the sidebar
    Then the sidebar lists "Summary", the groups "Components", "Decisions" and "Reference", "billing" with "Refunds" under it and "Full refund" under that, each open or closed as the daemon sent it
    And the detail shows the scenario "Full refund" with its path "billing › Refunds › Full refund"
    And the arrow keys move the selection through the sidebar and left and right close and open a node

  @id:marks-and-words
  Scenario: Every node says how it changed with a mark and a word
    Given a map with a spec marked "+ new", one marked "~ changed", one "− removed" and one "· unchanged"
    When it is drawn in the iPhone app or the Mac app, in English and in Spanish
    Then each row shows its symbol and its word as the daemon wrote them, «nueva», «cambiada», «eliminada» and «sin cambios» in Spanish
    And its accessibility label reads its title, its word and its note, for example "Partial refunds, new, 3 scenarios"

  @id:node-content
  Scenario: A node draws every block the daemon sent
    Given the scenario "billing.refunds/full", whose lane "Then" removes "the customer receives 30 EUR" and adds two steps, and which cites the mockup "Refund sheet" of 1170×2532
    When its screen is drawn in the iPhone app or the Mac app
    Then its lanes read "Given", "When" and "Then" in English and «Partiendo de», «Cuando» and «Entonces» in Spanish, the removed step struck through with the word "removed" and the added ones with the word "added"
    And the mockup is drawn as its image, which opens full screen when tapped
    And a diagram block is drawn from its Mermaid text, and a reference block as Markdown text

  @id:unknown-block
  Scenario: A block the app does not know asks to update the app
    Given a node holding a block whose type the app does not know
    When it is drawn
    Then that block reads "Update Alondra to see this" in English and «Actualiza Alondra para ver esto» in Spanish, and the rest of the node is drawn

  @id:moving-asks-nothing
  Scenario: Moving through the map asks the daemon for nothing
    Given the map of a plan with 2 components, 3 specs and 5 scenarios, open in the iPhone app and in the Mac app
    When every node is opened and closed once, and the reader goes back to "Summary"
    Then the app sends 0 requests to the daemon

  @id:selection-survives-a-new-map
  Scenario Outline: A new version of the map keeps the reader where they were
    Given the iPhone app on the screen of the scenario "billing.partial/at-once", with "Summary", "billing" and "Partial refunds" behind it
    When a new version of the map arrives in which <change>
    Then <result>

    Examples:
      | change                                   | result                                                                         |
      | that scenario's title changes            | the same screen stays, with the new title                                      |
      | that scenario is no longer in the plan   | the screen of "Partial refunds" is shown, with "Summary" and "billing" behind it |

  @id:actions-of-a-node
  Scenario: A node shows the actions the daemon allows, each with its key on the Mac
    Given the node of the spec "billing.partial" of a plan that waits, which allows "Edit", "Add" and "Take out of the plan"
    When it is drawn
    Then the iPhone shows them in the screen's toolbar menu with their titles
    And the Mac shows them as buttons in the detail, with the keyboard shortcuts "e", "a" and "x", and "N" on the summary for "Change the level"
    And "Take out of the plan" asks "Take “Partial refunds” out of the plan?" before it acts
    And once the plan is approved the node shows none of them
