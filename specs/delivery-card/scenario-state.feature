@spec:delivery-card.scenario-state
Feature: Each scenario of a delivery reads as its title and its state
  A delivery can carry dozens of scenarios. The card holds one row per spec with its counts, and
  the scenarios are drawn when a spec is opened from it. Each one shows folded: its title and one
  state, in plain words. Its steps, its tests and what a validator judged stay inside
  the fold, a tap or a key away. A state says whether a test showed it, a validator
  judged it, or nothing validated it yet, so what rests on an opinion is never read as
  a fact. Scenarios that are not validated come first, so what needs a look is on top.

  @id:every-scenario-folded @bazel
  Scenario: Every scenario starts folded
    Given a final delivery whose validation shows a spec of 26 scenarios, 3 of them not validated
    When that spec is opened from the card
    Then each of the 26 scenarios is folded, showing its title and its state
    And its steps, tests and judgments are shown only once it is unfolded

  @id:state-words @bazel
  Scenario Outline: The state of a scenario
    Given a final delivery with a spec that holds <scenario>
    When that spec is opened from the card in <language>
    Then that scenario's state reads "<state>"

    Examples:
      | scenario                                                       | language | state                   |
      | a scenario with a test whose every validation is valid         | Spanish  | Validado                |
      | a scenario with a test whose every validation is valid         | English  | Validated               |
      | a @judged scenario whose judgment is met and valid             | Spanish  | Por juicio              |
      | a @judged scenario whose judgment is met and valid             | English  | By judgment             |
      | a scenario with a validation out of date                       | Spanish  | Sin validar             |
      | a scenario with a validation out of date                       | English  | Not validated           |
      | a scenario the validator is checking now                       | Spanish  | Validando ahora         |
      | a @judged:capture scenario whose capture Alondra does not keep | Spanish  | Evidencia no disponible |

  @id:not-validated-first @bazel
  Scenario: What is not validated comes first
    Given a spec whose scenarios in file order are "a" validated, "b" not validated, "c" by judgment and "d" not validated
    When that spec is opened from the card of its delivery
    Then the scenarios come in the order "b", "d", "c", "a"

  @id:folded-header-in-every-client @bazel
  Scenario: The TUI, the iPhone and the Mac draw the folded scenario as its title and its state
    Given the card of a final delivery with 26 scenarios, 3 of them not validated and 2 by judgment, and the summary "Qué cambia para ti"
    When the card and each of its specs are drawn in the TUI, on the iPhone and on the Mac
    Then the summary comes before every other section of the card
    And each folded scenario of its specs shows its whole title and its state with its icon and colour, and 0 Gherkin steps
