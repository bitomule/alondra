@spec:spec-map-apps.captures
@decision:task-specs-screen/spec-cards-open-on-their-summary
Feature: The map of the specs reads well on the iPhone and the Mac
  The captures of the apps are judged before the change ships: the same invented plan and delivery,
  in both languages and both appearances, on both devices. They are what the pull request shows, and
  they are apart from the snapshots of the tests, which keep one variant of each view: English,
  light and the default text size.

  @id:captures-judged @capture
  Scenario: The captures of the plan, the delivery and a project without specs read well
    Evidence: docs/captures/spec-map-apps/*.png
    Criteria: there is one sheet of captures per app, appearance and language, eight in all, and each sheet holds every screen listed
    Criteria: no text is cut off or overlaps
    Criteria: every change and every state says its word beside its mark
    Criteria: a changed scenario can be understood from its capture alone: what it said before and what it says now
    Criteria: diagrams and mockups are drawn, and no capture shows Mermaid text
    Criteria: every diagram drawn from the specs says so under its title, and its list says the same as its drawing
    Criteria: the Spanish sheets read as Spanish, and both apps say the same
    Given an invented Probata project with a plan card that waits, a final delivery with a scenario out of date, and a plan card of a project without specs
    When the iPhone app and the Mac app are captured in English and in Spanish, in light and in dark: the plan card with the summary of its specs, the map's summary, a component, that component with its diagram as a list, a changed spec with its diff, a changed scenario, a new scenario with a diagram and a mockup, the bar with 2 requested changes, their list, the delivery card, a scenario of the delivery and the card without specs
    Then no text is cut off or overlaps
    And every change and every state says its word beside its mark
    And a changed scenario can be understood from its capture alone
    And both apps say the same in both languages
