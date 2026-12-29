@spec:spec-summaries.captures
@decision:what-the-user-decides-opens-with-a-summary
Feature: A plan, a result and its specs open with a summary that reads well
  The same invented plan, result and specs are captured in the three apps before the change ships.

  @id:reads-well @capture
  Scenario: The summary opens the three in every app
    Evidence: docs/captures/visual-summaries/*.png
    Criteria: a plan, a result and the specs of a plan are each captured on the iPhone, on the Mac and in the terminal
    Criteria: in each one the first thing to read is what changes, with a table or a diagram drawn, and why
    Criteria: no text is cut off or overlaps, and no capture shows Mermaid text
    Given an invented plan with specs, a plan without specs and a final result, each with a table or a diagram
    When they are captured in Spanish, in light and in dark, on the iPhone, on the Mac and in the terminal
    Then the first thing to read in each is what changes, shown by a drawn table or diagram, and why
    And no text is cut off or overlaps
