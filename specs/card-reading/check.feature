@spec:card-reading.check
@decision:card-detail-order
Feature: A check reads every card of the catalog and names what breaks its order
  The detail of a card says each thing once: a header with its kind, who sends it, the Mac and
  when; a title that is never cut; the line under it with the whole task or request; one message;
  what is decided; the options, each with a label and a description; the technical detail last.
  A check reads the words Alondra writes on every card of the catalog, in both languages, and
  names each card and rule it breaks. Words a node wrote (a result's title and body) are its own
  and the check does not read them for repeats. The failures the catalog has today are listed,
  and that list only shrinks.

  @id:same-words-twice @unit
  Scenario: Four words repeated in two parts of a card fail the check
    Given a card titled "The task stopped and Alondra could not resume it" whose message says "Alondra could not resume this task. Try again, or cancel the task."
    When the check reads it
    Then it reports "same words twice: title and message: alondra could not resume"

  @id:option-text-in-body @unit
  Scenario: An option written again in the body fails the check
    Given a card with the option "Try again" described "Alondra starts its session again where it left off" and a body that holds that description
    When the check reads it
    Then it reports "same words twice: body and option Try again: alondra starts its session"

  @id:cut-text @unit
  Scenario Outline: A cut title or a cut line under it fails the check
    Given a card whose <part> ends in "…"
    When the check reads it
    Then it reports "cut text: <part>"

    Examples:
      | part    |
      | title   |
      | subject |

  @id:option-without-description @unit
  Scenario Outline: An option without its own description fails the check
    Given a card with the option "Deny" <described>
    When the check reads it
    Then it reports "option without description: Deny"

    Examples:
      | described             |
      | and no description    |
      | described "Deny"      |

  @id:generic-line @unit
  Scenario: A line that reads the same on every card of its kind fails the check
    Given two problem cards of different types whose detail both show the line "Resolve the problem" under the title
    When the check reads them
    Then it reports "generic line: Resolve the problem" for each of them

  @id:clean-card-passes @unit
  Scenario: A card in order passes
    Given a problem card with the title "The task stopped and Alondra could not resume it", the line "Weekly release · alondra" under it, the message "Its session was cut and could not be opened again. Until you choose, the task does not move." and the options "Try again" described "Alondra opens its session again where it left off" and "Cancel the task" described "The task ends and stops working"
    When the check reads it
    Then it reports nothing

  @id:node-words-are-its-own @unit
  Scenario: The words of a node are not read for repeats
    Given a result whose node wrote the title "Release notes ready" and a body that starts "Release notes ready for 0.4"
    When the check reads it
    Then it reports nothing about repeated words

  @id:known-failures-only-shrink @unit
  Scenario: The list of known failures only shrinks
    Given the list of known failures holds "host_lost es: same words twice"
    When the check finds no such failure on that card
    Then the check fails asking to remove "host_lost es: same words twice" from the list
    And a failure missing from the list fails the check with its card type, language and rule

  @id:reads-the-whole-catalog @unit
  Scenario: The check reads every card of the catalog in both languages
    Given the card catalog
    When the views tests run
    Then the check reads every card of the catalog in English and in Spanish
    And it passes only when every failure it finds is on the list of known failures
