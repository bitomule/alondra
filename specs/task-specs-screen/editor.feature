@spec:task-specs-screen.editor
@decision:specs-open-as-one-map
Feature: Editing a node of the map shows where it lives
  Editing happens inside the map: the tree stays on the left with the node marked and the right
  side becomes its editor. The editor first says where the node lives, from its component and
  what that component owns down to the node, and shows the explanation of its spec, so a scenario
  is never edited without knowing which spec and which component it belongs to. A scenario's
  steps are rows in the lanes the map shows them in, so no Gherkin keyword is ever typed.

  @id:editor-in-the-map
  Scenario Outline: The editor says where the node lives
    Given the map of a plan that waits, at 160 columns in Spanish, with <node> selected
    When e is pressed and, if a menu is offered, its first choice is taken
    Then the tree stays on the left with the node marked, and the right column is the editor
    And the editor's first line reads <path>
    And under it come <shown>

    Examples:
      | node                                                            | path                                                                               | shown                                                                                                                     |
      | the scenario "Two refunds at the same time"                     | «billing · posee src/billing/** › Partial refunds › Two refunds at the same time» | the explanation of "Partial refunds", then the fields «Título», «Identificador», the steps by lanes and «De juicio» |
      | the spec "Partial refunds"                                      | «billing · posee src/billing/** › Partial refunds»                                | the fields of the spec's form                                                                                             |
      | the decision "A refund never exceeds what is left of its order" | «Decisiones › A refund never exceeds what is left of its order»                   | the fields of the decision's form                                                                                         |

  @id:step-lanes
  Scenario: Steps are edited one row at a time in their lanes
    Given the editor of the scenario "Full refund", whose steps are "Given a paid order of 30 EUR", "When the order is refunded" and "Then the customer receives 30 EUR"
    When it is drawn
    Then its steps are three rows under the lanes «Partiendo de», «Cuando» and «Entonces», the words of the map's lanes, with no keyword "Given", "When" or "Then" in any row
    When the row "the customer receives 30 EUR" is selected with j, a is pressed and "nothing is left to refund" is typed
    Then the lane «Entonces» holds two rows, the new one under the selected one
    When K is pressed on the new row
    Then it moves above "the customer receives 30 EUR" in the same lane
    When x is pressed on it
    Then the lane «Entonces» holds only "the customer receives 30 EUR"

  @id:saved-as-the-daemon-reads-them
  Scenario: Saving sends the steps in their order and shows them at once
    Given the editor of "Full refund" with the row "nothing is left to refund" added under "the customer receives 30 EUR"
    When it is saved
    Then the action sends the steps "Given a paid order of 30 EUR", "When the order is refunded", "Then the customer receives 30 EUR" and "And nothing is left to refund", one per line
    And the map shows the scenario's new steps at once, marked «guardando» until the daemon applies them

  @id:refusal-keeps-the-typing
  Scenario: A refused save keeps what was typed
    Given the editor of a scenario with its title changed to "Two refunds" and a step added
    When the daemon refuses the save naming the field "steps" with "A scenario needs a Then step"
    Then the editor is open again with the title "Two refunds" and the added step, and the message under the steps

  @id:leave-the-editor
  Scenario Outline: Esc leaves the editor
    Given the editor of a scenario <state>
    When Esc is pressed
    Then <result>

    Examples:
      | state                  | result                                                                                                     |
      | with nothing changed   | the right column shows the scenario's detail again                                                         |
      | with its title changed | it asks «¿Descartar los cambios de “Two refunds at the same time”?», and only confirming shows the detail |

  @id:diagram-editor
  Scenario: A diagram is edited with its drawing beside its text
    Given the spec "Partial refunds" with the diagram "Refund flow" selected
    When e is pressed and «Diagrama “Refund flow”» is chosen
    Then the editor's first line reads «billing · posee src/billing/** › Partial refunds › Diagrama “Refund flow”»
    And it shows the Mermaid text and, under it, the diagram drawn from what is typed

  @id:narrow-editor
  Scenario: Below 100 columns the editor takes the full width
    Given the map at 80 columns with the scenario "Two refunds at the same time" selected
    When e is pressed
    Then the editor fills the width under the same path line, and Esc returns to the tree with the scenario selected
