@spec:diagram-marks.terminal
@decision:marks-are-mermaid-classes-and-symbols
Feature: The terminal shows the marks of a diagram with their symbols
  The terminal draws a diagram as text. The symbol of each mark is always part of that text; colour,
  where there is one, only reinforces it.

  @id:symbols @unit
  Scenario Outline: A marked diagram is drawn with its symbols
    Given a <kind> with an added, a changed and a removed box, with "classDef", ":::" and "class" statements
    When the terminal draws it
    Then it shows the drawing, not its code, and each of the three boxes reads with "+ ", "~ " or "− " before its name

    Examples:
      | kind          |
      | flowchart     |
      | state diagram |
      | class diagram |

  @id:arrow-symbols @unit
  Scenario: A marked arrow shows its symbol
    Given a flowchart with a classDef "removed", a "linkStyle" line and an arrow labelled "−"
    When the terminal draws it
    Then it shows the drawing with "−" on that arrow and no line of Mermaid text

  @id:colour-only-reinforces @unit
  Scenario: Without colour the drawing says the same
    Given a marked flowchart
    When the terminal draws it with colour and without colour
    Then both drawings hold the same characters
    And with colour the added, changed and removed texts are green, yellow and red

  @id:unmarked-as-before @unit
  Scenario: A diagram without marks is drawn as before
    Given a flowchart with no classDef "added", "changed" or "removed"
    When the terminal draws it
    Then its characters and colours are the ones it had before marks existed
