@spec:diagram-marks.apps
@decision:marks-are-mermaid-classes-and-symbols
Feature: The iPhone and the Mac draw what a diagram adds, changes and removes
  One drawing holds the before and the after. A box of a flowchart, a state or a class is marked by
  the class "added", "changed" or "removed", and an arrow by the symbol at the start of its label.
  Each mark is a symbol in the text, and colour only reinforces it.

  @id:boxes @bazel
  Scenario Outline: A box with a mark class is marked
    Given a <kind> that declares the classDef "<class>" and gives that class to the box "Refunds" with <how>
    When it is drawn
    Then the box is marked "<class>", its text reads "<text>", and its border and text take the colour of that mark

    Examples:
      | kind          | how                       | class   | text      |
      | flowchart     | ":::added" on the node    | added   | + Refunds |
      | flowchart     | a "class" statement       | changed | ~ Refunds |
      | state diagram | ":::removed" on the state | removed | − Refunds |
      | state diagram | a "class" statement       | added   | + Refunds |
      | class diagram | ":::changed" on the class | changed | ~ Refunds |
      | class diagram | a "cssClass" statement    | removed | − Refunds |

  @id:symbol-once @bazel
  Scenario Outline: The symbol is shown once
    Given a box of the class "<class>" whose label is "<label>"
    When it is drawn
    Then its text reads "<text>"

    Examples:
      | class   | label     | text      |
      | added   | Refunds   | + Refunds |
      | added   | + Refunds | + Refunds |
      | changed | ~ Refunds | ~ Refunds |
      | removed | - Refunds | − Refunds |
      | removed | − Refunds | − Refunds |

  @id:arrows @bazel
  Scenario Outline: An arrow is marked by the symbol at the start of its label
    Given a <kind> that declares the classDef "added" and has an arrow labelled "<label>"
    When it is drawn
    Then the arrow is marked "<mark>", its line and label take the colour of that mark, and its label reads "<text>"

    Examples:
      | kind          | label   | mark    | text    |
      | flowchart     | +       | added   | +       |
      | flowchart     | ~ retry | changed | ~ retry |
      | state diagram | − stop  | removed | − stop  |
      | class diagram | - uses  | removed | − uses  |

  @id:own-colours @bazel
  Scenario: The colours written in the diagram are not used
    Given a flowchart whose "classDef added" says "fill:#ff00ff" and whose "linkStyle 0" says "stroke:#00ffff"
    When it is drawn
    Then the marked box takes the app's colour for "added" and no part of the drawing is "#ff00ff" or "#00ffff"

  @id:unmarked-as-before @bazel
  Scenario Outline: A diagram without marks is drawn as before
    Given a diagram with <content>
    When it is drawn and read aloud
    Then the drawing and the spoken text are the ones it had before marks existed

    Examples:
      | content                                                                      |
      | no classDef, and an arrow labelled "+ 1 retry"                               |
      | the classDef "warning" on a node                                             |
      | a class diagram with the members "+id" and "-total" and no classDef          |

  @id:spoken @bazel
  Scenario Outline: VoiceOver says the mark as a word
    Given a flowchart with <content>
    When it is read aloud in <language>
    Then the spoken text holds "<spoken>" and no "+", "~" or "−" of a mark

    Examples:
      | content                                                        | language | spoken                             |
      | an arrow from "Orders" to the added box "Refunds"              | English  | Orders → Refunds, new              |
      | an arrow from "Orders" to the added box "Refunds"              | Spanish  | Orders → Refunds, nuevo            |
      | the changed box "Orders" with an arrow to "Stock"              | Spanish  | Orders, cambiado → Stock           |
      | an arrow from "Orders" to "Log" labelled "− writes"            | Spanish  | Orders → Log, writes, quitado      |
      | the removed box "Old log" that no arrow touches                | English  | Old log, removed                   |

  @id:spoken-sequence @bazel
  Scenario: A message of a sequence says its mark
    Given a sequence diagram with the message "+ Ask for a refund" from "App" to "Server"
    When it is drawn and read aloud in Spanish
    Then it is drawn with the text "+ Ask for a refund" and no mark colour
    And the spoken text holds "App → Server, Ask for a refund, nuevo"

  @id:captures @capture
  Scenario: The marked example reads well on the iPhone, the Mac and the terminal
    Evidence: docs/captures/diagram-marks/*.png
    Criteria: the same example diagram is shown on the iPhone, the Mac and the terminal
    Criteria: on the iPhone and the Mac it is shown in light and in dark
    Criteria: every added, changed and removed box and arrow shows its symbol and can be told apart from the unmarked ones
    Criteria: no text is cut off or overlaps, and no capture shows Mermaid text
    Given one flowchart with an unmarked, an added, a changed and a removed box, and an added and a removed arrow
    When it is captured on the iPhone, on the Mac and in the terminal
    Then every added, changed and removed box and arrow shows its symbol
    And no text is cut off or overlaps
