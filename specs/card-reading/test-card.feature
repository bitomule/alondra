@spec:card-reading.test-card
@decision:a-test-card-is-read-step-by-step @bazel
Feature: A test card is followed step by step
  A card that asks the user to try something is read with the phone in the other hand. It says why
  the test is needed and what the answer decides, where to do it, what to do, one step per line,
  and what to answer in each case, in that order and each thing once. The agent sends those parts
  apart and Alondra writes their headings in the language of the user; Alondra never splits a text
  into steps by its words. A part that does not fit goes back to the agent, so nothing on the card
  is cut. A test card sent before the parts existed is shown as it was sent.

  Background:
    Given a test card titled "Does the exported photo keep its date?", with the why "If the date is lost, albums come out in the wrong order. Your answer decides whether the change ships.", the where "Your iPhone, app Lumen 2.1, already installed", the steps "Open Lumen and choose a photo from last year", "Tap Export and then Save" and "In Photos, open the copy and swipe up", the works "the copy has the date of the original" and the fails "it has the date of today, or something failed. Say what you saw"

  Scenario Outline: The opened card has one order, with headings in the reader's language
    When its opened card is built in <language> for the <client>
    Then its parts come in this order: the title, the why, <where> with the place, <steps> with the three steps, <answer> with the two cases
    And the two cases are named <works> and <fails>, as the buttons are

    Examples:
      | language | client | where   | steps   | answer           | works      | fails          |
      | English  | TUI    | "Where" | "Steps" | "What to answer" | "Works"    | "Doesn't work" |
      | English  | iPhone | "Where" | "Steps" | "What to answer" | "Works"    | "Doesn't work" |
      | English  | Mac    | "Where" | "Steps" | "What to answer" | "Works"    | "Doesn't work" |
      | Spanish  | TUI    | "Dónde" | "Pasos" | "Qué responder"  | "Funciona" | "No funciona"  |
      | Spanish  | iPhone | "Dónde" | "Pasos" | "Qué responder"  | "Funciona" | "No funciona"  |
      | Spanish  | Mac    | "Dónde" | "Pasos" | "Qué responder"  | "Funciona" | "No funciona"  |

  Scenario Outline: Each step is a line of its own
    When the opened card is drawn on the <client>
    Then the three steps are numbered 1, 2 and 3, each starting on a line of its own

    Examples:
      | client |
      | TUI    |
      | iPhone |
      | Mac    |

  Scenario Outline: Nothing on the opened card is said twice
    When the opened card is drawn on the <client>
    Then the title, the why, the place, each step and each of the two cases are shown once

    Examples:
      | client |
      | TUI    |
      | iPhone |
      | Mac    |

  Scenario: A step that comes with its own number shows it once
    Given a test card whose steps are "1. Open Lumen" and "2. Tap Export"
    When its opened card is built
    Then its steps read "1. Open Lumen" and "2. Tap Export"

  Scenario Outline: The closed card says why and how many steps there are
    Given a test card with <count> and a why of 240 characters
    When its closed card is built in <language>
    Then its message holds the 240 characters of the why and nothing else
    And the line under its message is <line>

    Examples:
      | count       | language | line      |
      | one step    | English  | "1 step"  |
      | three steps | English  | "3 steps" |
      | one step    | Spanish  | "1 paso"  |
      | three steps | Spanish  | "3 pasos" |

  Scenario: The iPhone answers a test from the closed card and from the opened one
    When the card is drawn on the iPhone in Waiting for you, and then opened
    Then "Works", "Doesn't work" and the field to write are on both

  Scenario Outline: The field to write asks what the user saw
    When the card is built in <language>
    Then the empty field to write says <hint>

    Examples:
      | language | hint                 |
      | English  | "Say what you saw…"  |
      | Spanish  | "Cuenta qué viste…"  |

  Scenario Outline: At the end of the opened card the buttons cover nothing
    Given that card with ten steps of 300 characters, opened on the iPhone at the text size "<size>"
    When the user scrolls to the end
    Then the last line of the last case is drawn above the top of the bar that holds the buttons

    Examples:
      | size           |
      | large          |
      | accessibility5 |

  Scenario Outline: A request without one of its parts goes back to the agent
    Given an agent that asks for a test with every part but <part>
    When it calls request_test
    Then the call is refused with "invalid_input" naming <part>, and no card is created

    Examples:
      | part  |
      | why   |
      | where |
      | steps |
      | works |
      | fails |

  Scenario Outline: A part that does not fit goes back to the agent instead of being cut
    Given an agent that asks for a test with <part>
    When it calls request_test
    Then the call is refused with "invalid_input" naming <field> and its limit, <limit>, and no card is created

    Examples:
      | part                            | field | limit                  |
      | a where of 121 characters       | where | 120 characters         |
      | a where of two lines            | where | one line               |
      | 11 steps                        | steps | 10 steps               |
      | a step of 301 characters        | steps | 300 characters a step  |
      | a step of two lines             | steps | one line a step        |
      | a works of 201 characters       | works | 200 characters         |
      | a fails of 201 characters       | fails | 200 characters         |

  Scenario: A test card sent before this change is shown as it was sent
    Given a test card stored by an older version, whose content is "Where: Build 41" and "What to look at: Sign in twice" on two lines
    When its opened card is built in Spanish
    Then it holds "Where: Build 41" and "What to look at: Sign in twice", and "Funciona" and "No funciona" answer it
