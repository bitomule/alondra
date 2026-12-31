@spec:task-specs-screen.diagrams
@decision:a-probata-map-holds-only-what-probata-reads
Feature: The map of a Probata project draws its specs as diagrams
  In a project whose specs Probata reads, the map of a task's specs also draws them: the tree of
  specs and scenarios of each component, each state machine, the components with what they depend on
  and what they ask of each other, what the change reopens in validation and, in a delivery, how many
  scenarios are validated. Alondra draws them from what Probata read when the specs were proposed or
  delivered, kept with the task, and says under each one that it is generated from the specs. A
  diagram an author cited in a spec is drawn as before, without that line.

  A diagram never hides anything: where it cannot be drawn whole, the same facts are read as a list.
  Probata puts no mark on a boundary or on a state, so they carry none; a change to one is read in the
  group of files.

  Background:
    Given a Probata project with the component "billing", which depends on "ledger"
    And "billing" has the spec "Refunds" with the scenarios "Refund in full", "Refund in part" and "Refund twice", and the spec "Receipts" with the scenarios "Receipt by email" and "Receipt on paper"
    And "billing" has the state machine "Order" with the states "placed" (initial), "paid" and "refunded" (final), and the events "pay" from "placed" to "paid" and "refund" from "paid" to "refunded" when "money is left"
    And "ledger" has the boundary "Entries" with the consumer "billing", the operation "post", the event "posted" and the data "entries"
    And a plan that waits, which adds to "billing" the spec "Partial refunds" with the scenario "Part of an order", changes "Refund in full" and removes "Refund in part"

  @id:generated @bazel
  Scenario Outline: A generated diagram says where it comes from
    Given "Part of an order" cites the diagram "specs/billing/refund-flow.mmd"
    When the plan's map is built in <language>
    Then every diagram Alondra generates holds the line "<line>"
    And the diagram "refund-flow.mmd" does not hold it

    Examples:
      | language | line                     |
      | English  | Generated from the specs |
      | Spanish  | Generado de las specs    |

  @id:spec-tree @bazel
  Scenario: A component draws its specs and scenarios with what changes
    When the node "billing" of the plan's map is built in English
    Then it holds a diagram with the box "billing" and an arrow from it to each of its specs, in the order of the tree: "~ Refunds", "· Receipts" and "+ Partial refunds"
    And an arrow goes from "Refunds" to each scenario that changes, "~ Refund in full · changed" and "− Refund in part · removed", and to one box "1 unchanged scenario"
    And an arrow goes from "Partial refunds" to "+ Part of an order · new"
    And "Receipts" has one arrow, to the box "2 unchanged scenarios"

  @id:machine-node @bazel
  Scenario: Each state machine is a node of its component
    When the plan's map is built
    Then "billing" holds the node "Order" after its specs, and that node holds a state diagram with the states "placed", "paid" and "refunded", which starts at "placed" and ends at "refunded"
    And its arrows are "pay" from "placed" to "paid" and "refund" with its condition "money is left" from "paid" to "refunded"
    And it holds one line per event with its transitions, such as "placed → paid"

  @id:machine-changes @bazel
  Scenario Outline: A state machine says which events change
    Given the plan also <change>
    When its map is built in English
    Then in the node "Order" the arrows and the line of <event> hold the mark "<mark>" and the word "<word>", and <before>
    And the node "Order" says "1 <word>" in the tree, the line of "billing" ends with "events: 1 <word>", and the summary line of the map holds "Events: 1 <word>"

    Examples:
      | change                                                    | event    | mark | word    | before                                                |
      | adds the event "cancel" from "placed" to "refunded"       | "cancel" | +    | new     | its line holds no "Before"                            |
      | changes "pay" so that it goes from "placed" to "refunded" | "pay"    | ~    | changed | its line holds "Before" with "placed → paid"          |
      | removes the event "refund"                                | "refund" | −    | removed | its line still holds the transition "paid → refunded" |

  @id:removed-machine @bazel
  Scenario: A state machine the plan removes is still drawn whole
    Given the plan also removes the state machine "Order"
    When its map is built in English
    Then the node "Order" holds the mark "−" and the word "removed", its 3 states, and its 2 events marked "removed"

  @id:machine-states @bazel
  Scenario: In a delivery each event says the state Probata gives it
    Given a final delivery where Probata gives the event "pay" the state "passed" with the test "tests/order_test.rs", and "refund" the state "not verified"
    When the map of the delivery's card is built in English
    Then in the node "Order" the line of "pay" says "passed" and its test, and the line of "refund" says "not verified"

  @id:components @bazel
  Scenario: The summary draws the components and what they ask of each other
    When the node "Summary" of the plan's map is built in English
    Then it holds a diagram with the boxes "billing" and "ledger", an arrow "depends on" from "billing" to "ledger", and an arrow "Entries: post, posted, entries" from "billing" to "ledger"
    And the node "billing" holds the same diagram, with only the arrows that leave or reach "billing"

  @id:boundary-and-state-without-mark @bazel
  Scenario: A boundary or a state that changes carries no mark, and its change is read in the files
    Given the plan also adds the operation "close" to the boundary "Entries", and adds to "Order" the final state "cancelled" with the event "cancel" from "placed"
    When its map is built in English
    Then the arrow of "Entries" and the boxes of "billing" and "ledger" in the diagram of components hold no mark and no word of change
    And in the diagram of "Order" the box "cancelled" holds no mark and no word of change
    And the group "Files" holds the file that declares "Entries" and the file that declares "Order", each with its changed lines

  @id:linked-components @bazel
  Scenario: Only what is linked to a touched component is drawn
    Given the untouched component "shipping" depends on "billing", the untouched component "search" is linked to neither, and "ledger" also names as a consumer "the accountant's program", outside the project
    When the node "Summary" of the plan's map is built
    Then its diagram of components holds "billing", "ledger" and "shipping", with an arrow from "shipping" to "billing", and it holds neither "search" nor "the accountant's program"

  @id:outside-consumer @bazel
  Scenario: A consumer outside the project is drawn as outside
    Given "billing" has the boundary "Refund requests" with the consumer "any shop", outside the project, and the operation "ask"
    When the node "billing" of the plan's map is built in English
    Then its diagram of components holds the box "any shop (outside the project)" and an arrow "Refund requests: ask" from it to "billing"

  @id:changed-dependency @bazel
  Scenario: A dependency the plan adds or removes is marked
    Given the plan makes "billing" depend on "mail" and no longer on "ledger"
    When the node "billing" of its map is built in English
    Then the arrow from "billing" to "mail" says "+ depends on · new" and the one to "ledger" says "− depends on · removed"

  @id:impact @bazel
  Scenario Outline: The summary says what the change validates again
    Given Probata says that <source> reopens the tests "tests/refund_test.rs" and "tests/order_test.rs", the review of "Refunds" against its scenarios, the judgment "tone" of an agent on "Refund in full" and the judgment "look" of a person on "Part of an order"
    When the node "Summary" of its map is built in English
    Then it holds a diagram "What has to be validated again" with an arrow from "This change" to each of "Tests", "Specs to review against their scenarios", "Judgments of an agent" and "Judgments of a person"
    And an arrow goes from "Tests" to each of those 2 files, from "Specs to review against their scenarios" to "Refunds", from "Judgments of an agent" to "Refund in full · tone", and from "Judgments of a person" to "Part of an order · look"

    Examples:
      | source                         |
      | the plan that waits            |
      | a change to the approved specs |
      | the final delivery             |

  @id:impact-part @bazel
  Scenario: The impact names only the kinds the change reopens
    Given Probata says that the plan reopens only the test "tests/refund_test.rs"
    When the node "Summary" of its map is built in English
    Then its diagram "What has to be validated again" holds "This change", "Tests" and "tests/refund_test.rs", and no other box

  @id:impact-none @bazel
  Scenario Outline: A change that reopens nothing says so
    Given Probata says that the plan reopens nothing
    When the node "Summary" of its map is built in <language>
    Then it holds the text "<text>" and no diagram of what has to be validated again

    Examples:
      | language | text                                          |
      | English  | This change reopens no validation             |
      | Spanish  | Este cambio no obliga a validar nada otra vez |

  @id:impact-unread @bazel
  Scenario: An impact Probata could not read is never shown as empty
    Given Probata could not read the files of the project when the plan was proposed
    When the node "Summary" of its map is built in English
    Then it holds the warning "Probata could not say what this change validates again" and the rest of the map

  @id:coverage @bazel
  Scenario: A delivery says how many scenarios of each component are validated
    Given a final delivery that touches "billing", where Probata gives 3 scenarios the state "passed", 1 "stale" and 1 "not verified", and "ledger", with 2 scenarios "passed" and 1 "manual"
    When the map of its card is built in English
    Then the node "Summary" holds the table "Coverage" with the columns "Component", "passed", "out of date", "not verified" and "manual" and the rows "billing" 3, 1, 1, 0 and "ledger" 2, 0, 0, 1
    And the node "billing" holds "Coverage" with "3 passed, 1 out of date, 1 not verified of 5 scenarios"
    And neither counts a removed scenario, nor the state of a spec that has scenarios

  @id:coverage-only-delivered @bazel
  Scenario: A plan does not say its coverage
    When the map of the plan that waits, of its approved specs and of a change to them is built
    Then none of its nodes holds "Coverage"

  @id:signs-in-titles @bazel
  Scenario: A title with signs the diagrams use is drawn as it is written
    Given the plan adds to "Partial refunds" the scenario «Refund "in full" [EUR] | 100 %; end -> {a} & (b)»
    When the detail of "billing" is drawn in the terminal at 160 columns
    Then its diagram, or the list in its place, holds that title whole, and the terminal says of no diagram that it has an error

  @id:too-large @bazel
  Scenario Outline: A diagram that does not fit is read as a list
    Given <diagram>
    When its detail is drawn in the terminal at <columns> columns in Spanish
    Then instead of the diagram it holds «El diagrama no cabe aquí; esto es lo que muestra» and one line for each box and each arrow of the diagram, with the same marks and words
    And it holds no line of Mermaid text, and no line is cut off

    Examples:
      | diagram                                                    | columns |
      | the tree of a component with 40 specs that change          | 160     |
      | a state machine with 120 states                            | 160     |
      | the components of a plan that touches 12 linked components | 80      |

  @id:kept-with-the-task @bazel
  Scenario: The diagrams are drawn from what the task kept
    When the plan's map is built after the task has ended and its worktree is gone
    Then it holds the same diagrams as while the plan waited

  @id:stored-before @bazel
  Scenario: A map kept before the diagrams shows those it has data for
    Given a map kept by a version of Alondra that kept no state machine, no link of the untouched components and no impact
    When it is built
    Then each component holds the tree of its specs and the arrows of what it depends on
    And it holds no node of a state machine, no impact and no notice in their place

  @id:reads-well @capture
  Scenario: The diagrams read well in a real terminal
    Evidence: docs/captures/tui-specs-diagrams/*.png
    Criteria: from the capture alone it is clear what each diagram shows and which boxes and arrows change
    Criteria: every generated diagram says that it is generated from the specs, and every agent's summary that it is the agent's explanation
    Criteria: no text is cut off or overlaps, at 160 and at 80 columns
    Given the terminal in a tmux session of the sandbox with an invented Probata project, in Spanish and in English, at 160 and at 80 columns
    When the summary, a component, a state machine with changes, a diagram shown as a list, and the summary of a final delivery are captured
    Then from the capture alone it is clear what each diagram shows and which boxes and arrows change
    And every generated diagram says that it is generated from the specs, and every agent's summary that it is the agent's explanation
    And no text is cut off or overlaps, at 160 and at 80 columns
