@spec:diagram-marks.guidance
@decision:marks-are-mermaid-classes-and-symbols
Feature: Agents know how to mark a change in a diagram

  @id:explains-marks @review
  Scenario: The instructions of the agents explain the marks
    Criteria: they ask for one diagram holding the before and the after, with only the neighbours needed to understand the change
    Criteria: they show the three classDef lines with their symbols "+", "~" and "−", readable on GitHub in light and in dark, and how an arrow is marked by its label
    Criteria: they say that a sequence diagram carries the symbol in the message text
    Criteria: they say that boxes without a change carry no mark
    Given the skills "alondra" and "spec-design"
    When a person reads them
    Then they ask for one diagram holding the before and the after, with only the neighbours needed to understand the change
    And they show the three classDef lines with their symbols and how an arrow is marked
    And they say that a sequence diagram carries the symbol in the message text
