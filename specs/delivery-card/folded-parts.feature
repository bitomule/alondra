@spec:delivery-card.folded-parts
@decision:card-reading/a-plan-card-tells-one-story @bazel
Feature: A delivery folds what needs no attention
  The opened card of a final delivery starts with its summary and its report. What backs them (the
  specs, the points of the approved plan, where the report is kept and the history) is folded when
  all of it is right and open when something in it needs the reader. Folded, the specs and the
  approved plan say their result in their title; where the report is kept and the history have no
  result to say, and are always folded.

  Scenario Outline: The specs are open only when something in them needs a look
    Given a final delivery whose validation shows 26 scenarios, <state>
    When its opened card is built in English
    Then its part "Specs" is <shown>, and its title says <counts>

    Examples:
      | state                                                             | shown  | counts                          |
      | all of them validated                                             | folded | "26 validated"                  |
      | 3 of them not validated                                           | open   | "23 validated · 3 not validated" |
      | all of them validated, and 2 changed files outside the specs      | open   | "26 validated"                  |
      | all of them validated, and a suite that did not pass              | open   | "26 validated"                  |
      | all of them validated, and an "alondra.toml" that cannot be read  | open   | "26 validated"                  |

  Scenario Outline: The approved plan is open only when a point is pending
    Given a final delivery of a plan of 8 points, <state>
    When its opened card is built in English
    Then its part "<title>" is <shown>

    Examples:
      | state                            | title                              | shown  |
      | all of them done                 | Approved plan · 8 of 8 done        | folded |
      | 2 of them pending after merge    | Approved plan · 6 of 8 done        | open   |

  Scenario: Where the report is kept and the history are folded at the end
    Given a final delivery whose report Alondra keeps and which was sent back once
    When its opened card is built
    Then its last two parts are where the report is kept and its history, both folded

  Scenario Outline: A folded part opens in every client
    Given a final delivery whose 26 scenarios are all validated, opened on the <client>
    When its part "Specs" is opened
    Then its rows are shown, and in the iPhone and the Mac the button "See the specs" after them; in the terminal the key f offers it

    Examples:
      | client |
      | TUI    |
      | iPhone |
      | Mac    |
