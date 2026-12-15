@spec:delivery-card.stack-cards
Feature: The card of a stacked pull request says where it sits
  Each card of a pull request in a stack says which pull request it depends on, by number and
  title, and its place in the stack, so the user reads the train in order without opening
  GitHub. A card the user accepted that waits for the one below says so. A pull request of a
  repository with no checks says that GitHub checked nothing; that is information, and the
  delivery asks for nothing more because of it.

  Background:
    Given a delivery of pull requests 2, 3 and 4 in "owner/lib", stacked in that order
    And pull request 2 is titled "Add the parser"

  @id:depends-on-line
  Scenario Outline: The card of a stacked pull request names what it depends on
    When the card of pull request 3 is drawn in <language>
    Then it reads "<depends>" and "<place>"

    Examples:
      | language | depends                          | place                   |
      | Spanish  | Depende de #2 · Add the parser   | 2 de 3 en la pila       |
      | English  | Depends on #2 · Add the parser   | 2 of 3 in the stack     |

  @id:bottom-card-has-no-dependency
  Scenario: The card at the bottom of the stack names no dependency
    When the card of pull request 2 is drawn in English
    Then it reads "1 of 3 in the stack" and has no "Depends on" line

  @id:queued-line
  Scenario Outline: An accepted card that waits for the one below says so
    Given the user accepted pull request 3 and pull request 2 is open
    When the card of pull request 3 is drawn in <language>
    Then it reads "<queued>"

    Examples:
      | language | queued                                  |
      | Spanish  | En cola: se fusiona después de #2       |
      | English  | Queued: merges after #2                 |

  @id:no-checks-line
  Scenario Outline: A pull request of a repository with no checks says GitHub checked nothing
    Given GitHub reports no check on pull request 2 and its repository requires none
    When the card of pull request 2 is drawn in <language>
    Then it reads "<line>"

    Examples:
      | language | line                                            |
      | Spanish  | Este repositorio no tiene CI: GitHub no comprobó nada |
      | English  | This repository has no CI: GitHub checked nothing     |

  @id:stack-cards-in-every-client @judged:capture @evidence:specs/delivery-card/captures/stack-*.png
  Scenario: The cards of a stack read well in the TUI, the iPhone and the Mac
    Given the three cards of the stack, pull request 3 accepted and waiting
    When they are captured in the TUI, on the iPhone and on the Mac, in Spanish, light
    Then the cards come in stack order and each shows its dependency and place
    And no text is cut off or overlaps
