Feature: Design choices
  An agent may draw several designs of a screen and let the user choose, when seeing them helps to
  decide. It is a tool the agent has, never a step it owes: nothing checks for it, and no plan or
  delivery is refused for lacking it. It works in any project, with the question card that exists.

  @agent
  Scenario: The guide offers several designs and never requires them
    Criteria: it says the agent decides whether several drawn designs help, and that no plan or delivery needs them
    Criteria: it says when they are worth it (a new screen or a redesign with ways that differ in what the user sees first or does) and when they are not (a small change, a fix, a screen that follows a pattern the app already has)
    Criteria: it says that when the user asks for several designs the agent presents them
    Criteria: it says to send one question with two or three designs, one image attached per design and named like its option, what changes in each one, and the recommended one with its reason
    Criteria: it says to draw them with the same invented content and size, by any means the project has, in a folder git ignores
    Criteria: it names no project, platform or drawing tool as required
    Given the guide of the agents
    When it says how to show several designs of a screen
    Then it says when they help, how to present them and that they are optional

  @bazel
  Scenario: An image written in the text of a question is shown
    Given a question whose text cites the image "designs/compact.png" of the agent's worktree and the image "designs/gone.png", which does not exist
    When the agent sends the question
    Then the text of its card cites the copy of "designs/compact.png" that Alondra keeps
    And the agent is told that "designs/gone.png" was not copied because there is no such file

  @capture
  Scenario: A question with several designs reads well in every app
    Evidence: docs/captures/design-choices/*.png
    Criteria: the terminal, the iPhone and the Mac each show the three designs as images, each with the name of its option
    Criteria: what changes in each design and which one is recommended can be read
    Criteria: on the iPhone the options do not hide the designs, which can be scrolled into view
    Criteria: no text or image is cut off or overlaps
    Given a question with three designs of one invented screen, one image per design and one option per design
    When it is captured in the terminal, on the iPhone and on the Mac, in light and in dark
    Then each capture lets the user compare the three designs and choose one
