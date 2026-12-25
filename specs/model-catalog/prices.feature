@spec:model-catalog.prices
@decision:model-data-comes-from-two-public-files
Feature: Where the price of a model comes from
  A price is what a million tokens cost in dollars, apart for input, output, cache reads and cache
  writes. The first that exists is used: the one the user wrote in "models.toml" in Alondra's home,
  the one Alondra's catalog corrects, the public list of LiteLLM and the one that ships inside
  Alondra. A price belongs to one exact version of a model: a version nobody priced has no price,
  and it is never taken from its family. Of LiteLLM's list only the models of Claude, Codex and
  Antigravity are kept.

  @id:first-that-exists @unit
  Scenario Outline: The first price that exists is used
    Given the input price of "codex/gpt-9-nova" is <yours> in the user's file, <corrected> in the catalog, <litellm> in LiteLLM's list and <shipped> inside Alondra
    When its price is asked for
    Then its input price is <used> and its source is "<source>"

    Examples:
      | yours | corrected | litellm | shipped | used | source    |
      | 1     | 2         | 3       | 4       | 1    | yours     |
      | none  | 2         | 3       | 4       | 2    | corrected |
      | none  | none      | 3       | 4       | 3    | litellm   |
      | none  | none      | none    | 4       | 4    | shipped   |

  @id:no-price-is-not-zero @unit
  Scenario: A model nobody priced has no price
    Given "codex/gpt-9-nova" in no source of prices
    When its price is asked for
    Then it has none
    And a task that spent 1200000 tokens on it reads "1,2 M tokens · sin precio" in Spanish and "1.2M tokens · no price" in English

  @id:exact-version-only @unit
  Scenario Outline: A price is never taken from another version
    Given prices for "codex/gpt-6.1-sol" and "claude/claude-opus-5-6" and for no other model
    When the price of "<model>" is asked for
    Then the answer is <answer>

    Examples:
      | model                      | answer                           |
      | codex/gpt-6.1-sol          | the price of "gpt-6.1-sol"       |
      | codex/gpt-7                | no price                         |
      | claude/claude-opus-5-6[1m] | the price of "claude-opus-5-6"   |
      | claude/claude-opus-5-7     | no price                         |

  @id:only-the-three-providers @unit
  Scenario: Only the models Alondra can use are kept from LiteLLM's list
    Given a list with "claude-opus-5-6" of "anthropic", "gpt-6.1-sol" of "openai", "gemini/gemini-4-argon" of "gemini", "kyma/gemini-4-argon" of "kyma" and "mistral-large" of "mistral"
    When it is downloaded
    Then the saved file holds "claude-opus-5-6", "gpt-6.1-sol" and "gemini-4-argon" and nothing else

  @id:claude-through-antigravity @unit
  Scenario Outline: A model Antigravity offers takes the public price of its maker
    Given LiteLLM's list prices "<listed>"
    When the price of "<model>" is asked for
    Then it is the one of "<listed>"

    Examples:
      | model                       | listed                |
      | antigravity/claude-opus-5-6 | claude-opus-5-6       |
      | antigravity/gemini-4-argon  | gemini/gemini-4-argon |

  @id:once-a-day @unit
  Scenario: LiteLLM's list is asked for once a day at most on its own
    Given LiteLLM's list was asked for at 08:00
    When the automatic checks of 14:00, 20:00 and 02:00 run, and then the one of 08:00 the next day
    Then the list is asked for again only at 08:00 the next day
    And that request carries the ETag of the saved list in "If-None-Match"

  @id:bad-entry-is-skipped @unit
  Scenario Outline: A price that makes no sense is skipped and the rest is used
    Given a list where "gpt-9-nova" has <fault> and "gpt-6.1-sol" is well formed
    When it is downloaded
    Then "codex/gpt-6.1-sol" has the price of the list
    And "codex/gpt-9-nova" takes its price from the next source that has one

    Examples:
      | fault                                              |
      | a negative input price                             |
      | the text "free" as its output price                |
      | no output price                                    |
      | an input price above 1000 dollars a million tokens |

  @id:unusable-list-keeps-the-last @unit
  Scenario Outline: A list that cannot be used leaves the last good one
    Given a saved list that prices "gpt-6.1-sol"
    When a new one is asked for and <answer>
    Then "codex/gpt-6.1-sol" keeps its price and the saved file has the same bytes

    Examples:
      | answer                                                    |
      | there is no network                                       |
      | what arrives is not JSON                                  |
      | what arrives is over 32 MiB                               |
      | what arrives has no model of Claude, Codex or Antigravity |

  @id:no-cache-price @unit
  Scenario: Cache tokens with no price of their own cost as input
    Given a model whose price is 2 for input and 10 for output, with none for cache reads or cache writes
    When 1000000 cache reads and 1000000 cache writes are priced
    Then they cost 4 dollars

  @id:your-price-in-a-file @unit
  Scenario: The user's price is read from its file without a restart
    Given a running daemon and no file "models.toml" in Alondra's home
    When the user writes it with '[prices."codex/gpt-6.1-sol"]', "input = 1.5" and "output = 8"
    Then the next price asked for "codex/gpt-6.1-sol" is 1.5 for input and 8 for output, with the source "yours"
    And an update of the catalog or of LiteLLM's list leaves it as it is

  @id:your-price-is-wrong @unit
  Scenario Outline: A mistake in the user's file is said and breaks nothing
    Given the user's file has <mistake>
    When Settings is opened in Spanish
    Then "Modelos y precios" says "<said>"
    And "codex/gpt-6.1-sol" has the price of the next source

    Examples:
      | mistake                                | said                                                              |
      | an input of -1 for "codex/gpt-6.1-sol" | Tu precio de GPT-6.1 Sol no vale: input tiene que ser mayor que 0 |
      | no output for "codex/gpt-6.1-sol"      | Tu precio de GPT-6.1 Sol no vale: falta output                    |
      | a line that is not TOML                | No se puede leer models.toml: se usan los demás precios           |

  @id:priced-from-memory @unit
  Scenario: Showing costs reads no file
    Given a daemon that has read its catalog and prices, and 1000 finished tasks
    When the task list, one task and the metrics are built 10 times
    Then the files of the catalog and of LiteLLM's prices are read 0 times and no request is sent
