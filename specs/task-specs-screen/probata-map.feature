@spec:task-specs-screen.probata-map
@decision:a-large-map-goes-on-in-parts
@decision:spec-cards-open-on-their-summary @bazel
Feature: The map of a Probata project holds what Probata reads
  In a project whose specs Probata reads, the specs opened from the plan card, from the card of a
  change of specs, from the final delivery and from the task's detail are one map: a summary, the
  components the change touches, each with its specs and their scenarios, the decisions, the changed
  files as text and the rest of the project. The tree, the marks, the counts and the states are the
  ones Probata gave when the specs were proposed or delivered; Alondra puts them in the user's
  language and never works out what changed.

  Probata marks a component or a spec only for what changes in itself, never for what changes under
  it. So that the map never says "unchanged" over a change, Alondra adds up the marks Probata gave to
  what is under each one and says that count, which agrees with the count of the whole change.

  Probata gives no prose of a spec and no mark on a single step, so the map has none of them. What a
  change alters that Probata's views do not show, such as that prose or the settings of the methods,
  is read in the group of files and in the diff of each spec, so nothing is approved unseen.

  A client without the editor of Probata specs only reads this map and asks for changes on its nodes;
  what the editor adds is in "task-specs-screen.edits-on-the-map". A project of the previous engine
  keeps the editor it had, in every client.

  Background:
    Given a Probata project with the component "billing", which depends on "ledger"
    And "billing" has the spec "Refunds" with the scenarios "Refund in full" and "Refund in part", and the spec "Receipts" with the scenario "Receipt by email"
    And a plan that waits, whose specs have a summary, which adds to "billing" the spec "Partial refunds" with the scenarios "Part of an order" and "Two refunds at the same time" and the decision "A refund never exceeds what is left", changes "Refund in full" and removes "Refund in part"

  @id:tree
  Scenario: The map follows the tree Probata gives
    When the specs of the plan's card are opened by a client that announces "probata_map"
    Then the nodes of its map are, in order: "Summary"; the group "Components" with "billing", which holds each of its specs with its scenarios under it, in the order Probata lists them; the group "Decisions" with "A refund never exceeds what is left"; the group "Files" with each changed file; and the group "Rest of the project" with "ledger"
    And "Summary" is the selected node, the components it touches and the group "Decisions" start open, and the other specs, the group "Files" and the group "Rest of the project" start closed

  @id:summary
  Scenario Outline: The summary says the stage and Probata's counts
    When the plan's map is built in <language>
    Then the stage of its map reads "<stage>"
    And its summary reads "<summary>", with the numbers of Probata's own count and no kind whose number is 0

    Examples:
      | language | stage                     | summary                                                                             |
      | English  | Plan waiting for approval | Specs and scenarios: 3 new, 1 changed, 1 removed · Decisions: 1 new                 |
      | Spanish  | Plan por aprobar          | Specs y escenarios: 3 nuevos, 1 cambiado, 1 eliminado · Decisiones: 1 nueva         |

  @id:marks
  Scenario Outline: A scenario says how it changed with a mark and a word
    Given Probata marks a scenario of the plan as "<change>"
    When its node is built
    Then it holds the mark "<mark>" and the word "<english>" in English and «<spanish>» in Spanish

    Examples:
      | change    | mark | english   | spanish     |
      | new       | +    | new       | nuevo       |
      | changed   | ~    | changed   | cambiado    |
      | moved     | ~    | moved     | movido      |
      | renamed   | ~    | renamed   | renombrado  |
      | removed   | −    | removed   | eliminado   |
      | unchanged | ·    | unchanged | sin cambios |

  @id:spec-says-what-is-under-it
  Scenario Outline: A spec says what changes in its scenarios
    Given Probata marks a spec as "<own>" and, of its scenarios, <under>
    When the map is built
    Then the mark of that spec is "<mark>" and its word is "<english>" in English and «<spanish>» in Spanish, the same in the tree, in its node and in the line of its component

    Examples:
      | own       | under                              | mark | english                  | spanish                      |
      | unchanged | one as "changed", one as "removed" | ~    | 1 changed, 1 removed     | 1 cambiado, 1 eliminado      |
      | unchanged | two as "new"                       | ~    | 2 new                    | 2 nuevos                     |
      | unchanged | all as "unchanged"                 | ·    | unchanged                | sin cambios                  |
      | changed   | all as "unchanged"                 | ~    | changed                  | cambiada                     |
      | changed   | one as "new"                       | ~    | changed; inside: 1 new   | cambiada; dentro: 1 nuevo    |
      | renamed   | one as "moved"                     | ~    | renamed; inside: 1 moved | renombrada; dentro: 1 movido |
      | new       | two as "new"                       | +    | new                      | nueva                        |
      | removed   | two as "removed"                   | −    | removed                  | eliminada                    |

  @id:component-says-what-is-under-it
  Scenario Outline: A component says what changes in its specs and scenarios
    Given Probata marks a component as "<own>" and, of its specs and scenarios together, <under>
    When the map is built
    Then the mark of that component is "<mark>" and its word is "<english>" in English and «<spanish>» in Spanish, the same in the tree, in its node and in the line of "Summary"

    Examples:
      | own       | under                                              | mark | english                           | spanish                                 |
      | unchanged | three as "new", one as "changed", one as "removed" | ~    | 3 new, 1 changed, 1 removed       | 3 nuevos, 1 cambiado, 1 eliminado       |
      | unchanged | all as "unchanged"                                 | ·    | unchanged                         | sin cambios                             |
      | changed   | all as "unchanged"                                 | ~    | changed                           | cambiado                                |
      | changed   | three as "new", one as "removed"                   | ~    | changed; inside: 3 new, 1 removed | cambiado; dentro: 3 nuevos, 1 eliminado |
      | new       | two as "new"                                       | +    | new; inside: 2 new                | nuevo; dentro: 2 nuevos                 |

  @id:counts-agree
  Scenario Outline: The components of the summary add up to the count of the whole change
    Given the plan also adds to the component "shipping" the spec "Parcels" with the scenario "One parcel"
    When the map of <card> is built in Spanish
    Then its summary line starts with «Specs y escenarios: 5 nuevos, 1 cambiado, 1 eliminado»
    And in "Summary" the line of "billing" says «3 nuevos, 1 cambiado, 1 eliminado» and the line of "shipping" says «2 nuevos»
    And under "billing" the spec "Refunds" says «1 cambiado, 1 eliminado», "Partial refunds" says «nueva» and "Receipts" says «sin cambios»

    Examples:
      | card                              |
      | the plan's card                   |
      | the final delivery that builds it |

  @id:component-node
  Scenario: A component shows what it depends on and its specs
    When the node "billing" of the map is built
    Then it holds "Depends on" with "ledger", and one line per spec with its title, its mark and its word, each leading to the node of that spec
    And it holds no line of what the component owns, what it regenerates or its suites

  @id:spec-node
  Scenario: A spec shows the decisions it rests on and its scenarios
    Given the spec "Partial refunds" rests on the decision "A refund never exceeds what is left"
    When its node is built
    Then it holds its title, its reference "billing/partial-refunds", its mark, the decision by its title leading to the node of that decision, and one line per scenario with its title and its mark

  @id:scenario-node
  Scenario: A scenario shows its steps and its examples
    Given "Part of an order" has two "Given" steps, the first with a data table, one "When", two "Then" and a table of examples with the columns "paid" and "refunded" and 3 rows, and its spec has a background of one step
    When its node is built in Spanish
    Then it holds the background's step apart, then its steps under «Partiendo de», «Cuando» and «Entonces» in the order of the spec, with the data table under its step
    And it holds the examples as a table with those 2 columns and 3 rows
    And it holds the methods that verify it

  @id:changed-scenario
  Scenario: A changed scenario shows what it held before and what it holds now
    Given the plan changes the "Then" of "Refund in full" from "the customer receives 30 EUR" to "the customer receives 30 EUR and a receipt"
    When its node is built in Spanish
    Then under «Entonces» it holds «Antes» with "the customer receives 30 EUR" and «Ahora» with "the customer receives 30 EUR and a receipt"
    And what Probata does not give as changed is shown once, with no «Antes»
    And no single step carries a mark

  @id:moved-scenario
  Scenario Outline: A moved or renamed scenario says what it was
    Given Probata marks a scenario as "<change>" and gives <was>
    When its node is built in English
    Then it holds "Before" with <was>

    Examples:
      | change  | was                                        |
      | renamed | its previous title "Refund the whole order" |
      | moved   | its previous reference "orders/refund-all"  |

  @id:moved-decision
  Scenario Outline: A decision that changes component says where it was
    Given Probata marks the decision "A refund never exceeds what is left" as "moved" and gives its previous reference "orders/never-exceeds"
    When the map is built in <language>
    Then the node of that decision holds the mark "~" with "<word>", "<before>" with "orders/never-exceeds", and its text
    And the summary ends with "<counted>"

    Examples:
      | language | word   | before | counted              |
      | English  | moved  | Before | Decisions: 1 moved   |
      | Spanish  | movida | Antes  | Decisiones: 1 movida |

  @id:removed-scenario
  Scenario: A removed scenario still shows what it said
    When the node of "Refund in part" is built
    Then it holds the mark "−" and the steps it had

  @id:assets
  Scenario: The diagrams and mockups of a scenario are part of its node
    Given "Part of an order" lists as assets "specs/billing/refund-flow.mmd", which the plan adds, and "specs/billing/refund-sheet.png", which the project already had
    When its node is built after the task's worktree is gone
    Then it holds the diagram as its Mermaid text and the mockup as an image, both as they were when the plan was proposed

  @id:decision-node
  Scenario: A decision reads as prose
    When the node of "A refund never exceeds what is left" is built
    Then it holds its title, its status, its mark, its body as Markdown text, and the specs and scenarios that rest on it, each leading to its node

  @id:files
  Scenario: Every changed file can be read
    Given the plan also changes "specs/probata.toml" and only the prose of the spec "Receipts"
    When the group "Files" of its map is built
    Then it holds one node per file the plan adds, changes or removes, those two included
    And in a map shown whole a new or a removed file holds its whole text
    And in a map shown whole a changed file holds only the lines it loses, each after "-", the lines it gains, each after "+", and up to three unchanged lines around them, with "⋯" where lines are left out

  @id:delivery-states
  Scenario Outline: In a delivery each scenario says the state Probata gives it
    Given a final delivery at the commit "0123456", where Probata gives "Part of an order" the state "<state>"
    When the map of the delivery's card is built
    Then the node of that scenario holds the state "<english>" in English and «<spanish>» in Spanish
    And the stage of the map names the commit "0123456"

    Examples:
      | state        | english      | spanish       |
      | passed       | passed       | pasado        |
      | failed       | failed       | fallado       |
      | stale        | out of date  | caducado      |
      | not verified | not verified | sin verificar |
      | manual       | manual       | manual        |

  @id:delivery-reasons
  Scenario: In a delivery a scenario says why it stands so and where it lives in the code
    Given a final delivery where Probata gives "Two refunds at the same time" the state "stale" with its reason, the test "tests/refund_test.rs" and the implementation file "src/billing/refund.rs"
    When the map of the delivery's card is built
    Then the node of that scenario holds the reason, "Tests" with "tests/refund_test.rs" and "Implemented in" with "src/billing/refund.rs"
    And its spec holds the state Probata gives the spec, and starts open because that state is not "passed"
    And a removed scenario holds no state

  @id:task-detail
  Scenario Outline: The task's detail opens the same map
    Given a task of that project whose <state>
    When the view "task_specs:{task}" is built for a client that announces "probata_map"
    Then it holds the map of <map>, also once the task has ended and its worktree is gone

    Examples:
      | state                                                  | map                                     |
      | plan waits for approval                                | the proposed specs                      |
      | plan was approved                                      | the approved specs                      |
      | plan was approved, and then a change to its specs too  | the approved specs with that change in  |

  @id:read-only
  Scenario: Nothing is edited from the map in a client without the editor
    When the map of the plan that waits is built for a client that announces "probata_map" and not "spec_editor"
    Then no node holds "Edit", "Add" or "Take out of the plan"
    And the node "Summary" holds "Change the level" while the plan waits, and no longer once it is approved

  @id:stored-before
  Scenario Outline: What was stored before the map shows its files as text
    Given <stored> by a version of Alondra that kept no map
    When its specs are opened by a client that announces "probata_map"
    Then it holds no map, and its section "Specs" holds each new or removed file as its whole text and each changed file as its changed lines

    Examples:
      | stored                                          |
      | a plan card with proposed specs stored          |
      | a final delivery stored                         |
      | the approved specs of a completed task stored   |

  @id:only-for-clients-that-draw-it
  Scenario: A client that does not draw the map gets the files as text
    When the specs of the plan's card are opened by a client that does not announce "probata_map"
    Then it holds no map, and its section "Specs" holds each new or removed file as its whole text and each changed file as its changed lines

  @id:previous-engine
  Scenario Outline: A project Probata does not read holds no Probata map
    Given a plan card of <project>
    When it is built for a client that announces "probata_map" and not "spec_map"
    Then it holds no tab and no map, and <specs>

    Examples:
      | project                                         | specs                                                                                                                 |
      | a project whose specs the previous engine reads | its section "Specs" holds the count line and no button, and "Edit the specs" is once, with the buttons of the card    |
      | a project without specs                         | it holds no section "Specs" and no button to the specs                                                                |

  @id:dependency-marks
  Scenario: A change of dependencies is drawn and marked
    Given Probata says "billing" depends on "ledger" and "payments" and before depended on "ledger" and "orders"
    When the nodes "Summary" and "billing" of the map are built
    Then each holds a Mermaid flowchart "Dependencies" with the boxes "billing", "ledger", "orders" and "payments"
    And its arrow from "billing" to "payments" is labelled "+" and its arrow from "billing" to "orders" is labelled "−"
    And its arrow from "billing" to "ledger" has no label and no box is marked

  @id:dependency-marks-new-component
  Scenario: A new component's dependencies are all new
    Given a plan that adds the component "shipping", which depends on "ledger"
    When the node "shipping" of the map is built
    Then it holds a Mermaid flowchart with one arrow from "shipping" to "ledger" labelled "+"

  @id:dependency-diagram-only-on-change
  Scenario: Without a change of dependencies the map has no dependency diagram
    Given a plan that changes a scenario of "billing" and no dependency
    When its map is built
    Then no node of it holds a Mermaid flowchart "Dependencies"
    And the node "billing" holds "Depends on" with "ledger" as before
