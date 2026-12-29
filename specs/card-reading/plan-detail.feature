@spec:card-reading.plan-detail
@decision:a-plan-card-tells-one-story
Feature: The opened plan card tells one story and says each thing once
  The opened card of a plan is read from top to bottom: its title; what changes for the reader and
  why, with the block that shows it; what the agent chose without asking; what will be done; and,
  folded, the details. The buttons and the field that asks for changes stay below, apart from the
  text. Alondra orders the parts by the structure of the plan and never reads its words: what the
  agent chose is the list inside a callout that starts with "[!IMPORTANT]", and the details are the
  sections that start after the last point of the checklist. A plan a final result proposes is read
  the same way.

  Background:
    Given a plan card whose plan has, in order, the paragraph "Long code is shown shortened.", the paragraph "Today it opens blank.", a table, a callout "[!IMPORTANT]" that lists "Long means over 100 lines" and "The card shows 30 lines", the heading "What will be done" with a checklist of eight points of 200 characters each, the heading "How" with a paragraph, and the heading "Limits" with a list

  @bazel
  Scenario Outline: The parts come in one order
    When its opened card is built in English for the <client>
    Then its parts come in this order: the title, what changes with the why and the table, "What I chose without asking you" with its two lines, "What will be done" with its eight points, "How" and "Limits"

    Examples:
      | client |
      | TUI    |
      | iPhone |
      | Mac    |

  @bazel
  Scenario: With specs, their summary opens the card
    Given the task of that card proposed specs with a summary whose headline is "Huge cards open whole"
    When its opened card is built
    Then that headline, the blocks and the why of the summary come first, and the parts of the plan follow in the same order
    And the count line of the specs comes after the folded details, and the button to the specs is once, with the buttons of the card

  @bazel
  Scenario Outline: Nothing is said twice
    When the opened card is drawn on the <client>
    Then each paragraph, each point, each choice and each heading of the plan is shown once
    And the message its face carries is not shown again

    Examples:
      | client |
      | TUI    |
      | iPhone |
      | Mac    |

  @bazel
  Scenario: Every point is whole
    When its opened card is built
    Then the eight points are listed, each with its 200 characters

  @bazel
  Scenario Outline: The details are folded under their own headings
    When the opened card is drawn on the <client>
    Then "How" and "Limits" are shown as two folded headings, after the last point
    And opening "How" shows its paragraph whole

    Examples:
      | client |
      | TUI    |
      | iPhone |
      | Mac    |

  @bazel
  Scenario: A plan in phases folds only what follows its last point
    Given a plan with the heading "Phase 1" with two points, the heading "Phase 2" with a paragraph and two points, and the heading "Limits" with a list
    When its opened card is built
    Then "Phase 1" and "Phase 2" are open with their paragraph and their four points, and only "Limits" is folded

  @bazel
  Scenario Outline: What the agent chose has its own title in the reader's language
    When its opened card is built in <language>
    Then the part with the two choices is titled <title>, and the text "[!IMPORTANT]" is in no part of the card

    Examples:
      | language | title                             |
      | English  | "What I chose without asking you" |
      | Spanish  | "Lo que elegí sin preguntarte"    |

  @bazel
  Scenario Outline: A callout with no list, or a second one, stays in the text of the plan
    Given a plan with <callout>
    When its opened card is built
    Then <result>

    Examples:
      | callout                                                 | result                                                                                                     |
      | one callout "[!IMPORTANT]" that holds only a paragraph  | the card has no part for choices, and that paragraph is read where the plan has it                         |
      | two callouts "[!IMPORTANT]", each with a list           | the first is the part for choices, and the list of the second is read where the plan has it                |

  @bazel
  Scenario: A plan that names no choice has no part for them
    Given a plan with no callout
    When its opened card is built
    Then "What will be done" follows the table

  @bazel
  Scenario Outline: A change is asked for on any part of the plan
    Given that card open on the <client>, in a project <project>
    When a comment is written on a choice, on a point and on the paragraph under "How", and they are sent
    Then the agent receives the three comments, each with the words it was written on

    Examples:
      | client | project                    |
      | iPhone | whose specs Probata reads  |
      | iPhone | without specs              |
      | Mac    | whose specs Probata reads  |
      | Mac    | without specs              |
      | TUI    | whose specs Probata reads  |
      | TUI    | without specs              |

  @bazel
  Scenario: The hint on how to ask for a change stays with the buttons
    When the opened card is drawn on the iPhone
    Then "Tap a block to request a change" is shown once, in the bar that holds the buttons
    And between the title and the last part of the card there is only the plan

  @bazel
  Scenario: A plan stored before reads whole
    Given a plan card stored by an older version, whose plan starts with its checklist and goes on with the heading "Limits"
    When its opened card is built
    Then it holds every word of the plan, with "Limits" folded, and the user can approve it

  @capture
  Scenario: The plan and the delivery read well in the three clients
    Evidence: docs/captures/plan-card/*.png
    Criteria: the same plan, about cards too large to draw, is captured before and after in the iPhone list, opened on the iPhone, opened on the Mac and opened in the terminal, in Spanish and in light and dark
    Criteria: a final delivery is captured opened in the three clients, before and after
    Criteria: after the change, what changes for the reader and what the agent chose without asking are read before what will be done, and the details are folded
    Criteria: after the change, no sentence is cut or said twice, no text overlaps and there is one button to the specs
    Given that plan with proposed specs and a final delivery whose scenarios are all validated
    When they are captured before and after this change
    Then someone who never saw the plan can tell from the card what changes, what was chosen without asking and what they approve
