@spec:model-catalog.estimated-cost
@decision:an-estimated-cost-is-fixed-once
Feature: Codex and Antigravity tasks have an estimated cost
  Claude Code says what each session cost; Codex and Antigravity only say its tokens. For them
  Alondra multiplies the tokens by the price of the exact model and always marks the result as
  estimated. It uses the base price, with no surcharge for very long conversations. The cost Claude
  Code gives is never recalculated, not even with a price of the user's; only a session it gives no
  cost for is estimated. The estimate of a finished task is worked out once and stays, whatever
  happens to the price later. The tokens stay stored as they are.

  Background:
    Given "codex/gpt-6.1-sol" costs 2 dollars for a million input tokens, 10 for output, 0.10 for cache reads and 2.50 for cache writes

  @id:codex-task @unit
  Scenario: A finished Codex task shows its estimated cost
    Given a finished task that spent 400000 input, 100000 output and 20000000 cache read tokens on "codex/gpt-6.1-sol"
    When its detail is shown
    Then the fact "Coste" reads "3,80 $ · estimado" in Spanish
    And the fact "Cost" reads "$3.80 · estimated" in English

  @id:earlier-tasks @unit
  Scenario: Codex tasks that finished before this version get their cost
    Given a store of an earlier version with 150 finished tasks on "codex/gpt-6.1-sol", their tokens kept and no cost
    When the daemon starts for the first time with this version, with no network
    Then the 150 tasks have an estimated cost at the price known then
    And their tokens and the costs of the Claude tasks are as they were

  @id:started-again-halfway @unit
  Scenario: A restart while the earlier tasks are priced counts none twice
    Given the daemon is stopped after pricing 60 of 150 earlier tasks
    When it starts again and the price of "codex/gpt-6.1-sol" is now twice as high
    Then the first 60 keep their cost and the other 90 have one at the new price
    And a third start changes none

  @id:fixed-once @unit
  Scenario Outline: The cost of a finished task does not move with the price
    Given a finished task with an estimated cost of 3.80 dollars
    When <change>
    Then its estimated cost is still 3.80 dollars

    Examples:
      | change                                           |
      | the catalog corrects the price of its model      |
      | LiteLLM's list changes the price of its model    |
      | the user writes a price for its model            |
      | its model disappears from every source of prices |

  @id:while-it-runs @unit
  Scenario: A running task shows what it has cost so far
    Given a running task that has spent 500000 input tokens on "codex/gpt-6.1-sol"
    When it spends 500000 more and its detail is shown in English
    Then the fact "Cost" reads "$2.00 · estimated"
    And when the task ends its cost is fixed with the price of that moment

  @id:worked-on-again @unit
  Scenario: A task that goes on after it ended prices only what is new
    Given a finished task whose 1000000 input tokens were estimated at 2 dollars
    And the input price of its model is now 4 dollars
    When the task is reopened, spends 1000000 input tokens more and ends
    Then its estimated cost is 6 dollars

  @id:first-price-later @unit
  Scenario: A task that ended with no price gets its cost when the first one appears
    Given a task that ended with 1000000 input tokens on "codex/gpt-9-nova", which has no price
    When an update brings an input price of 3 dollars and a later one changes it to 5
    Then its estimated cost is 3 dollars

  @id:no-price-after-90-days @unit
  Scenario: A task added up into its week keeps no price
    Given a task that ended 91 days ago with no price for its model and has been added into its week
    When the first price of its model appears
    Then the week's cost is as it was and its tokens still count

  @id:claude-code-says-it @unit
  Scenario: The cost Claude Code gives is kept
    Given a finished task whose session cost 1.20 dollars according to Claude Code on "claude-opus-5-6"
    And the user's file has a price ten times higher for "claude/claude-opus-5-6"
    When its detail is shown in English
    Then the fact "Cost" reads "$1.20"

  @id:claude-code-does-not-say-it @unit
  Scenario: A Claude session with no cost is estimated
    Given a finished task with 1000000 input tokens on "claude-nova-9", for which Claude Code gave no cost
    And the catalog prices "claude/claude-nova-9" at 4 dollars for input
    When its detail is shown in English
    Then the fact "Cost" reads "$4.00 · estimated"

  @id:part-of-the-cost @unit
  Scenario Outline: A task that used several models says which part is estimated or missing
    Given a finished task that cost 2.10 dollars according to Claude Code and also ran on Codex with <codex part>
    When its detail is shown
    Then the fact "Coste" reads "<spanish>" in Spanish
    And the fact "Cost" reads "<english>" in English

    Examples:
      | codex part                              | spanish                          | english                           |
      | an estimate of 1.10 dollars             | 3,20 $ · 1,10 $ estimados        | $3.20 · $1.10 estimated           |
      | 1200000 tokens of a model with no price | 2,10 $ · 1,2 M tokens sin precio | $2.10 · 1.2M tokens with no price |

  @id:each-stage @unit
  Scenario: Each execution of a task in stages marks its own estimate
    Given a finished task whose author cost 0.90 dollars according to Claude Code and whose implementer ran on "codex/gpt-6.1-sol" with an estimate of 1.10 dollars
    When its detail is shown in Spanish
    Then the fact "1. Autor" ends with "0,90 $"
    And the fact "2. Implementador" ends with "1,10 $ estimado"

  @id:codex-cache-writes @unit
  Scenario: What Codex writes to its cache is counted
    Given a Codex thread whose reading of the turn goes from 0 to 1000000 input tokens, 600000 of them read from the cache and 200000 written to it, and 0 output tokens
    When its spend is recorded
    Then it is 200000 input, 600000 cache read and 200000 cache write tokens
    And its estimated cost is 0.96 dollars
