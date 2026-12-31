@spec:spec-map-apps.map
@decision:task-specs-screen/spec-cards-open-on-their-summary
@decision:task-specs-screen/a-probata-map-holds-only-what-probata-reads @bazel
Feature: The apps draw the map of the specs with native views
  The iPhone moves through the map as a stack of screens: summary, component, spec, scenario, each
  pushed over the one before with the system's back gesture. The Mac shows the tree of the map in
  a sidebar and the selected node in the detail beside it. Both draw what the daemon put in each
  node: its mark and its word, its state, its facts, the steps with what they said before and now,
  tables, diagrams drawn from their Mermaid text, mockups as images, decisions as prose, each
  changed file as text, and the diff of a changed spec. The components the task does not touch are
  listed apart. Nothing is edited from the map. Moving through it asks the daemon for nothing but
  the images, and a new version of the map keeps the reader where they were.

  Background:
    Given the map of a plan that waits, whose component "billing" holds the spec "Refunds" with the changed scenario "Refund in full", and the new spec "Partial refunds" with the scenarios "Part of an order" and "Two refunds at the same time"

  @id:iphone-stack
  Scenario: On the iPhone each level is a screen pushed over the one before
    Given the iPhone app on the screen "Summary" of that map
    When the reader taps "billing", then "Refunds", then "Refund in full"
    Then the screens shown are, in order, "Summary", "billing", "Refunds" and "Refund in full"
    And each screen's title is its node's title and the back button names the screen below
    And going back three times shows "Summary" again

  @id:iphone-reaches-every-node
  Scenario: On the iPhone the summary leads to every group of the map
    Given the plan also adds the decision "A refund never exceeds what is left" and changes 3 files, and the project has the component "shipping", which the plan does not touch
    When the iPhone app shows "Summary"
    Then it lists the groups "Components", "Decisions", "Files" and "Rest of the project" with their nodes, in the order of the map, and each node opens its screen

  @id:mac-sidebar
  Scenario: On the Mac the tree is in the sidebar and the node in the detail
    When "Refund in full" is selected in the sidebar of the Mac app
    Then the sidebar lists "Summary", the groups "Components", "Decisions" and "Files", "billing" with "Refunds" under it and "Refund in full" under that
    And every node the reader has not opened or closed is open or closed as the daemon sent it
    And the detail shows the scenario "Refund in full" with its path "billing › Refunds › Refund in full"
    And the arrow keys move the selection through the sidebar and left and right close and open a node

  @id:rest-of-the-project
  Scenario Outline: The components the task does not touch are listed apart, with their note
    Given the map's last group is "Rest of the project", closed, with "shipping" and its note "2 specs", which holds the spec "Parcels" with the note "2 scenarios"
    When the map is opened in the <app>
    Then <shown>
    And "shipping" shows "2 specs" and "Parcels" shows "2 scenarios" beside their titles, as the daemon wrote them, and their accessibility labels read them

    Examples:
      | app        | shown                                                                                                                       |
      | iPhone app | "Summary" lists "shipping" under "Rest of the project", after the other groups, and its screen lists "Parcels"              |
      | Mac app    | the sidebar ends with "Rest of the project" closed; opening it shows "shipping" closed, and opening that one shows "Parcels" |

  @id:marks-and-words
  Scenario Outline: Every node says how it changed with a mark and a word
    Given a node with the mark "<mark>" and the word "<english>" in English and «<spanish>» in Spanish
    When its row is drawn in the iPhone app or the Mac app
    Then it shows that mark and that word as the daemon wrote them
    And its accessibility label reads its title, then that word, then its state when it has one

    Examples:
      | mark | english                     | spanish                           |
      | +    | new                         | nueva                             |
      | ~    | 3 new, 1 changed, 1 removed | 3 nuevos, 1 cambiado, 1 eliminado |
      | ~    | renamed; inside: 1 moved    | renombrada; dentro: 1 movido      |
      | −    | removed                     | eliminada                         |
      | ·    | unchanged                   | sin cambios                       |

  @id:before-and-now
  Scenario: A changed scenario is read as before and now
    Given the plan changes the "Then" of "Refund in full" from "the customer receives 30 EUR" to "the customer receives 30 EUR and a receipt"
    When its node is drawn in the iPhone app or the Mac app
    Then its lanes read "Given", "When" and "Then" in English and «Partiendo de», «Cuando» and «Entonces» in Spanish
    And under "Then" it shows "Before" with "the customer receives 30 EUR" above "Now" with "the customer receives 30 EUR and a receipt", «Antes» and «Ahora» in Spanish
    And the lanes that did not change show their steps once, and no single step shows a mark

  @id:spec-diff
  Scenario: A changed spec ends with the diff of its file
    Given the node "Refunds" holds a diff labelled "Diff" with an unchanged line, a removed line with the symbol "−", an added line with the symbol "+", a gap with the symbol "⋯" and a line wider than the screen
    When it is drawn in the iPhone app or the Mac app
    Then the diff is its last block, under "Diff", with every line in the daemon's order after its symbol, in a fixed-width font
    And the wide line is whole and moves sideways inside that block while the rest of the node stays
    And the accessibility label of the added line starts with "added" in English and «añadida» in Spanish, and that of the removed line with "removed" and «eliminada»
    And a spec without a diff shows no such block

  @id:node-content
  Scenario Outline: A node draws every block the daemon sent
    Given a node that holds <block>
    When it is drawn in the iPhone app or the Mac app
    Then it shows <drawn>

    Examples:
      | block                                                      | drawn                                                                                    |
      | the fact "Reference" with the value "billing/refunds"      | the label "Reference" and the value "billing/refunds"                                    |
      | a step with a data table of 2 columns and 3 rows           | the table under its step, with its 2 columns and 3 rows                                  |
      | examples with the columns "paid" and "refunded" and 3 rows | a table with those 2 columns as its header and the 3 rows                                |
      | a table wider than the screen                              | the table whole, moving sideways inside its block while the rest of the node stays       |
      | a diagram as Mermaid text                                  | the drawn diagram, and no line of Mermaid text                                           |
      | the mockup "refund-sheet.png" of 1170×2532                 | its image, which opens full screen when it is chosen                                     |
      | the body of a decision as Markdown                         | formatted text                                                                           |
      | the line of a decision that leads to its node              | a row that opens that node when it is chosen                                             |
      | a changed file with its text now and before                | both texts whole under "Now" and "Before", in a fixed-width font, and selectable to copy |

  @id:delivery-node
  Scenario Outline: In a delivery a scenario shows its state, its reason, its tests and its files
    Given the map of a final delivery, whose scenario "Two refunds at the same time" has the state "<english>", the test "tests/refund_test.rs" and the implementation file "src/billing/refund.rs"
    When it is drawn in the iPhone app or the Mac app
    Then its row and its node show the icon the daemon gave that state and the word "<english>" in English and «<spanish>» in Spanish
    And its node shows the reason when the daemon sent one, "Tests" with that test and "Implemented in" with that file

    Examples:
      | english      | spanish       |
      | passed       | pasado        |
      | failed       | fallado       |
      | out of date  | caducado      |
      | not verified | sin verificar |
      | manual       | manual        |

  @id:unknown-block
  Scenario: A block the app does not know asks to update the app
    Given a node holding a block whose type the app does not know, between two it knows
    When it is drawn
    Then that block reads "Update Alondra to see this" in English and «Actualiza Alondra para ver esto» in Spanish, and the other two are drawn

  @id:moving-asks-nothing
  Scenario: Moving through the map asks the daemon for nothing but its images
    Given that map with 2 mockups, open in the iPhone app and in the Mac app
    When every node is opened and closed twice, and the reader goes back to "Summary"
    Then each app asks the daemon for the image of each mockup once, and sends no other request

  @id:selection-survives-a-new-map
  Scenario Outline: A new version of the map keeps the reader where they were
    Given the <app> on the scenario "Two refunds at the same time"
    When a new version of the map arrives in which <change>
    Then <result>

    Examples:
      | app        | change                                 | result                                                                             |
      | iPhone app | that scenario's title changes          | the same screen stays, with the new title                                          |
      | iPhone app | that scenario is gone                  | the screen of "Partial refunds" is shown, with "Summary" and "billing" behind it   |
      | iPhone app | the spec "Partial refunds" is gone too | the screen of "billing" is shown, with "Summary" behind it                         |
      | Mac app    | that scenario's title changes          | it is still selected, with the new title, and the nodes the reader opened stay open |
      | Mac app    | that scenario is gone                  | "Partial refunds" is selected                                                      |
      | Mac app    | the spec "Partial refunds" is gone too | "billing" is selected                                                              |

  @id:actions-of-a-node
  Scenario: A node shows only the actions the daemon allows, each with its key on the Mac
    When the nodes of that map are drawn
    Then "Summary" offers "Change the level" and "Request a change", and every other node "Request a change" only
    And the iPhone shows them in the menu of the screen's toolbar with their titles
    And the Mac shows them as buttons in the detail, with the keys the daemon gave them, "N" and "c"
    And no node offers "Edit", "Add" or "Take out of the plan"
    And once the plan is approved no node offers any action
