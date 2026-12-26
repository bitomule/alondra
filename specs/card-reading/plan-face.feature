@spec:card-reading.plan-face
@decision:card-detail-order
Feature: A plan card says its plan on its face
  A card that asks to approve a plan is read and decided without opening anything else. Its face
  says the headline of the summary of its specs or, without one, what the plan tells in prose first,
  up to 280 characters, then up to five of its points,
  each up to 100 characters, and how many more there are. The points are the plan's checklist, or
  its list when it has no checklist. With nothing to read in the plan there is nothing to approve.
  The task is named once, and a task's own plan card never says that it blocks that task.

  @id:face-says-the-plan @unit
  Scenario: The face of the card says the context and the points of the plan
    Given a plan card whose plan tells "Validation records every test. It is slow." and lists "Record only judgments" and "Cover it with tests"
    When its card is built
    Then its message holds that text followed by the two points
    And it offers "Approve"

  @id:face-says-the-summary @unit
  Scenario: The face of a plan with specs says the headline of their summary
    Given a plan card whose specs have a summary with the headline "Validation records only judgments", and whose plan lists "Record only judgments" and "Cover it with tests"
    When its card is built
    Then its message holds that headline followed by the two points
    And it offers "Approve"

  @id:numbered-points @unit
  Scenario: A plan written as a numbered list says its points
    Given a plan card whose plan is a numbered list of "Split the lexer" and "Add tests"
    When its card is built
    Then its message lists both points
    And it offers "Approve"

  @id:five-points @unit
  Scenario: A long plan lists five points and counts the rest
    Given a plan card whose plan has eight points
    When its card is built in Spanish
    Then its message lists the first five points and then "y 3 más"

  @id:long-text-is-cut @unit
  Scenario: Long prose and long points are cut
    Given a plan card whose plan tells a paragraph of 400 characters and lists a point of 150
    When its card is built
    Then its message shows the first 279 characters of the paragraph followed by "…"
    And it shows the first 99 characters of the point followed by "…"

  @id:nothing-to-approve @unit
  Scenario: A plan with nothing to read offers no approval
    Given a plan card whose plan holds only a heading and a code block
    When its card is built
    Then it does not offer "Approve"

  @id:task-named-once @unit
  Scenario: A plan card names its task once and does not block itself
    Given a plan card titled with the name of its task, which waits for the user
    When its card is built
    Then the line under its title does not repeat the name of the task
    And it does not say that it blocks that task
