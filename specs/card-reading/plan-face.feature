@spec:card-reading.plan-face
@decision:a-plan-card-tells-one-story
Feature: A plan card says a summary of its plan on its face
  A card that asks to approve a plan is read and decided without opening anything else. Its face
  says a summary of the plan: what changes and why, whole. With proposed specs that is the headline
  and the why of their summary; without them, the first two paragraphs the plan opens with. Under it
  one line says how many things the agent chose without asking, when it says there are any. The
  points of the plan are read in the opened card, never on the face, so nothing on it is cut or
  counted as "and 3 more". With nothing to read in the plan there is nothing to approve. The task is
  named once, and a task's own plan card never says that it blocks that task.

  @id:face-says-the-plan @unit
  Scenario: The face of the card says what changes and why
    Given a plan card whose plan opens with the paragraphs "Long code is shown shortened." and "Today it opens blank.", then a table, and lists "Shorten long code" and "Measure it"
    When its card is built
    Then its message is "Long code is shown shortened." followed by "Today it opens blank." as two paragraphs
    And neither "Shorten long code" nor "Measure it" is in its message
    And it offers "Approve"

  @id:face-says-the-summary @unit
  Scenario: The face of a plan with specs says the headline and the why of their summary
    Given a plan card whose specs have a summary with the headline "Validation records only judgments" and the why "It records every test today", and whose plan lists "Record only judgments"
    When its card is built
    Then its message is "Validation records only judgments" followed by "It records every test today" as two paragraphs
    And it offers "Approve"

  @unit
  Scenario: The longest summary is whole on the face
    Given a plan card whose plan opens with two paragraphs of 400 characters each
    When its card is built
    Then its message holds the 800 characters of both

  @unit
  Scenario Outline: The face counts what the agent chose without asking
    Given a plan card whose plan says the agent chose <chosen> without asking
    When its card is built in <language>
    Then the line under its message is <line>

    Examples:
      | chosen       | language | line                                    |
      | one thing    | English  | "1 thing I chose without asking you"    |
      | four things  | English  | "4 things I chose without asking you"   |
      | one thing    | Spanish  | "1 cosa que elegí sin preguntarte"      |
      | four things  | Spanish  | "4 cosas que elegí sin preguntarte"     |

  @unit
  Scenario: A plan that names no choice has no such line
    Given a plan card whose plan names nothing its agent chose without asking
    When its card is built in English
    Then its face holds its message and its buttons, and no line about choices

  @unit
  Scenario Outline: A plan with no opening paragraph says all its points on its face
    Given a plan card stored by an older version, whose plan is <list> of eight points of 150 characters each
    When its card is built
    Then its message lists the eight points, each with its 150 characters
    And it offers "Approve"

    Examples:
      | list            |
      | a checklist     |
      | a numbered list |

  @unit
  Scenario Outline: The iPhone never cuts a sentence of the summary
    Given a plan card on the iPhone, whose plan opens with two paragraphs of 400 characters each and names four choices
    When it is drawn at the text size "<size>" on a screen of 375 by 667 points
    Then the first paragraph is shown to its last word, and so are the line about the four choices and the button "Approve"
    And the second paragraph is either shown to its last word or left for the opened card

    Examples:
      | size            |
      | large           |
      | xxxLarge        |
      | accessibility5  |

  @unit
  Scenario: The iPhone keeps the button to the specs for the opened card
    Given a plan card on the iPhone whose task proposed specs
    When it is drawn in Waiting for you
    Then its buttons are "Approve" and the field that asks for changes
    And the opened card has the button to the specs

  @id:nothing-to-approve @unit
  Scenario: A plan with nothing to read offers no approval
    Given a plan card whose plan holds only a heading and a code block
    When its card is built
    Then it does not offer "Approve"

  @id:task-named-once @unit
  Scenario: A plan card names its task once and does not block itself
    Given a plan card titled with the name of its task, which waits for the user
    When its card is built
    Then the line under its title does not repeat the name of the task
    And it does not say that it blocks that task
