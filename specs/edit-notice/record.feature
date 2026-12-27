@spec:edit-notice.record
@decision:the-daemon-tells-an-agent-the-rules-once
Feature: Which tasks worked with the notice
  To compare the tasks that worked with the notice with the ones before it, Alondra keeps which
  notices each task got: the part, the agent that got it and when. It keeps none of the text. The
  record stays as long as the task's other figures.

  @id:kept-per-task @unit
  Scenario: Every notice given is recorded once in its task
    Given a task whose agent got the notices of "refunds" and "invoices" and whose subagent got the one of "refunds"
    When the records of the task are read
    Then there are 3, each with the component, the agent that got it and the time

  @id:only-given @unit
  Scenario: Only a notice that reached its agent is recorded
    Given a task whose notice of "refunds" timed out and whose notice of "invoices" arrived
    When the records of the task are read
    Then there is 1, of "invoices"

  @id:outlives-the-session @unit
  Scenario: The record outlives the session
    Given a done task that got 1 notice and whose session and worktree are gone
    When its figures are read 60 days after it ended
    Then its cost, its steps, its steps that only look at files and its 1 notice are all there
