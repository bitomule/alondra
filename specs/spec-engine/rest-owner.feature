@spec:spec-engine.rest-owner
@decision:rest-owner-names-its-dependencies
@decision:component-boundaries
Feature: One component may own every file no other component owns
  A repository that adopts specs piece by piece needs every file to have an
  owner from the first day, long before each part has a component of its own.
  A boundary that sets "owns_rest = true" owns, besides its own "owns"
  patterns, every listed file that no other component owns, that does not lie
  in the folders of specs, decisions or reference, that is not "alondra.toml"
  and that no ignore pattern matches. A file another component only names (as
  an input, a fixture, a test of its suites or its data) is still part of the
  rest: naming a file is not owning it. At most one component of a project
  owns the rest. The rest owner depends only on the components its
  "depends_on" names, like any other component, so a change to a file another
  component owns leaves its suites valid unless it names that component. Any
  component may depend on the rest owner. Later components are carved out of
  the rest by owning their files: the rest shrinks without editing its boundary.

  @id:rest-file-is-covered-by-it
  Scenario: A file no other component owns
    Given a project whose component "billing" owns "crates/billing/**" and whose component "legacy" sets owns_rest = true
    When "tools/report.py" and "crates/billing/src/lib.rs" are classified
    Then "tools/report.py" is "covered" by "legacy"
    And "crates/billing/src/lib.rs" is "covered" by "billing"

  @id:named-but-not-owned-is-rest
  Scenario: A file another component only names
    Given a project whose component "review" owns "docs/review.md" and names "crates/billing/src/**" as its inputs, and whose component "legacy" sets owns_rest = true
    When "crates/billing/src/lib.rs" is classified
    Then it is "covered" by "legacy"

  @id:spec-files-are-never-rest
  Scenario: The files of the specs and their ledger
    Given a project with specs in "specs", decisions in "docs/decisions", and a component "legacy" that sets owns_rest = true
    When "specs/billing/refunds.feature", "specs/ledger/billing/suites/unit.toml", "docs/decisions/refunds.md" and "alondra.toml" are classified
    Then each of them is "covered" by no component

  @id:recording-keeps-the-rest-valid
  Scenario: Recording a run of the rest owner keeps it valid
    Given a project whose component "legacy" sets owns_rest = true and has a suite "all" whose command ends with 0
    When "alondra spec run legacy" records the suite "all" and "alondra spec validate" runs right after
    Then the item "legacy/all" is "valid"

  @id:ignored-stays-ignored
  Scenario: A file an ignore pattern matches
    Given a project whose component "legacy" sets owns_rest = true with a suite "all", and whose ignore is ["Cargo.lock"]
    When "Cargo.lock" is classified, and when its bytes change
    Then it is "ignored" and the fingerprint of the suite "all" keeps its value

  @id:rest-file-changes-only-the-rest
  Scenario: Editing a file of the rest
    Given "billing" owns "crates/billing/**" with a suite "unit" and "legacy" sets owns_rest = true with a suite "all"
    When the bytes of "tools/report.py" change
    Then the fingerprint of the suite "all" changes and the fingerprint of the suite "unit" keeps its value

  @id:other-component-leaves-the-rest
  Scenario: Editing a file of a component the rest owner does not name
    Given "billing" owns "crates/billing/**" with a suite "unit" and "legacy" sets owns_rest = true with a suite "all" and depends_on = []
    When the bytes of "crates/billing/src/lib.rs" change
    Then the fingerprint of the suite "unit" changes and the fingerprint of the suite "all" keeps its value

  @id:any-component-changes-the-rest
  Scenario: Editing a file of a component the rest owner names
    Given "billing" owns "crates/billing/**" with a suite "unit" and "legacy" sets owns_rest = true with a suite "all" and depends_on = ["billing"]
    When the bytes of "crates/billing/src/lib.rs" change
    Then the fingerprints of the suites "unit" and "all" both change

  @id:new-file-changes-the-rest
  Scenario: Adding a file nobody owns
    Given "legacy" sets owns_rest = true with a suite "all"
    When a file "tools/new.py" is added, and when it is removed again
    Then the fingerprint of the suite "all" changes on the addition and returns to the first value on the removal

  @id:carving-out-a-component
  Scenario: A new component takes files out of the rest
    Given a project whose component "legacy" sets owns_rest = true and where "tools/report.py" is "covered" by "legacy"
    When a component "reports" whose boundary owns "tools/report.py" is added and nothing else changes
    Then "tools/report.py" is "covered" by "reports"
    And the boundary file of "legacy" has the same bytes as before

  @id:rest-owner-with-no-patterns
  Scenario: A rest owner with no patterns of its own
    Given a boundary "legacy" with owns_rest = true and no "owns" key
    When the project is loaded and listed
    Then the project loads and "alondra spec list" gives "legacy" with owns_rest true and owns []

  @id:neither-owns-nor-rest-is-a-problem
  Scenario: A boundary that owns nothing at all
    Given a boundary with neither an "owns" key nor owns_rest = true
    When the project is loaded
    Then loading fails with "invalid_boundary" naming the boundary file

  @id:owns-rest-is-a-boolean
  Scenario: A value of owns_rest that is not true or false
    Given a boundary with owns_rest = "yes"
    When the project is loaded
    Then loading fails with "invalid_boundary" naming the boundary file and the line of "owns_rest"

  @id:second-rest-owner-is-a-problem
  Scenario: Two components that own the rest
    Given "legacy" and "misc" both set owns_rest = true
    When the project is loaded
    Then loading fails with "duplicate_rest_owner" naming the boundary file of "misc", the id that sorts last, and the line of its "owns_rest"

  @id:component-may-depend-on-the-rest
  Scenario: A component that depends on the rest owner
    Given "legacy" sets owns_rest = true with a suite "all" and depends_on = [], and "billing" owns "crates/billing/**" with a suite "unit" and depends_on = ["legacy"]
    When the project is loaded, and when the bytes of "tools/report.py" change
    Then the project loads with no problem
    And the fingerprints of the suites "all" and "unit" both change

  @id:depending-on-the-rest-is-a-cycle
  Scenario: The rest owner and a component that depend on each other
    Given "legacy" sets owns_rest = true and depends_on = ["billing"], and "billing" depends on "legacy"
    When the project is loaded
    Then loading fails with one "dependency_cycle" whose message lists "billing, legacy"

  @id:rest-regenerates-only-its-patterns
  Scenario: A rest owner cannot regenerate the rest
    Given "legacy" sets owns_rest = true, owns nothing else and regenerates "tools/**"
    When the project is loaded
    Then loading fails with "regenerates_outside_owns" naming the boundary file

  @id:rest-reads-each-file-once
  Scenario: Validating a large repository with a rest owner
    Given a project of 20000 listed files, 30 components and a rest owner with one suite
    When it is loaded and reported
    Then no path is read more than once
