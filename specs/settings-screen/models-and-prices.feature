@spec:settings-screen.models-and-prices
Feature: Settings shows the models, their prices and what changed
  "Models and prices" is a screen of Settings in the terminal, the iPhone and the Mac. It has the
  switch of the automatic update, "Update now", when it was last checked, what changed lately and
  the price of each model with where it comes from. It lists the models the user's accounts offer and
  those their tasks of the last 90 days used. It belongs to the Mac it is opened for: each Mac has
  its own switch, copy and prices. A price of the user's is written in a file of that Mac, and the
  screen says which.

  @id:price-and-its-source @bazel
  Scenario Outline: Each model says its price and where it comes from
    Given "claude-opus-5-6" costs 4 dollars for input and 20 for output, from <source>
    When the screen is built
    Then its row "Opus 5.6" reads "<english>" in English and "<spanish>" in Spanish

    Examples:
      | source                  | english                                      | spanish                                                |
      | the user's file         | $4.00 in · $20.00 out · your price           | 4,00 $ entrada · 20,00 $ salida · tu precio            |
      | the catalog             | $4.00 in · $20.00 out · corrected by Alondra | 4,00 $ entrada · 20,00 $ salida · corregido por Alondra |
      | LiteLLM's list          | $4.00 in · $20.00 out · LiteLLM              | 4,00 $ entrada · 20,00 $ salida · LiteLLM              |
      | the copy inside Alondra | $4.00 in · $20.00 out · included in Alondra  | 4,00 $ entrada · 20,00 $ salida · incluido en Alondra  |

  @id:row-with-no-price @bazel
  Scenario: A model with no price says so in its row
    Given an account that offers "codex/gpt-9-nova", which no source prices
    When the screen is built
    Then its row "GPT-9 Nova" reads "No price" in English and "Sin precio" in Spanish

  @id:says-what-the-prices-are-for @bazel
  Scenario: The list says its unit and how to change a price
    Given the screen in English and in Spanish
    When the list of prices is built
    Then its heading is "Prices per million tokens" and "Precios por millón de tokens"
    And its footer says that Claude tasks keep the cost Claude Code gives, and that the user's own prices go in "~/.alondra/models.toml"

  @id:which-models @bazel
  Scenario: The list has the models the user can use or has used
    Given an account that offers "claude-opus-5-6", a task of 10 days ago on "codex/gpt-6.1-sol", and "codex/gpt-6-luna" priced by LiteLLM and neither offered nor used
    When the screen is built
    Then it has the rows "Opus 5.6" and "GPT-6.1 Sol" and none for "gpt-6-luna"

  @id:what-changed @bazel
  Scenario Outline: What an update changed is listed with its day, newest first
    Given an update on 23 December that <change>
    When the screen is built in Spanish
    Then the first row under "Cambios recientes" reads "<text>" and is dated 23 December

    Examples:
      | change                                                            | text                                               |
      | adds "GPT-9 Nova", which an account offers, at 2 and 10 dollars   | GPT-9 Nova: nuevo, 2,00 $ entrada · 10,00 $ salida |
      | changes the price of "Opus 5.6" from 4 and 20 dollars to 3 and 15 | Opus 5.6: de 4,00 $ y 20,00 $ a 3,00 $ y 15,00 $   |
      | changes the name of "claude-nova-9" from "Nova 9" to "Nova Nine"  | Nova 9 se llama ahora Nova Nine                    |

  @id:changes-are-bounded @bazel
  Scenario: Only the last changes are kept
    Given 25 changes of models in the list
    When the screen is built
    Then "Recent changes" has the 20 newest
    And with no change yet it reads "Nothing has changed yet"

  @id:switch @bazel
  Scenario: The switch is kept and leaves the user's prices alone
    Given "Update automatically" on and a file "models.toml" with a price and a comment of the user's
    When the user turns it off and the daemon restarts
    Then the switch is off
    And the file keeps the user's price and comment
    And with no file at all the switch is on

  @id:update-now @bazel
  Scenario Outline: Updating now says how it ended
    Given the screen open in English
    When the user presses "Update now" and <outcome>
    Then while it runs the action reads "Updating…"
    And then the screen says "<said>"

    Examples:
      | outcome             | said                                                                |
      | the catalog changes | Updated just now                                                    |
      | nothing had changed | Up to date, checked just now                                        |
      | there is no network | Couldn't update: no connection. The last good copy is still in use. |

  @id:from-an-iphone @bazel
  Scenario: The iPhone changes only the switch and asks for the update
    Given a paired iPhone with the screen of a Mac open
    When it presses "Update now" and then the switch
    Then what it sends names the action and that Mac's daemon, with no address, no price and no file
    And a second Mac paired with the same iPhone keeps its switch

  @id:looks-right-everywhere @capture
  Scenario: The screen reads well in the terminal, the iPhone and the Mac
    Evidence: docs/captures/models-and-prices/*.png
    Criteria: every capture of the screen shows the switch, "Update now" or "Actualizar ahora", when it was last checked, the recent changes and the prices with their source
    Criteria: one capture shows an invented model with its name and price, received from a test catalog by an Alondra that was not updated
    Criteria: one capture shows a task with a cost marked as estimated
    Criteria: no text is cut off or overlaps another
    Given captures of a test Alondra with an invented catalog, in the terminal, the iPhone and the Mac, in English and in Spanish, and on the iPhone and the Mac in light and dark
    When a reader looks at them
    Then they find the switch, the action, the last check, the changes, the prices and their source without help
    And the invented model has its name and its price
