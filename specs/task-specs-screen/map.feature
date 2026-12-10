@spec:task-specs-screen.map
@decision:specs-open-as-one-map
@decision:a-task-keeps-the-components-its-specs-touch
@diagram:map-levels.mmd
@mockup:mockups/tui-summary.png
Feature: A task's specs are one map, from its components to its scenarios
  The daemon builds the specs of a task as one map that every client draws: a summary, then the
  components the specs touch, each with its boundary and all its specs, each spec with its
  scenarios, then the decisions and the reference prose. Every node says how it changed against
  what the project had with a mark (+ new, ~ changed, − removed, · unchanged) and a word, never by
  colour alone; once the work is delivered each scenario also says its state. The daemon decides
  every count, word, mark, state, order and what each node allows; the clients only draw the
  map and move through it.

  @id:summary
  Scenario: The summary says what the specs change
    Given a plan that waits for approval with the level "light", whose proposal adds "billing.partial" with 3 scenarios, changes 1 of the 2 scenarios of "billing.refunds", adds 1 scenario to "ledger.balances", and adds the decision "refund-what-is-left", 1 diagram and 1 mockup
    When the view "task_specs:<task>" is built for a client that announces "spec_map"
    Then the stage of its map reads "Plan waiting for approval · Light" in English and «Plan por aprobar · Ligero» in Spanish
    And its summary reads "2 components · 3 specs · 5 scenarios: 4 new, 1 changed · 1 decision · 1 diagram · 1 mockup" in English and «2 componentes · 3 specs · 5 escenarios: 4 nuevos, 1 cambiado · 1 decisión · 1 diagrama · 1 mockup» in Spanish
    And its first node is "Summary" in English and «Resumen» in Spanish, and it is the selected one

  @id:summary-components
  Scenario: The summary names each touched component and draws what it depends on
    Given the same plan, whose kept components are "billing", owning "src/billing/**" with 4 specs and depending on "ledger", and "ledger", owning "src/ledger/**" with 3 specs and depending on nothing
    When the node "Summary" of its map is built
    Then it holds one line per component: "billing" with "src/billing/**" and "2 of its 4 specs change", and "ledger" with "src/ledger/**" and "1 of its 3 specs change"
    And it holds a Mermaid flowchart with the boxes "billing" and "ledger" and one arrow from "billing" to "ledger"

  @id:tree @mockup:mockups/tui-narrow.png
  Scenario: The map lists its nodes in a fixed order
    Given the same plan, which also changes the reference section "How refunds work"
    When its map is built
    Then its nodes are, in order: "Summary"; the group "Components" with "billing" holding "Partial refunds" and "Refunds", and "ledger" holding "Balances"; the group "Decisions" with "A refund never exceeds what is left of its order"; the group "Reference" with "How refunds work"
    And components follow the order of their identifiers, and inside one the specs the plan changes come first in the order of their identifiers, then the ones it does not change
    And each spec node holds its scenarios in the order of its feature file

  @id:marks
  Scenario Outline: A spec says how it changed with a mark and a word
    Given a spec the plan <change>
    When its node is built
    Then it holds the mark "<mark>" and the word "<english>" in English and «<spanish>» in Spanish

    Examples:
      | change         | mark | english   | spanish     |
      | adds           | +    | new       | nueva       |
      | changes        | ~    | changed   | cambiada    |
      | removes        | −    | removed   | eliminada   |
      | does not touch | ·    | unchanged | sin cambios |

  @id:starts-open
  Scenario Outline: What starts open
    Given the map of <map>
    When it is built
    Then every component starts open, the groups "Decisions" and "Reference" start open, and <specs>

    Examples:
      | map                                                                   | specs                                                 |
      | a plan with 3 specs                                                   | every spec starts closed                              |
      | a delivery whose only scenario not validated is in "billing.partial"  | only "billing.partial" starts open, the others closed |

  @id:component-node @mockup:mockups/tui-component.png
  Scenario: A component shows its boundary, all its specs and what it depends on
    Given the kept component "billing" that owns "src/billing/**", regenerates "src/billing/src/**", depends on "ledger" and runs the suite "unit" with "bazelisk test //src/billing:test", whose specs the plan does not touch are "Refund receipts" with 4 scenarios and "Refund reports" with 2
    When its node is built
    Then it holds "Owns" "src/billing/**", "Regenerates" "src/billing/src/**", "Depends on" "ledger" and "Suites" "unit · bazelisk test //src/billing:test", and the words "boundary unchanged" in English and «frontera sin cambios» in Spanish
    And it lists "Partial refunds" and "Refunds" with their marks, then "Refund receipts" with "4 scenarios" and "Refund reports" with "2 scenarios", both marked "unchanged" and without steps
    And it holds a Mermaid flowchart with one arrow from "billing" to "ledger"
    And its line in the tree says "2 of 4 specs" in English and «2 de 4 specs» in Spanish

  @id:changed-boundary
  Scenario: A boundary the plan changes says what it adds
    Given a plan that adds "specs/ledger/**" to the data of the boundary of "billing"
    When the node "billing" is built
    Then it holds "Stored data" "specs/ledger/**" marked "added", and the words "boundary changed" in English and «frontera cambiada» in Spanish

  @id:boundary-not-kept
  Scenario: A task proposed before components were kept
    Given a task with approved specs of the component "billing" and no kept components
    When its map is built
    Then the node "billing" holds the notice "This task did not keep this component's boundary" in English and «Esta tarea no guardó la frontera de este componente» in Spanish
    And it lists only the specs of the task

  @id:spec-node @mockup:mockups/tui-spec.png
  Scenario: A spec shows its explanation, what it rests on, its diagrams and its scenarios
    Given the proposed spec "billing.partial" that cites the decision "refund-what-is-left" and the diagram "refund-flow.mmd", whose 3 scenarios are new and whose first scenario cites a mockup, and a proposed reference section "How a partial refund works" that explains it
    When its node is built
    Then it holds its title "Partial refunds", its identifier, the word "new", its explanation, the decision by its title with the word "proposed", the reference section by its title, and the diagram as its Mermaid text marked "new"
    And it holds one line per scenario with its title, its kind "test" and its mark, the first one with "1 mockup"

  @id:scenario-node @mockup:mockups/tui-scenario.png
  Scenario: A changed scenario shows the steps it removes and adds
    Given a plan that changes the step "Then the customer receives 30 EUR" of the scenario "billing.refunds/full" into "Then the customer receives 30 EUR and the sheet says \"Refunded\"" followed by "And nothing is left to refund"
    When its node is built
    Then its lane "Then" holds "the customer receives 30 EUR" marked "removed", then the two new steps marked "added"
    And its steps "a paid order of 30 EUR" and "the order is refunded" carry no mark
    And it holds its kind "test", the word "changed" and the title "Refunds" of its spec

  @id:validated-states @mockup:mockups/tui-delivery.png
  Scenario: Once delivered, each scenario says its state
    Given a task whose final delivery validated 6 scenarios on the commit "0123456": 4 by a test, 1 by a judgment, and 1 whose test failed
    When its map is built
    Then its summary reads "6 scenarios: 4 validated · 1 by judgment · 1 not validated · on the commit 0123456" in English and «6 escenarios: 4 validados · 1 por juicio · 1 sin validar · en el commit 0123456» in Spanish
    And each scenario node, once its spec is opened, holds the state, checks, tests and judgments the delivery card shows for it, a judgment always labelled as one
    And each spec and component node holds how many of its scenarios are in each state, and lists the scenarios not validated first

  @id:delivered-specs-on-demand
  Scenario: A delivery's map holds one node per spec and brings the scenarios when a spec is opened
    Given a task whose final delivery validated 640 scenarios in 4 specs, 160 in each, each with a test
    When the view "card:<delivery card>" is built for a client that announces "spec_map"
    Then each spec node holds its title, its mark, its state, how many of its scenarios are in each state and a link to the view "delivery_spec:<delivery card>:<spec>"
    And the map holds no scenario node and no line that lists the scenarios of a spec
    And the whole view weighs less than 64 KiB

  @id:delivered-spec-opens
  Scenario: Opening a spec of a delivery brings its scenarios
    Given the same delivery
    When the view "delivery_spec:<delivery card>:<spec>" is built for a client that announces "spec_map"
    Then its map holds the node of the spec with its line for each scenario, and one node per scenario with the identifier the map held for it before, in the order the spec lists them
    And each of those scenario nodes holds the state, checks, tests and judgments of the delivery card, and the node of the spec is the selected one
    And for a client that does not announce "spec_map" the same view holds the spec sheet it held before, and no map

  @id:other-maps-hold-everything
  Scenario: The map of a plan, of approved specs or of a change holds every node
    Given a plan that waits for approval, the approved specs of a task and a change to them that waits for approval, each with scenarios
    When their maps are built for a client that announces "spec_map"
    Then each holds a node for every spec and every scenario, and no node holds a link to bring more of itself

  @id:reference-as-prose
  Scenario: Reference prose reads as text
    Given a plan that changes the section "How refunds work" of "docs/reference/billing.md", which explains "billing.refunds"
    When its node is built
    Then it holds the section's text as Markdown marked "changed", and a link to the node of the spec "Refunds" it explains
    And it holds no part of the file in a code block

  @id:settings-unreadable
  Scenario: A project whose settings cannot be read says so first
    Given a plan whose project's "alondra.toml" cannot be read
    When its map is built
    Then the node "Summary" first holds the warning "Fix this before approving the plan." followed by the problem the spec engine reported
    And the stage reads "Plan waiting for approval · cannot be approved yet" in English and «Plan por aprobar · aún no se puede aprobar» in Spanish

  @id:only-for-clients-that-draw-it
  Scenario: A client that does not announce the map gets the screen it got before
    Given a task whose plan waits for approval with proposed specs
    When the view "task_specs:<task>" is built for a client that does not announce "spec_map"
    Then it holds no map, and the same sections it held before this change: the level, the list of what to edit, the spec sheets and the decision sheets
