@spec:view-protocol.large-cards
@decision:long-cards-go-on-in-parts
Feature: A card opens whatever it weighs
  An answer to the iPhone and the Mac travels whole, so a screen of Alondra holds at most 744 KB
  (761856 bytes). A card may weigh more: the text its agent wrote alone may take 1 MB. A card, a
  document it carries, a spec of its delivery and the specs opened from it are never refused for
  that. One that fits is sent whole, in one part. One that does not keeps its title, its message, its
  buttons and as much as fits, and goes on in further parts, each a screen of its own that the
  section "Documents" opens. A part breaks a text between blocks, a list between its rows, a spec
  between its scenarios and a map between its elements, so the parts together hold everything the
  card does.

  A comment on a paragraph is written on the first part; what a further part says is commented with
  the message of the card. The other screens (the lists, a task, a search) are still refused over the
  limit, because each has its own way to stay under it.

  @id:long-section @unit
  Scenario Outline: A card with a very long section opens with its buttons and the way to the rest
    Given a card that waits for the user whose <section> takes 1000000 bytes
    When the iPhone, the Mac and the terminal ask for it in English
    Then each answer is 200 and takes at most 761856 bytes
    And its title, its message and its buttons are the ones it has with a short <section>
    And that section ends with "This is long and goes on in “Part 2 of 2”, under Documents."
    And the section "Documents" links "Part 2 of 2", after the documents the card already had

    Examples:
      | section                         |
      | result summary                  |
      | pull request report             |
      | plan                            |
      | technical detail                |
      | command                         |
      | diff                            |
      | table                           |
      | single line without a space     |

  @id:several-long-sections @unit
  Scenario: Several long sections share the parts
    Given a card whose plan takes 700000 bytes and whose list of points takes 300000
    When it is asked for
    Then every part takes at most 761856 bytes
    And each part titles what it holds with the title of the section it comes from
    And each part links every other part and the card

  @id:nothing-is-lost @unit
  Scenario Outline: The parts together hold the whole text
    Given a card whose report is <text> of 1000000 bytes
    When its parts are read in order
    Then they hold every line of the report once and in order
    And <break>

    Examples:
      | text                         | break                                                               |
      | paragraphs                   | every part starts at the start of a paragraph                       |
      | one block of code in Rust    | each part closes its block and the next opens one marked as Rust    |
      | one table                    | each part starts with the header row of the table                   |
      | one line of accented letters | every part holds whole letters                                      |

  @id:other-screens-of-a-card @unit
  Scenario Outline: What a card opens is divided the same way
    Given a card whose <screen> takes more than 761856 bytes
    When that screen and each of its parts are asked for
    Then each answer takes at most 761856 bytes
    And together they hold every <piece> of it once

    Examples:
      | screen                                                 | piece    |
      | report beside its plan                                 | line     |
      | spec of its delivery                                   | scenario |
      | specs, in an app that does not draw the map            | file     |
      | map of its specs, in an app that draws it              | element  |

  @id:elements-of-a-map @unit
  Scenario: An element of a map whose detail is in another part says so
    Given a map of specs of 900000 bytes
    When its first part is built in English
    Then it holds every element with its title, its mark, its state and its buttons
    And an element whose detail moved says "The detail of this element is in “Part 2 of 2”." with the link to it

  @id:terminal-opens-parts-of-a-map @unit
  Scenario: The terminal opens the parts of a map with f
    Given a map of specs in two parts open in the terminal
    When f is pressed and "Part 2 of 2" is picked
    Then the terminal opens that part

  @id:one-part-when-it-fits @unit
  Scenario Outline: A card is divided only when it does not fit
    Given a card that takes <bytes> bytes
    When it is asked for
    Then it is sent in <parts>

    Examples:
      | bytes  | parts     |
      | 761856 | one part  |
      | 761857 | two parts |

  @id:spanish-words @unit
  Scenario: The words follow the user's language
    Given a card whose report takes 1000000 bytes
    When it is asked for in Spanish
    Then the report ends with "Es largo y sigue en «Parte 2 de 2», en Documentos."
    And the section "Documentos" links "Parte 2 de 2"

  @id:cannot-be-divided @unit
  Scenario: A piece that cannot be divided is named instead of failing the card
    Given a spec of a delivery with one scenario that alone takes 900000 bytes
    When that spec is asked for in English
    Then the answer is 200 and says "“Two refunds at the same time” takes 879 KB and cannot be shown here."
    And every other scenario of the spec is shown

  @id:part-that-is-not-there @unit
  Scenario: A part the card no longer has is not found
    Given a card in two parts
    When its part 3 is asked for
    Then the answer is "not found"

  @id:division-is-logged @unit
  Scenario: Dividing a card leaves its key in the log
    Given the card "i-1" takes 1000000 bytes
    When it is asked for twice without changing
    Then the log holds one line with "view divided: key=card:i-1", its bytes, the budget and the number of parts
    And it holds none of the words of the card

  @id:refusal-is-logged @unit
  Scenario: A refusal for size leaves the whole key in the log
    Given the screen "task:t-1" takes more than 761856 bytes
    When it is asked for
    Then the answer is 413 "payload_too_large"
    And the log holds "view rejected: key=task:t-1 status=413 reason=payload_too_large", its bytes and the budget

  @id:cards-left-out-of-home-are-logged @unit
  Scenario: A card the home leaves out for its size is logged and opens apart
    Given the first card of the home takes 700000 bytes and the home with it does not fit
    When the home is asked for
    Then the answer is 200 without that card inside, and the card opens from its own key
    And the log holds "view shortened: key=home" with the key of the card left out
