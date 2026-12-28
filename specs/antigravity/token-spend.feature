@spec:antigravity-turns.token-spend
Feature: What an Antigravity task spends in tokens
  When agy answers a prompt it says the tokens of that turn: input, output, cache reads and cache
  writes, apart from the tokens it thought with. Alondra adds them to the task under the model the
  turn ran on, like those of Claude and Codex. Input never includes the cache reads. Some versions
  count the thinking inside the output and others apart; the total agy gives tells which.

  @id:each-turn-adds @unit
  Scenario: The tokens of each turn are added to the task
    Given a task on "gemini-4-neon" whose first turn answers 17335 input, 40 output and 0 cache read tokens, with a total of 17375
    When its second turn answers 2184 input, 75 output and 15278 cache read tokens, with a total of 17537
    Then the task has spent 19519 input, 115 output and 15278 cache read tokens on "antigravity/gemini-4-neon"

  @id:thinking-counts-once @unit
  Scenario Outline: Thinking tokens count once as output
    Given a turn that answers 1000 input, <output> output and 60 thinking tokens, with a total of <total>
    When its spend is recorded
    Then its output is <counted> tokens

    Examples:
      | output | total | counted |
      | 75     | 1075  | 75      |
      | 15     | 1075  | 75      |

  @id:each-model-apart @unit
  Scenario: A task that changes model keeps each one's tokens
    Given a task whose first turn ran on "gemini-4-neon" and whose second ran on "claude-opus-5-6"
    When both turns answer with their tokens
    Then each turn's tokens are under its own model

  @id:read-twice-counts-once @unit
  Scenario: A turn read again after a restart counts once
    Given a turn whose tokens were recorded
    When the daemon restarts and reads the answer of that turn again
    Then the task's tokens are the same

  @id:nothing-said @unit
  Scenario Outline: A turn with no usable count adds nothing and still ends well
    Given a turn that ends with <usage>
    When its answer is read
    Then the turn ends as completed
    And the task's tokens are the same

    Examples:
      | usage                        |
      | no usage                     |
      | a usage with -5 input tokens |
      | a usage with the text "many" |
