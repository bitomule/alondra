@spec:task-specs-screen.navigation
@decision:spec-cards-open-on-their-summary
@decision:tui-images/one-image-path-in-the-tui
Feature: The terminal draws the map of a task's specs and moves through it
  The terminal draws the map as the daemon sends it: a header with the stage, the summary line, the
  tree on the left and the detail of the selected node on the right. Every change and every state
  has its word, never only a colour. Every node can be selected. Moving through the map asks the
  daemon for nothing; only an action does.

  Background:
    Given the map of a plan that waits, in Spanish, with the component "billing", whose spec "Partial refunds" is new and has 3 new scenarios, one of them "Two refunds at the same time"

  @id:announces-the-map @bazel
  Scenario: The terminal says that it draws the map of Probata projects
    Given a daemon that supports "probata_map"
    When the terminal asks for the view of a card
    Then its request announces "probata_map" and does not announce "spec_map"

  @id:layout @bazel
  Scenario: The map at 160 columns
    When it is drawn at 160 columns
    Then its header reads «Plan por aprobar» and the summary line is under it
    And the left column holds «Resumen», «COMPONENTES», «DECISIONES» and «ARCHIVOS» with their nodes, and the right column holds the detail of the selected node
    And the keys row lists the keys to move and every action of the selected node with the key the daemon gives it

  @id:marks-with-words @bazel
  Scenario: Every line of the tree says how its node changed in words
    When it is drawn with colours turned off
    Then the line of "Partial refunds" holds the mark "+" and the word «nueva»

  @id:moving-asks-nothing @bazel
  Scenario: Moving through the map sends nothing to the daemon
    When every node is selected in turn with j and k, specs are opened with l and Enter and closed with h, and a search is made with /
    Then the terminal sends 0 requests to the daemon, and the detail always shows the selected node

  @id:open-and-close @bazel
  Scenario Outline: Specs open and close in the tree
    Given <before>
    When <key> is pressed
    Then <after>

    Examples:
      | before                                                    | key | after                                                                    |
      | "Partial refunds" is selected and closed                  | l   | its 3 scenarios are listed under it and the spec is still selected       |
      | the first scenario of "Partial refunds", open, is selected | h   | "Partial refunds" is selected, still open                                |
      | "Partial refunds" is selected and open                    | h   | "Partial refunds" is closed and still selected                           |

  @id:selection-survives-a-new-map @bazel
  Scenario Outline: The selection survives a new version of the map
    Given "Two refunds at the same time" is selected and the user opened the spec "Refunds"
    When a new version of the map arrives in which <change>
    Then <selected> is selected and "Refunds" is still open

    Examples:
      | change                                    | selected                       |
      | that scenario is still there              | "Two refunds at the same time" |
      | that scenario is gone                     | its spec "Partial refunds"     |
      | the spec "Partial refunds" is gone too    | its component "billing"        |

  @id:search @bazel
  Scenario: The search finds a node by its title
    Given every spec is closed
    When / is pressed and "same time" is typed
    Then "Two refunds at the same time" is selected and its spec is open
    And n selects the next node whose title holds the text, and Esc ends the search and keeps the selection

  @id:search-without-results @bazel
  Scenario: A search that finds nothing says so
    When / is pressed and "zzz" is typed
    Then the search line reads «Sin resultados para “zzz”» and the selection does not move

  @id:narrow @bazel
  Scenario Outline: Below 100 columns the tree and the detail take turns
    Given the map at 80 columns with "Partial refunds" selected, showing <shown>
    When <key> is pressed
    Then <result>

    Examples:
      | shown                      | key   | result                                                                                           |
      | the tree at the full width | Enter | its detail takes the full width, under a line with its path «billing › Partial refunds»        |
      | its detail                 | Esc   | the tree takes the full width again with "Partial refunds" selected                              |

  @id:before-and-now @bazel
  Scenario: A changed scenario is read as before and now
    Given a scenario whose "Then" the plan changes
    When its detail is drawn at 160 columns and at 80 columns
    Then «Antes» with the old steps comes above «Ahora» with the new ones, each whole at both widths

  @id:diagrams-drawn @bazel
  Scenario: Diagrams are drawn, not shown as text
    Given a scenario with a diagram whose flow goes from "Order" to "Refund"
    When its detail is drawn
    Then it shows a box "Order" and a box "Refund" joined by an arrow, and no line of Mermaid text

  @id:mockup-as-image @bazel
  Scenario: A mockup is drawn as an image where the terminal can
    Given a scenario with the mockup "refund-sheet.png" of 1170×2532, in a terminal with graphics such as Ghostty, Kitty or iTerm2
    When its detail is drawn
    Then the line «▣ Mockup “refund-sheet.png” 1170×2532» is followed by the whole image, in the rows reserved for it

  @id:mockup-as-line @bazel
  Scenario: Without graphics a mockup is a line that opens it
    Given the same scenario in a terminal without graphics
    When its detail is drawn
    Then it holds the line «▣ Mockup “refund-sheet.png” 1170×2532 · o la abre» and no picture made of coloured blocks
    And o opens the mockup in the Mac's image viewer

  @id:delivery-states @bazel
  Scenario: A delivery's map shows each scenario's state in words
    Given the map of a final delivery with a scenario whose state is «sin verificar»
    When it is drawn with colours turned off
    Then the line of that scenario in the tree holds «sin verificar»
    And its detail holds the files that implement it and its tests

  @id:every-node-reachable @bazel
  Scenario: Every node of a large map can be selected
    Given a map of 4 components with 12 specs, 60 scenarios and 4 decisions, with every spec and group open
    When j is pressed until the last node
    Then every node has been selected once, in the order of the tree

  @id:folded-in-the-card-pane @bazel
  Scenario: The Inbox shows a plan card's specs as its summary
    Given the Inbox at 160 columns with that plan's card selected
    When its detail pane is drawn
    Then it shows the plan's text, then «Specs» with the count line and the summary
    And it shows no scenario and no step, and the button to the specs

  @id:diff-tab @bazel
  Scenario: A changed spec has a Diff tab beside its detail
    Given the spec "Refunds" is selected, whose map holds a diff with an added, a removed, an unchanged line and a gap, at 160 columns
    When its detail is drawn
    Then above it are the tabs «Spec» and «Diff», with «Spec» on screen
    And Tab shows the diff in its place, each added line starting with "+", each removed one with "−", each unchanged one with a space and the gap as "⋯", also with colours turned off and with the indentation of each line kept
    And Tab again shows the detail, and neither press sends anything to the daemon
    And a line wider than the pane goes on in the next row with its symbol repeated
    And a node without a diff has no tabs and the keys row lists no Tab
    And below 100 columns the tabs appear once its detail is on screen

  @id:walks-the-rest-of-the-project @bazel
  Scenario: The rest of the project is walked like the rest of the map
    Given a map whose last group is «Resto del proyecto», closed, with the component "shipping", closed, holding "Parcels" with "2 escenarios"
    When the group is opened with l, then "shipping" with l
    Then "Parcels" is listed with "2 escenarios" and the word «sin cambios», can be selected, and has no scenario under it

  @id:plan-card-in-terminal @bazel
  Scenario: A plan card in the terminal says its plan above its buttons
    Given the Inbox at 160 columns with a plan card of a task that waits for approval, titled with the name of its task, whose plan has context and points and whose specs have a summary
    When the card is drawn in the detail and opened with Enter
    Then both show the context and the points of the plan, then the count line of the specs, the headline, the before and after table and why, before «Ver las specs» is pressed
    And the name of the task is not on the line under the title
    And no line says «Bloquea a» followed by the name of the task

  @id:no-blind-approval-in-terminal @bazel
  Scenario: A plan card with no approval cannot be approved from the terminal
    Given a plan card the daemon sends without "Approve", with "Request changes"
    When it is drawn in the Inbox and opened with Enter
    Then neither the card nor the keys row lists «Aprobar»
    And pressing 1 sends no approval

  @id:captures @capture
  Scenario: The map reads well in a real terminal
    Evidence: docs/captures/tui-specs-map/*.png
    Criteria: every change and every state in the captures says its word beside its mark
    Criteria: no text is cut off or overlaps, at 160 and at 80 columns
    Criteria: a changed scenario can be understood from its capture alone: what it said before and what it says now
    Given the terminal in a tmux session of the sandbox with an invented Probata project, in Spanish and in English, at 160 and at 80 columns
    When the plan card, its map (summary, component, spec, changed scenario), the requested changes, a change of specs, a final delivery, the diff of a changed spec and the rest of the project are captured
    Then every change and every state in the captures says its word beside its mark
    And no text is cut off or overlaps, at 160 and at 80 columns
    And a changed scenario can be understood from its capture alone: what it said before and what it says now
