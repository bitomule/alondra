@spec:spec-engine.seen-in
@decision:a-scenario-names-where-it-is-seen
Feature: A scenario names the place where it can be seen
  A behaviour is proved only where it can be seen. A scenario declares the lowest
  place that shows it with "@seen-in:<place>": "test" (a test of the code),
  "snapshot" (the screen drawn inside a test, as an image or as text) or "app"
  (the running app). Places are ordered test, snapshot, app, and a proof from one
  place counts for that place and every place below it. A suite says where its
  tests look with "seen_in" in "boundary.toml", "test" when it says nothing. A
  place tagged on the feature is the place of every scenario of the spec that names
  none. A component whose boundary declares "screens" needs a place for every
  scenario; any other scenario without one is seen in "test". The place is left out
  of every fingerprint: whether a scenario is proved at its place is decided again
  on every reading, so adding or changing a place re-opens no validation.

  @id:tag-names-the-place
  Scenario Outline: A scenario tagged with its place
    Given a scenario tagged "<tag>"
    When the project is loaded
    Then the scenario is seen in "<place>"

    Examples:
      | tag               | place    |
      | @seen-in:test     | test     |
      | @seen-in:snapshot | snapshot |
      | @seen-in:app      | app      |

  @id:unknown-place-is-a-problem
  Scenario: A place the engine does not know
    Given a scenario tagged "@seen-in:browser"
    When the project is loaded
    Then loading fails with "unknown_tag" naming the feature file and the line of the tag

  @id:feature-place-is-the-default
  Scenario: The place of a feature applies to the scenarios that name none
    Given a spec tagged "@seen-in:snapshot" with a scenario tagged "@seen-in:app" and a scenario with no place
    When the project is loaded
    Then the first scenario is seen in "app" and the second in "snapshot"

  @id:suite-declares-its-place
  Scenario Outline: A suite says where its tests look
    Given a component whose suite "<suite>" declares <declaration>
    When the project is loaded
    Then that suite looks at "<place>"

    Examples:
      | suite  | declaration          | place    |
      | unit   | no place             | test     |
      | render | seen_in = "snapshot" | snapshot |
      | e2e    | seen_in = "app"      | app      |

  @id:unknown-suite-place-is-a-problem
  Scenario: A suite with a place the engine does not know
    Given a component whose suite "unit" declares seen_in = "browser"
    When the project is loaded
    Then loading fails with "invalid_boundary" naming the boundary file and the line of "seen_in"

  @id:screens-need-a-place
  Scenario: A component with screens and a scenario with no place
    Given a component whose boundary declares screens = ["task-detail"]
    And a scenario of its spec with no "@seen-in" tag, on it or on its feature
    When the project is loaded
    Then loading fails with "seen_in_required" naming the feature file and the line of the scenario

  @id:invalid-screen-id-is-a-problem
  Scenario: A screen whose name is not an identifier
    Given a component whose boundary declares screens = ["Task Detail"]
    When the project is loaded
    Then loading fails with "invalid_identifier" naming the boundary file and the line of "screens"

  @id:no-screens-no-place-needed
  Scenario: A component without screens
    Given a component whose boundary declares no screens and a scenario with no "@seen-in" tag
    When the project is loaded
    Then the project loads and the scenario is seen in "test"

  @id:proof-below-the-place
  Scenario Outline: Tests that look below the place of their scenario
    Given a scenario tagged "@seen-in:<place>" declared only by tests of suites that look at "<suites>"
    And every one of those suites passed at its fingerprint and the scenario is adequate at its fingerprint
    When the project is validated
    Then the "passes" item of the scenario is "<state>"

    Examples:
      | place    | suites         | state      |
      | snapshot | test           | seen_below |
      | snapshot | test, snapshot | valid      |
      | snapshot | app            | valid      |
      | app      | snapshot       | seen_below |
      | test     | test           | valid      |

  @id:judgment-reaches-its-place
  Scenario Outline: A judgment counts at the places it can see
    Given a scenario tagged "@seen-in:<place>" and "<judgment>", judged "met" at its fingerprint
    When the project is validated
    Then the "judged" item of the scenario is "<state>"

    Examples:
      | place    | judgment        | state      |
      | app      | @judged:capture | valid      |
      | app      | @judged:video   | valid      |
      | snapshot | @judged         | seen_below |
      | test     | @judged         | valid      |

  @id:report-names-the-places
  Scenario: The report says which place is missing
    Given a scenario tagged "@seen-in:app" declared only by a test of suite "unit", which looks at "test"
    When "alondra spec validate --json" reports it
    Then its item is "seen_below" with "seen_in" "app" and "suites" holding "unit" with "seen_in" "test"

  @id:place-left-out-of-fingerprints
  Scenario: Adding a place re-opens nothing
    Given a scenario whose "adequate" and "judged" entries hold their current fingerprints with verdict "met"
    When the tag "@seen-in:snapshot" is added to it
    Then its "adequate" and "judged" fingerprints are the same as before and both items stay "valid"

  @id:listed-with-its-place
  Scenario: The listing gives every place
    Given a component with screens ["task-detail"], a suite that looks at "snapshot" and a scenario seen in "app"
    When "alondra spec list --json" runs
    Then the component has "screens" ["task-detail"], the suite has "seen_in" "snapshot" and the scenario has "seen_in" "app"

  @id:canonical-order
  Scenario: Where the tag is written back
    Given a scenario whose tag line is "@boundary:surface @seen-in:app @evidence:shots/*.png @judged:capture @id:shown"
    And a spec whose tag lines are "@spec:billing.screen", "@seen-in:snapshot" and "@decision:keep-ledger"
    When the spec is written back
    Then the scenario's tag line is "@id:shown @judged:capture @evidence:shots/*.png @seen-in:app @boundary:surface"
    And the spec's tag lines are "@spec:billing.screen", "@decision:keep-ledger" and "@seen-in:snapshot", in that order
