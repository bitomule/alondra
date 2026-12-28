@spec:task-specs-screen.map
@decision:spec-cards-open-on-their-summary
@decision:kept-components/a-task-keeps-the-components-its-specs-touch
Feature: A task's specs are one map, from its components to its scenarios
  The daemon builds the specs of a task as one map that every client draws: a summary, then the
  components the specs touch, each with its boundary and all its specs, each spec with its
  scenarios, then the decisions, the reference prose and the rest of the project. Every node says
  how it changed against what the project had with a mark (+ new, ~ changed, − removed,
  · unchanged) and a word, never by colour alone; once the work is delivered each scenario also says
  its state. The daemon decides every count, word, mark, state, order, selection and what each node
  allows; the clients only draw the map and move through it.

  @id:summary @unit
  Scenario: The summary says what the specs change
    Given a plan that waits for approval with the level "light", whose proposal adds "billing.partial" with 3 scenarios, changes 1 of the 2 scenarios of "billing.refunds", adds 1 scenario to "ledger.balances", and adds the decision "refund-what-is-left", 1 diagram and 1 mockup
    When the view "task_specs:<task>" is built for a client that announces "spec_map"
    Then the stage of its map reads "Plan waiting for approval · Light" in English and «Plan por aprobar · Ligero» in Spanish
    And its summary reads "2 components · 3 specs · 5 scenarios: 4 new, 1 changed · 1 decision · 1 diagram · 1 mockup" in English and «2 componentes · 3 specs · 5 escenarios: 4 nuevos, 1 cambiado · 1 decisión · 1 diagrama · 1 mockup» in Spanish
    And its first node is "Summary" in English and «Resumen» in Spanish

  @id:summary-first @unit
  Scenario Outline: The specs of a plan show the author's summary at the top
    Given a plan that waits for approval in a project of <engine>, whose specs have a summary with a headline, a before and after block, a Mermaid diagram and a why
    When its map is built
    Then the node "Summary" holds, before its components, the headline, the table, the diagram and the why, the same text the plan's card opens with
    And the map of a plan stored with no summary has the node "Summary" it had before

    Examples:
      | engine              |
      | Probata             |
      | the previous engine |

  @id:opens-on-the-first-change @unit
  Scenario Outline: The map opens on the summary of a plan or on the first thing that changes
    Given the map of <map>
    When it is built
    Then the selected node is <selected>, and every node above it starts open

    Examples:
      | map                                                                                       | selected                         |
      | a plan that waits, whose specs have a summary                                             | "Summary"                        |
      | a plan that waits, stored with no summary, whose first change in tree order is a scenario | that scenario                    |
      | a plan that waits, stored with no summary, that only adds a decision                      | that decision                    |
      | the approved specs of a task, whose first change in tree order is a scenario              | that scenario                    |
      | a delivery with a scenario not validated after a validated one                            | the first scenario not validated |
      | a delivery with every scenario validated                                                  | the first scenario that changes  |
      | a plan that changes nothing the map draws                                                 | "Summary"                        |

  @id:rest-of-the-project @unit
  Scenario Outline: The components the task does not touch are listed apart
    Given a project of <engine> whose proposal touches "billing", and which also has "shipping" with the specs "Parcels" of 2 scenarios and "Returns" of 1
    When its map is built for the plan that waits, and later for its approved specs and its delivery
    Then the last group is "Rest of the project" in English and «Resto del proyecto» in Spanish, closed, with "shipping" closed, holding "Parcels" with "2 scenarios" and "Returns" with "1 scenario", all marked unchanged and without scenario nodes
    And what the summary counts does not include them
    And it is read from what Alondra kept when the specs were proposed, also once the worktree is gone

    Examples:
      | engine              |
      | Probata             |
      | the previous engine |

  @id:rest-stored-before @unit
  Scenario: Specs proposed before the rest was kept have no such group
    Given specs proposed by a version of Alondra that did not keep the other components
    When their map is built
    Then it holds no group "Rest of the project"

  @id:diff @unit
  Scenario Outline: A changed spec holds the diff of its file
    Given a spec whose feature file <change>
    When its node is built
    Then it holds a diff labelled "Diff": <lines>

    Examples:
      | change                               | lines                                                                                          |
      | changes one step in the middle       | the old line marked "−" and the new one "+", with up to 3 unchanged lines before and after     |
      | changes two lines 20 lines apart     | two groups of lines with a separator between them                                              |
      | changes two lines 4 lines apart      | one group of lines                                                                             |
      | is new                               | every line marked "+"                                                                          |
      | is removed                           | every line marked "−"                                                                          |

  @id:no-diff-without-change @unit
  Scenario: A spec that does not change holds no diff
    Given a spec whose file the proposal does not change
    When its node is built
    Then it holds no diff

  @id:summary-components @unit
  Scenario: The summary names each touched component and draws what it depends on
    Given the same plan, whose kept components are "billing", owning "src/billing/**" with 4 specs and depending on "ledger", and "ledger", owning "src/ledger/**" with 3 specs and depending on nothing
    When the node "Summary" of its map is built
    Then it holds one line per component: "billing" with "src/billing/**" and "2 of its 4 specs change", and "ledger" with "src/ledger/**" and "1 of its 3 specs change"
    And it holds a Mermaid flowchart with the boxes "billing" and "ledger" and one arrow from "billing" to "ledger"

  @id:tree @unit
  Scenario: The map lists its nodes in a fixed order
    Assets: specs/task-specs-screen/mockups/tui-narrow.png
    Given the same plan, which also changes the reference section "How refunds work"
    When its map is built
    Then its nodes are, in order: "Summary"; the group "Components" with "billing" holding "Partial refunds" and "Refunds", and "ledger" holding "Balances"; the group "Decisions" with "A refund never exceeds what is left of its order"; the group "Reference" with "How refunds work"
    And components follow the order of their identifiers, and inside one the specs the plan changes come first in the order of their identifiers, then the ones it does not change
    And each spec node holds its scenarios in the order of its feature file

  @id:marks @unit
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

  @id:starts-open @unit
  Scenario Outline: What starts open
    Given the map of <map>
    When it is built
    Then every component it touches starts open, the groups "Decisions" and "Reference" start open, and <specs>

    Examples:
      | map                                                                   | specs                                                     |
      | a plan with 3 specs                                                   | only the spec of the selected node starts open            |
      | a delivery whose only scenario not validated is in "billing.partial"  | only "billing.partial" starts open, the others closed     |

  @id:component-node @unit
  Scenario: A component shows its boundary, all its specs and what it depends on
    Assets: specs/task-specs-screen/mockups/tui-component.png
    Given the kept component "billing" that owns "src/billing/**", regenerates "src/billing/src/**", depends on "ledger" and runs the suite "unit" with "bazelisk test //src/billing:test", whose specs the plan does not touch are "Refund receipts" with 4 scenarios and "Refund reports" with 2
    When its node is built
    Then it holds "Owns" "src/billing/**", "Regenerates" "src/billing/src/**", "Depends on" "ledger" and "Suites" "unit · bazelisk test //src/billing:test", and the words "boundary unchanged" in English and «frontera sin cambios» in Spanish
    And it lists "Partial refunds" and "Refunds" with their marks, then "Refund receipts" with "4 scenarios" and "Refund reports" with "2 scenarios", both marked "unchanged" and without steps
    And it holds a Mermaid flowchart with one arrow from "billing" to "ledger"
    And its line in the tree says "2 of 4 specs" in English and «2 de 4 specs» in Spanish

  @id:changed-boundary @unit
  Scenario: A boundary the plan changes says what it adds
    Given a plan that adds "specs/ledger/**" to the data of the boundary of "billing"
    When the node "billing" is built
    Then it holds "Stored data" "specs/ledger/**" marked "added", and the words "boundary changed" in English and «frontera cambiada» in Spanish

  @id:boundary-not-kept @unit
  Scenario: A task proposed before components were kept
    Given a task with approved specs of the component "billing" and no kept components
    When its map is built
    Then the node "billing" holds the notice "This task did not keep this component's boundary" in English and «Esta tarea no guardó la frontera de este componente» in Spanish
    And it lists only the specs of the task

  @id:spec-node @unit
  Scenario: A spec shows its explanation, what it rests on, its diagrams and its scenarios
    Assets: specs/task-specs-screen/mockups/tui-spec.png
    Given the proposed spec "billing.partial" that cites the decision "refund-what-is-left" and the diagram "refund-flow.mmd", whose 3 scenarios are new and whose first scenario cites a mockup, and a proposed reference section "How a partial refund works" that explains it
    When its node is built
    Then it holds its title "Partial refunds", its identifier, the word "new", its explanation, the decision by its title with the word "proposed", the reference section by its title, and the diagram as its Mermaid text marked "new"
    And it holds one line per scenario with its title, its kind "test" and its mark, the first one with "1 mockup"

  @id:scenario-node @unit
  Scenario: A changed scenario shows the steps it removes and adds
    Assets: specs/task-specs-screen/mockups/tui-scenario.png
    Given a plan that changes the step "Then the customer receives 30 EUR" of the scenario "billing.refunds/full" into "Then the customer receives 30 EUR and the sheet says \"Refunded\"" followed by "And nothing is left to refund"
    When its node is built
    Then its lane "Then" holds "the customer receives 30 EUR" marked "removed", then the two new steps marked "added"
    And its steps "a paid order of 30 EUR" and "the order is refunded" carry no mark
    And it holds its kind "test", the word "changed" and the title "Refunds" of its spec

  @id:validated-states @unit
  Scenario: Once delivered, each scenario says its state
    Assets: specs/task-specs-screen/mockups/tui-delivery.png
    Given a task whose final delivery validated 6 scenarios on the commit "0123456": 4 by a test, 1 by a judgment, and 1 whose test failed
    When its map is built
    Then its summary reads "6 scenarios: 4 validated · 1 by judgment · 1 not validated · on the commit 0123456" in English and «6 escenarios: 4 validados · 1 por juicio · 1 sin validar · en el commit 0123456» in Spanish
    And each scenario node holds the state, checks, tests and judgments the delivery card shows for it, a judgment always labelled as one
    And each spec and component node holds how many of its scenarios are in each state, and lists the scenarios not validated first

  @id:reference-as-prose @unit
  Scenario: Reference prose reads as text
    Given a plan that changes the section "How refunds work" of "docs/reference/billing.md", which explains "billing.refunds"
    When its node is built
    Then it holds the section's text as Markdown marked "changed", and a link to the node of the spec "Refunds" it explains
    And it holds no part of the file in a code block

  @id:settings-unreadable @unit
  Scenario: A project whose settings cannot be read says so first
    Given a plan whose project's "alondra.toml" cannot be read
    When its map is built
    Then the node "Summary" first holds the warning "Fix this before approving the plan." followed by the problem the spec engine reported
    And the stage reads "Plan waiting for approval · cannot be approved yet" in English and «Plan por aprobar · aún no se puede aprobar» in Spanish

  @id:only-for-clients-that-draw-it @unit
  Scenario: A client that does not announce the map gets the screen it got before
    Given a task whose plan waits for approval with proposed specs
    When the view "task_specs:<task>" is built for a client that does not announce "spec_map"
    Then it holds no map, and the same sections it held before this change: the level, the list of what to edit, the spec sheets and the decision sheets

  @id:dependency-marks @unit
  Scenario: The dependency diagrams mark what the plan adds and removes
    Given a plan whose proposed boundary of "billing" depends on "ledger" and "payments", where the boundary before depended on "ledger" and "orders"
    When the nodes "Summary" and "billing" of its map are built
    Then each holds a Mermaid flowchart with the boxes "billing", "ledger", "orders" and "payments"
    And its arrow from "billing" to "payments" is labelled "+" and its arrow from "billing" to "orders" is labelled "−"
    And its arrow from "billing" to "ledger" has no label and no box is marked

  @id:dependency-marks-edges @unit
  Scenario Outline: Every dependency of the plan is marked, also when none is left
    Given a plan that <change>
    When the node "billing" of its map is built
    Then its dependency diagram has one arrow from "billing" to "ledger" labelled "<label>"

    Examples:
      | change                                                    | label |
      | adds the component "billing", which depends on "ledger"   | +     |
      | removes "ledger", the only dependency of "billing"        | −     |
