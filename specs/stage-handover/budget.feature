@spec:stage-handover.budget
@decision:a-stage-handover-references-the-plan-and-the-specs
Feature: What a handover's context may take in its destination model
  The context a new session starts from must fit the model it starts on. When the account's
  catalog does not give that model's context window, as for Claude, Codex and Antigravity today,
  the budget is 100,000 tokens: still well under the smallest window of the models Alondra runs.

  @id:unknown-window-holds-100000 @unit
  Scenario: A model with no known window takes a context of up to 100,000 tokens
    Given a destination model whose context window its account's catalog does not give
    When a handover's context is estimated at 99,000 tokens
    Then the handover is prepared with that context whole

  @id:unknown-window-refuses-beyond @unit
  Scenario: A context beyond 100,000 tokens does not fit a model with no known window
    Given a destination model whose context window its account's catalog does not give
    When a handover's context is estimated at 100,001 tokens
    Then the handover is refused because the context does not fit, needing 100,001 tokens with 100,000 available

  @id:known-window-budget @unit
  Scenario: A model with a known window takes its window less the answer reserve and the continuing message
    Given a destination model whose context window its account's catalog gives as 10,000 tokens
    And the message that continues the task is estimated at 3 tokens
    When a handover's context is estimated at 5,901 tokens
    Then the handover is prepared with that context whole
    And a context of 5,902 tokens is refused because it does not fit, needing 5,902 tokens with 5,901 available
