@spec:task-specs-screen.navigation
@decision:specs-open-as-one-map
@decision:tui-images/one-image-path-in-the-tui
Feature: The terminal draws the map of a task's specs and moves through it
  The terminal draws the map as the daemon sends it: a header with the stage, the summary line, the
  tree on the left and the detail of the selected node on the right. Every change and every state
  has its word, never only a colour. Every node can be selected. Moving through the map asks the
  daemon for nothing; only an action does.

  Background:
    Given the map of a plan that waits, in Spanish, with the component "billing", whose spec "Partial refunds" is new and has 3 new scenarios, one of them "Two refunds at the same time"

  @id:announces-the-map @unit
  Scenario: The terminal says that it draws the map of Probata projects
    Given a daemon that supports "probata_map"
    When the terminal asks for the view of a card
    Then its request announces "probata_map" and does not announce "spec_map"

  @id:layout @unit
  Scenario: The map at 160 columns
    When it is drawn at 160 columns
    Then its header reads «Plan por aprobar» and the summary line is under it
    And the left column holds «Resumen», «COMPONENTES», «DECISIONES» and «ARCHIVOS» with their nodes, and the right column holds the detail of «Resumen»
    And the keys row lists the keys to move and every action of the selected node with the key the daemon gives it

  @id:marks-with-words @unit
  Scenario: Every line of the tree says how its node changed in words
    When it is drawn with colours turned off
    Then the line of "Partial refunds" holds the mark "+" and the word «nueva»

  @id:moving-asks-nothing @unit
  Scenario: Moving through the map sends nothing to the daemon
    When every node is selected in turn with j and k, specs are opened with l and Enter and closed with h, and a search is made with /
    Then the terminal sends 0 requests to the daemon, and the detail always shows the selected node

  @id:open-and-close @unit
  Scenario Outline: Specs open and close in the tree
    Given <before>
    When <key> is pressed
    Then <after>

    Examples:
      | before                                                    | key | after                                                                    |
      | "Partial refunds" is selected and closed                  | l   | its 3 scenarios are listed under it and the spec is still selected       |
      | the first scenario of "Partial refunds", open, is selected | h   | "Partial refunds" is selected, still open                                |
      | "Partial refunds" is selected and open                    | h   | "Partial refunds" is closed and still selected                           |

  @id:selection-survives-a-new-map @unit
  Scenario Outline: The selection survives a new version of the map
    Given "Two refunds at the same time" is selected and the user opened the spec "Refunds"
    When a new version of the map arrives in which <change>
    Then <selected> is selected and "Refunds" is still open

    Examples:
      | change                                    | selected                       |
      | that scenario is still there              | "Two refunds at the same time" |
      | that scenario is gone                     | its spec "Partial refunds"     |
      | the spec "Partial refunds" is gone too    | its component "billing"        |

  @id:search @unit
  Scenario: The search finds a node by its title
    Given every spec is closed
    When / is pressed and "same time" is typed
    Then "Two refunds at the same time" is selected and its spec is open
    And n selects the next node whose title holds the text, and Esc ends the search and keeps the selection

  @id:search-without-results @unit
  Scenario: A search that finds nothing says so
    When / is pressed and "zzz" is typed
    Then the search line reads «Sin resultados para “zzz”» and the selection does not move

  @id:narrow @unit
  Scenario Outline: Below 100 columns the tree and the detail take turns
    Given the map at 80 columns with "Partial refunds" selected, showing <shown>
    When <key> is pressed
    Then <result>

    Examples:
      | shown                      | key   | result                                                                                           |
      | the tree at the full width | Enter | its detail takes the full width, under a line with its path «billing › Partial refunds»        |
      | its detail                 | Esc   | the tree takes the full width again with "Partial refunds" selected                              |

  @id:before-and-now @unit
  Scenario: A changed scenario is read as before and now
    Given a scenario whose "Then" the plan changes
    When its detail is drawn at 160 columns and at 80 columns
    Then «Antes» with the old steps comes above «Ahora» with the new ones, each whole at both widths

  @id:diagrams-drawn @unit
  Scenario: Diagrams are drawn, not shown as text
    Given a scenario with a diagram whose flow goes from "Order" to "Refund"
    When its detail is drawn
    Then it shows a box "Order" and a box "Refund" joined by an arrow, and no line of Mermaid text

  @id:mockup-as-image @unit
  Scenario: A mockup is drawn as an image where the terminal can
    Given a scenario with the mockup "refund-sheet.png" of 1170×2532, in a terminal with graphics such as Ghostty, Kitty or iTerm2
    When its detail is drawn
    Then the line «▣ Mockup “refund-sheet.png” 1170×2532» is followed by the whole image, in the rows reserved for it

  @id:mockup-as-line @unit
  Scenario: Without graphics a mockup is a line that opens it
    Given the same scenario in a terminal without graphics
    When its detail is drawn
    Then it holds the line «▣ Mockup “refund-sheet.png” 1170×2532 · o la abre» and no picture made of coloured blocks
    And o opens the mockup in the Mac's image viewer

  @id:delivery-states @unit
  Scenario: A delivery's map shows each scenario's state in words
    Given the map of a final delivery with a scenario whose state is «sin verificar»
    When it is drawn with colours turned off
    Then the line of that scenario in the tree holds «sin verificar»
    And its detail holds the files that implement it and its tests

  @id:every-node-reachable @unit
  Scenario: Every node of a large map can be selected
    Given a map of 4 components with 12 specs, 60 scenarios and 4 decisions, with every spec and group open
    When j is pressed until the last node
    Then every node has been selected once, in the order of the tree

  @id:folded-in-the-card-pane @unit
  Scenario: The Inbox shows a plan card's specs folded
    Given the Inbox at 160 columns with that plan's card selected
    When its detail pane is drawn
    Then it shows the plan's text, then «Specs» with the summary line and one line per component and per spec with its mark and its word
    And it shows no scenario and no step, and a line «⏎ abre las specs»

  @id:captures @look
  Scenario: The map reads well in a real terminal
    Evidence: docs/captures/tui-specs-map/*.png
    Criteria: every change and every state in the captures says its word beside its mark
    Criteria: no text is cut off or overlaps, at 160 and at 80 columns
    Criteria: a changed scenario can be understood from its capture alone: what it said before and what it says now
    Given the terminal in a tmux session of the sandbox with an invented Probata project, in Spanish and in English, at 160 and at 80 columns
    When the plan card, its map (summary, component, spec, changed scenario), the requested changes, a change of specs and a final delivery are captured
    Then every change and every state in the captures says its word beside its mark
    And no text is cut off or overlaps, at 160 and at 80 columns
    And a changed scenario can be understood from its capture alone: what it said before and what it says now
