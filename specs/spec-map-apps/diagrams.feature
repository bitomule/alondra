@spec:spec-map-apps.diagrams
@decision:task-specs-screen/a-probata-map-holds-only-what-probata-reads @bazel
Feature: In the apps a diagram drawn from the specs says so and can be read as a list
  Alondra sends each diagram it draws from the specs with the line that says so and with the same
  facts as a list: one line for each box and each arrow. The iPhone and the Mac open the diagram
  drawn, also when it is wider than the screen and has to be moved sideways, and one button changes
  between the drawing and the list. The list opens by itself only where there is no drawing to show.
  A diagram an author cited in a spec has no list and keeps the button that shows its code.

  Background:
    Given the map of a plan whose component "billing" holds the diagram "Specs of “billing”", which Alondra drew from the specs, with the line "Generated from the specs" and a list of 9 lines, "billing" first and "└ ~ Refunds" second

  Scenario Outline: A diagram drawn from the specs says where it comes from
    Given the map was built in <language>
    When "billing" is drawn in the iPhone app and in the Mac app
    Then "<line>" is read under the title of that diagram, and its button says "<button>"

    Examples:
      | language | line                     | button |
      | English  | Generated from the specs | List   |
      | Spanish  | Generado de las specs    | Lista  |

  Scenario: One button changes between the drawing and the list
    Given "billing" open in the iPhone app and in the Mac app
    When the reader chooses "List"
    Then the 9 lines take the place of the drawing, in the order Alondra sent them, each whole, with its mark, its word and its indentation
    And the screen reader reads each line apart, without the sign "└"
    And the button says "Diagram", and choosing it shows the drawing again
    And neither the drawing nor the list shows or offers Mermaid text

  Scenario: A diagram wider than the screen opens drawn
    Given a diagram drawn from the specs that is 3 times as wide as the space its node has on the screen
    When its node is opened in the iPhone app and in the Mac app
    Then the drawing is shown, with its text at 11 points or more, and moves sideways inside its block while the rest of the node stays
    And the button "List" is whole on the screen without moving the drawing

  Scenario: A diagram that cannot be drawn opens as its list
    Given a diagram drawn from the specs with more boxes than the apps draw
    When its node is opened in the iPhone app and in the Mac app
    Then its list is shown under "Diagram too large to draw here", «Diagrama demasiado grande para dibujarlo aquí» in Spanish
    And it has no button to change to a drawing

  Scenario Outline: A diagram without a list keeps its code
    Given <diagram>
    When its node is drawn in the iPhone app and in the Mac app
    Then it is drawn, its button says "Code", and it does not say "Generated from the specs"

    Examples:
      | diagram                                                             |
      | the diagram "refund-flow.mmd", which an author cited in a scenario  |
      | a diagram sent by a version of Alondra that sends no line or list   |
