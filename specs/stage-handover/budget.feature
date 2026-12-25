@spec:stage-handover.budget
@decision:a-stage-handover-references-the-plan-and-the-specs
@decision:a-window-is-the-one-its-provider-reported
Feature: What a handover's context may take in its destination model
  The context a new session starts from must fit the model it starts on. The model's context window
  is the one its account's catalog gives or, when the catalog gives none, as for Claude and Codex
  today, the last one a session of that account reported for that model. When nobody said it, the
  budget is 100,000 tokens: still well under the smallest window of the models Alondra runs. A task
  that moves to another account carries its record in what the new agent starts from while it fits;
  a record that does not fit goes whole to a file the new agent searches. So does a record over
  512 KB, about 175,000 tokens, though the model would hold it: one message to an agent takes 1 MiB
  at most.

  @id:unknown-window-holds-100000 @unit
  Scenario: A model with no known window takes a context of up to 100,000 tokens
    Given a destination model whose context window neither its account's catalog nor any session gave
    When a handover's context is estimated at 99,000 tokens
    Then the handover is prepared with that context whole

  @id:unknown-window-refuses-beyond @unit
  Scenario: A packet beyond 100,000 tokens does not fit a model with no known window
    Given a destination model whose context window neither its account's catalog nor any session gave
    When the packet of a change of role is estimated at 100,001 tokens
    Then the handover is refused because the context does not fit, needing 100,001 tokens with 100,000 available

  @id:known-window-budget @unit
  Scenario: A model with a known window takes its window less the answer reserve and the continuing message
    Given a destination model whose context window its account's catalog gives as 10,000 tokens
    And the message that continues the task is estimated at 3 tokens
    When a handover's context is estimated at 5,901 tokens
    Then the handover is prepared with that context whole
    And a packet of 5,902 tokens is refused because it does not fit, needing 5,902 tokens with 5,901 available

  @id:reported-window-used @unit
  Scenario: A handover uses the window a session reported for the model
    Given an account whose catalog offers "opus" without a context window
    And a session of that account asked to run "opus" reported a window of 1,000,000 tokens for "claude-opus-5-5"
    And a task whose record is estimated at 150,000 tokens
    When the task moves to "opus" on that account
    Then the new agent starts with the whole record in what it starts from
    And no start problem is raised for the task

  @id:reported-window-of-another-account @unit
  Scenario: A window reported on another account is not used
    Given a session of the account "work" reported a window of 1,000,000 tokens for "opus"
    And no session of the account "personal" reported a window for "opus"
    When a handover to "opus" on "personal" is prepared
    Then its budget is 100,000 tokens

  @id:reported-window-kept @unit
  Scenario: The last window reported survives a restart
    Given a session of an account reported a window of 200,000 tokens for "opus" and a later one 1,000,000 tokens
    When Alondra restarts
    Then a handover to "opus" on that account has a window of 1,000,000 tokens

  @id:record-that-does-not-fit @unit
  Scenario: A record that does not fit goes whole to a file
    Given a task whose record is estimated at 215,893 tokens
    And a destination model with a known window of 200,000 tokens
    When the task moves to that model on another account
    Then the new agent starts and no start problem is raised for the task
    And the file "task-records.md" of the task in Alondra's home holds the whole record
    And what the new agent starts from names the full path of that file and is estimated at no more than 16,000 tokens

  @id:record-over-one-message @unit
  Scenario: A record too long for one message goes whole to a file though the model holds it
    Given a task whose record is estimated at 215,893 tokens
    And a session of the destination account reported a window of 1,000,000 tokens for the destination model
    When the task moves to that model on that account
    Then the new agent starts and no start problem is raised for the task
    And the file "task-records.md" of the task in Alondra's home holds the whole record
    And what the new agent starts from names the full path of that file and is estimated at no more than 16,000 tokens
