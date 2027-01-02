@spec:spec-map-apps.captures
@decision:task-specs-screen/spec-cards-open-on-their-summary
Feature: The map of the specs reads well on the iPhone and the Mac
  The tests of both apps draw the same invented plan and delivery. Their snapshots keep one variant
  of each view, English, light and the default text size, and the texts are compared in both
  languages.

  @id:captures-judged @bazel
  Scenario: The iPhone and the Mac draw every screen of the map of the specs
    Given an invented Probata project with a plan card that waits, a final delivery with a scenario out of date, and a plan card of a project without specs
    When the iPhone app and the Mac app draw the plan card with the summary of its specs, the map's summary, a component, that component with its diagram as a list, a changed spec with its diff, a changed scenario, a new scenario with a diagram and a mockup, the bar with 2 requested changes, their list, the delivery card, a scenario of the delivery and the card without specs
    Then every change and every state shows its word beside its mark
    And the changed scenario shows what it said before and what it says now
    And every diagram and mockup is drawn, and every diagram drawn from the specs says so under its title
    And both apps show the same texts of the plan, the specs and the delivery, in English and in Spanish
