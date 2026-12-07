@spec:spec-engine.generated-boundaries
@decision:generated-boundaries
@decision:component-boundaries
Feature: A boundary a tool writes says so, and needs no boundary scenario
  Some components are not designed by hand: a tool of the repository writes
  their boundary from something the repository already declares, such as its
  build graph. Such a boundary sets "generated" to the command that writes it.
  The engine does not ask a generated boundary for the scenarios tagged
  "@boundary:" that a boundary written by hand needs, because its promise is
  the spec of the tool that writes it; everything else (ownership, inputs,
  dependencies, suites, fingerprints) works as in any component. The engine
  never runs that command and knows nothing about what the tool reads.

  @id:generated-needs-no-boundary-scenario
  Scenario: A generated boundary without feature files
    Given a component "pkg-crates-billing" whose boundary sets generated = "make spec-components", owns "crates/billing/**" and has a suite "tests", and whose folder holds no feature file
    When the project is loaded and "alondra spec validate" runs
    Then the project loads with no problem
    And the report lists the item "pkg-crates-billing/tests" as "missing"

  @id:written-by-hand-still-needs-it
  Scenario: A boundary without generated and without feature files
    Given a component "billing" whose boundary owns "crates/billing/**" and does not set generated, and whose folder holds no feature file
    When the project is loaded
    Then loading fails with "boundary_without_scenario" naming "specs/billing/boundary.toml"

  @id:generated-is-a-command
  Scenario: A value of generated that is not a command
    Given one boundary with generated = true and another with generated = ""
    When the project is loaded
    Then loading fails with one "invalid_boundary" for each, naming its boundary file and the line of "generated"

  @id:listing-names-the-generator
  Scenario: The listing says which boundaries a tool wrote
    Given a component "pkg-crates-billing" with generated = "make spec-components" and a component "billing" without generated
    When "alondra spec list" runs
    Then it gives "pkg-crates-billing" with generated "make spec-components" and "billing" with generated null
