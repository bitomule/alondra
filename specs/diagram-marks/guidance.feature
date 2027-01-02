@spec:diagram-marks.guidance
@decision:marks-are-mermaid-classes-and-symbols
Feature: Agents know how to mark a change in a diagram

  @id:explains-marks @bazel
  Scenario: The instructions of the agents explain the marks
    Given the skills "alondra" and "spec-design"
    When their text is searched
    Then they ask for one diagram holding the before and the after, with only the neighbours needed to understand the change
    And they show the three classDef lines with their symbols "+", "~" and "−" and how an arrow is marked by its label
    And they say that a sequence diagram carries the symbol in the message text
    And they say that boxes without a change carry no mark
