@spec:spec-map-apps.captures
@decision:specs-open-as-one-map
Feature: The map of the specs reads well on the iPhone and the Mac
  A person judges the captures of the apps before the change ships: the same sample plan and
  delivery, in both languages and both appearances, on both devices.

  @id:captures-judged @judged:capture @evidence:specs/spec-map-apps/captures/*.png
  Scenario: The captures of the plan, the delivery and a project without specs read well
    Given a plan card with specs, a final delivery with 6 validated scenarios, 1 of them not validated, and a plan card of a project without specs
    When each is captured on the iPhone and on the Mac, in English and Spanish, light and dark: the card with its specs folded, the summary, a component, a spec, a changed scenario, the editor with its path, and the bar with 2 requested changes
    Then every text fits without being cut, every mark has its word, diagrams and mockups are drawn, the Spanish reads as Spanish and both devices say the same
