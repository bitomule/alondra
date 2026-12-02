@spec:task-specs-screen.navigation
@decision:specs-open-as-one-map
@decision:one-image-path-in-the-tui
@mockup:mockups/tui-summary.png
Feature: The terminal draws the map of a task's specs and moves through it
  The terminal announces that it draws the map and draws it as the daemon builds it: a header with
  the stage, the summary line, the tree of components, specs and scenarios on the left and the
  detail of the selected node on the right, each node with its mark and its word. Every node can be
  selected. Moving through the map never asks the daemon for anything; only an action does. The
  plan card shows the same map folded in the Inbox, and its button "Edit the specs" opens the map
  itself, so there is no separate list of what to edit.

  @id:announces-the-map
  Scenario: The terminal announces that it draws the map
    Given the TUI connected to a daemon that supports "spec_map"
    When it asks for the view of a card
    Then its request announces "spec_map" among its capabilities

  @id:layout
  Scenario: The map at 160 columns
    Given a plan waiting for approval with the level "light" whose proposal touches "billing" and "ledger", opened on its tab "Specs" at 160 columns in Spanish
    When the screen is drawn
    Then its header reads «Plan por aprobar · Ligero» and its summary line «2 componentes · 3 specs · 5 escenarios: 4 nuevos, 1 cambiado · 1 decisión · 1 diagrama · 1 mockup»
    And the left column holds «Resumen», then «COMPONENTES» with «billing» and «ledger», «DECISIONES» and «REFERENCIA», and the right column holds the detail of «Resumen»
    And the keys row lists the keys to move and every action of the selected node with the key the daemon gives it

  @id:marks-with-words
  Scenario: Every line of the tree says how its node changed in words
    Given the same map drawn with colours turned off
    When the line of the spec "Partial refunds" is read
    Then it holds the mark "+", the word «nueva» and «3» scenarios, as it does with colours on

  @id:moving-asks-nothing
  Scenario: Moving through the map sends nothing to the daemon
    Given the map of a plan with 20 nodes opened on its tab "Specs"
    When every node is selected in turn with j and k, specs are opened with l and Enter and closed with h, a search is made with /, and Tab is pressed twice
    Then the TUI sends 0 requests to the daemon, and the detail always shows the selected node

  @id:open-and-close
  Scenario: Specs open and close in the tree
    Given the map of a plan where every spec starts closed and "Partial refunds" is selected
    When l is pressed
    Then its 3 scenarios are listed under it and the spec is still the selected node
    When j is pressed and then h
    Then "Partial refunds" is selected again, still open
    When h is pressed again
    Then "Partial refunds" is closed

  @id:selection-survives-a-new-map
  Scenario Outline: The selection survives a new version of the map
    Given the map with the scenario "Two refunds at the same time" selected and the spec "Refunds" opened by the user
    When a new version of the map arrives in which <change>
    Then <selected> is selected and "Refunds" is still open

    Examples:
      | change                                       | selected                       |
      | the scenario is still there                  | "Two refunds at the same time" |
      | the scenario was taken out of the plan       | its spec "Partial refunds"     |
      | the spec "Partial refunds" was taken out too | its component "billing"        |

  @id:search
  Scenario: / finds a node by its title
    Given the map of a plan where every spec starts closed
    When / is pressed and "same time" is typed
    Then the scenario "Two refunds at the same time" is selected and its spec is open
    And n selects the next node whose title holds the text, and Esc ends the search keeping the selection
    When / is pressed and "zzz" is typed
    Then the search line reads «Sin resultados para “zzz”» and the selection does not move

  @id:narrow @mockup:mockups/tui-narrow.png
  Scenario: Below 100 columns the tree and the detail take turns
    Given the same map at 80 columns
    When it is drawn
    Then only the tree is shown, at the full width
    When Enter is pressed on "Partial refunds"
    Then its detail is shown at the full width, under a line with its path «billing › Partial refunds»
    When Esc is pressed
    Then the tree is shown again with "Partial refunds" selected

  @id:diagrams-drawn
  Scenario: Diagrams are drawn, not shown as text
    Given the summary of a map whose dependency diagram goes from "billing" to "ledger"
    When its detail is drawn
    Then it shows a box "billing" and a box "ledger" joined by an arrow, and no line of Mermaid text

  @id:mockup-as-image @mockup:mockups/tui-scenario.png
  Scenario: A mockup is drawn as an image where the terminal can
    Given the scenario "Part of an order" that cites the mockup "Refund sheet" of 1170×2532, in a terminal with graphics such as Ghostty, Kitty or iTerm2
    When its detail is drawn
    Then the line «▣ Mockup “Refund sheet” 1170×2532» is followed by the image, drawn whole in the rows reserved for it through the terminal's one piece for images

  @id:mockup-as-line
  Scenario: Without graphics a mockup is a line that opens it
    Given the same scenario in a terminal without graphics
    When its detail is drawn
    Then it holds the line «▣ Mockup “Refund sheet” 1170×2532 · o la abre» and no picture made of coloured blocks
    When o is pressed
    Then the mockup opens in the Mac's image viewer

  @id:delivery-states @mockup:mockups/tui-delivery.png
  Scenario: A delivery's map shows each scenario's state in words
    Given a final delivery that validated 6 scenarios, 1 of them not validated, opened on its tab "Specs"
    When the screen is drawn
    Then the line of that scenario holds "!" and «sin validar» and comes first in its spec, as the daemon orders it
    And its detail holds its checks, its tests and its judgments, the judgments labelled as such

  @id:every-node-reachable
  Scenario: Every node of a large map can be selected
    Given a plan whose proposal touches 4 components with 12 specs, 60 scenarios, 6 diagrams, 5 mockups and 4 decisions
    When j is pressed until the last node
    Then every node of the map has been selected once, in the order of the tree
    And the screen holds no list «Elegir qué editar» and the keys row offers no f

  @id:edit-button-opens-the-map
  Scenario: "Edit the specs" opens the map
    Given the Inbox with a plan card selected whose plan waits with proposed specs
    When the key of its button «Editar las specs» is pressed
    Then the map of the proposal opens with «Resumen» selected, as Enter opens it

  @id:folded-in-the-card-pane
  Scenario: The Inbox shows a plan card's specs folded
    Given the Inbox at 160 columns with the same plan card selected
    When its detail pane is drawn
    Then it shows the plan's text and points, then «Specs» with the summary line and one line per component and per spec with its mark and its word
    And it shows no scenario and no step, and a line «⏎ abre las specs»

  @id:actions-from-nodes
  Scenario Outline: The actions of a node work from the map
    Given the map of a plan that waits, with <node> selected
    When <key> is pressed
    Then <result>

    Examples:
      | node                                        | key | result                                                                                                                        |
      | the scenario "Two refunds at the same time" | x   | the daemon's question «¿Quitar “Two refunds at the same time” del plan?» is shown, and confirming it sends the action once |
      | the spec "Partial refunds"                  | a   | a menu offers «Un escenario», «Un diagrama» and «Un mockup»                                                                  |
      | «Resumen»                                   | N   | a menu offers «Ninguno», «Ligero» and «Completo» with «Ligero» marked as the current level                                    |

  @id:read-only-once-approved
  Scenario: Once the plan is approved the map only reads
    Given the map of a task whose plan was approved, with the spec "Partial refunds" selected
    When the keys row is drawn
    Then it lists the keys to move and none of «e editar», «a añadir», «x quitar» or «N nivel»

  @id:captures @judged:capture @evidence:docs/captures/tui-specs-map/*.png
  Scenario: The map in a real terminal, before and after
    Given the TUI in a tmux session of the sandbox, in Spanish and in English, at 160 and at 80 columns, with a plan as large as one that touches 4 components and more than 100 nodes
    When the plan card, its map (summary, component, spec, changed scenario), the editor of a scenario, the requested changes, a final delivery, a change to approved specs and a plan of a project without specs are captured before and after this change
    Then every node can be read and reached, no text is cut or overlapped, every change says its mark and its word, and the project without specs looks as it did before
