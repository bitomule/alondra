@spec:delivery-card.stack-cards
Feature: The card of a stacked pull request says where it sits
  Each card of a pull request in a stack says which pull request it depends on, by number and
  title, and its place in the stack, so the user reads the train in order without opening
  GitHub. The card of a pull request above an open one can be accepted at once: its merge button
  says it merges after the one below, and once the user pressed it the card says it waits in
  line and offers no second merge. A pull request of a repository with no checks says that
  GitHub checked nothing; that is information, and the delivery asks for nothing more because
  of it. A card in Spanish never mixes in English interface words: the merge methods read
  "Squash y merge" and "Rebase y merge".

  Background:
    Given a delivery of pull requests 2, 3 and 4 in "owner/lib", stacked in that order
    And pull request 2 is titled "Add the parser"

  @id:depends-on-line @bazel
  Scenario Outline: The card of a stacked pull request names what it depends on
    When the card of pull request 3 is drawn in <language>
    Then it reads "<depends>" and "<place>"

    Examples:
      | language | depends                          | place                   |
      | Spanish  | Depende de #2 · Add the parser   | 2 de 3 en la pila       |
      | English  | Depends on #2 · Add the parser   | 2 of 3 in the stack     |

  @id:bottom-card-has-no-dependency @bazel
  Scenario: The card at the bottom of the stack names no dependency
    When the card of pull request 2 is drawn in English
    Then it reads "1 of 3 in the stack" and has no "Depends on" line

  @id:merge-after-the-one-below @bazel
  Scenario Outline: The merge of a pull request above an open one says it merges after
    When the card of pull request <number> is drawn in <language>
    Then its merge button is pressable and reads "<button>"

    Examples:
      | number | language | button                    |
      | 3      | Spanish  | Hacer merge después de #2 |
      | 3      | English  | Merge after #2            |
      | 4      | English  | Merge after #3            |
      | 2      | English  | Squash and merge          |
      | 2      | Spanish  | Squash y merge            |

  @id:method-in-the-language-of-the-card @bazel
  Scenario Outline: The merge button names its method in the language of the card
    Given the repository of pull request 2 allows only the merge method "<method>"
    When the card of pull request 2 is drawn in <language>
    Then its merge button reads "<button>"

    Examples:
      | method | language | button           |
      | squash | Spanish  | Squash y merge   |
      | rebase | Spanish  | Rebase y merge   |
      | rebase | English  | Rebase and merge |

  @id:queued-line @bazel
  Scenario Outline: An accepted card that waits for the one below says so
    Given the user accepted pull request 3 and pull request 2 is open
    When the card of pull request 3 is drawn in <language>
    Then it reads "<queued>"

    Examples:
      | language | queued                                  |
      | Spanish  | En cola: se fusiona después de #2       |
      | English  | Queued: merges after #2                 |

  @id:queued-card-offers-no-second-merge @bazel
  Scenario: An accepted card that waits in line offers no second merge
    Given the user accepted pull request 3 and pull request 2 is open
    When the card of pull request 3 is drawn in English
    Then it reads "Queued: merges after #2" and has no merge button

  @id:no-checks-line @bazel
  Scenario Outline: A pull request of a repository with no checks says GitHub checked nothing
    Given GitHub reports no check on pull request 2 and its repository requires none
    When the card of pull request 2 is drawn in <language>
    Then it reads "<line>"

    Examples:
      | language | line                                            |
      | Spanish  | Este repositorio no tiene CI: GitHub no comprobó nada |
      | English  | This repository has no CI: GitHub checked nothing     |

  @bazel
  Scenario: The card of a repository with no checks offers the same buttons as with its checks passed
    Given GitHub reports no check on pull request 2 and its repository requires none
    When the card of pull request 2 is drawn in English
    Then its merge button is pressable and reads "Squash and merge"
    And its buttons are the ones it has when the checks of pull request 2 passed
    And the line "This repository has no CI: GitHub checked nothing" is a neutral notice with no button

  @id:stack-cards-in-every-client @capture
  Scenario: The cards of a stack read well in the TUI, the iPhone and the Mac
    Evidence: specs/delivery-card/captures/stack-*.png
    Criteria: the cards come in stack order and each shows its dependency and place; the accepted one shows its queued line and no merge button; one not yet accepted shows its pressable merge button; no text is cut off or overlaps
    Given the three cards of the stack, pull request 3 accepted and waiting
    When they are captured in the TUI, on the iPhone and on the Mac, in Spanish, light
    Then the cards come in stack order and each shows its dependency and place
    And the card of the accepted pull request shows its queued line and no merge button
    And the card of a pull request not yet accepted shows its pressable merge button
    And no text is cut off or overlaps
