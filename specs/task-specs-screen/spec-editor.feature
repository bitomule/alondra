@spec:task-specs-screen.spec-editor
@decision:specs-are-edited-as-sheets
Feature: The terminal edits the spec files of a Probata project
  This is the advanced view of the editor. Editing an element of the map opens its sheet, which
  "task-specs-screen.spec-sheet" describes; the text of the file opens with F2 from a sheet, and by
  itself for what has no sheet.

  It shows one spec file with its line numbers and colours, and under it what Probata says
  about the place of the cursor: the problem of its line or the explanation of the name there. It
  checks, completes and explains with the Probata library the terminal links, over the whole
  project with the user's text laid over it, so writing never waits for Alondra. Alondra keeps the
  text when the user asks for the preview and when they leave the editor.

  Probata completes and explains ".feature" files. The ".toml" files and the decisions get colours
  and problems. Diagrams and mockups are not edited here: a change to them is asked of the agent.

  Probata writes its problems, its explanations and what each completion is only in English. Alondra
  puts them in the user's language, so everything on screen is in it. Two things stay as they are in
  every language: what the author of the specs wrote, such as titles, steps, names and ids, and the
  words of the language of the specs, such as "Rests on:", "then" and "@unit".

  Background:
    Given a Probata project whose tests "unit" runs, with "specs/billing/refunds.feature" and the decision "hold-payments" of "billing"
    And the editor open on "specs/billing/refunds.feature" from the map of a plan that waits

  @id:announces-the-editor @bazel
  Scenario: The terminal says that it has the editor
    Given a daemon that supports "spec_editor"
    When the terminal asks for the view of a card
    Then its request announces "probata_map" and "spec_editor"

  @id:opens-the-text-of-the-task @bazel
  Scenario: The editor opens the specs of the task as they are now
    Given a file the commit of the task has, another the plan proposes, and a third with a saved edit
    When each is opened in the editor
    Then the first shows the text of the commit, the second the proposed text and the third the text of the edit
    And a spec file its agent changed in the worktree without committing it shows the text of the commit

  @id:a-large-project-opens @bazel
  Scenario: The specs of a large project arrive in parts
    Given a project with 2 MB of spec files
    When a file is opened from its map
    Then Alondra sends them in at most 4 answers, each within the size any view may have, and the file that was asked for comes in the first
    And the user can write as soon as the first arrives, and problems show once the last does

  @id:colours @bazel
  Scenario Outline: The text is coloured by what it is
    When <file> is drawn
    Then <pieces> each have a colour of their own, in the light and in the dark theme, and the text on screen is the text of the file, character by character

    Examples:
      | file                 | pieces                                                                                                                                  |
      | a ".feature" file    | the tags, the keywords, the keys of a description, the tables, the quoted texts, the references between double brackets and the comments |
      | "specs/probata.toml" | the headers, the keys, the texts and the comments                                                                                       |
      | a decision           | its header, its keys and its headings                                                                                                   |

  @id:writing @bazel
  Scenario Outline: The editor writes as an editor does
    Given the text "Given a paid order" on the line of the cursor
    When the user <does>
    Then <result>

    Examples:
      | does                                                          | result                                                                    |
      | presses Enter at its end                                      | the new line starts with the same indent                                  |
      | pastes 3 lines with tabs and quotes                           | the 3 lines are in the text exactly as they were copied                   |
      | writes a word, deletes a line and presses Ctrl+Z twice        | the text is the one from before the two changes                           |
      | makes those two changes, undoes both and presses Ctrl+Y twice | the text is the one after the two changes                                 |
      | presses the arrows, Home, End, PgUp and PgDn                  | the cursor moves by character, line and page, and the text stays the same |
      | presses Ctrl+F and writes "refund"                            | the cursor goes to the next "refund", and Enter goes to the one after     |
      | presses q                                                     | the text holds "q"                                                        |

  @id:problems-as-you-write @bazel
  Scenario: A problem shows on its line without leaving the text
    When the user deletes the "Then" of a scenario
    Then the line Probata reports is marked, its message is under the text while the cursor is on that line, and the header counts "1 error" in English and «1 error» in Spanish
    And Ctrl+N goes to the next problem, also when it is in another file
    And writing the "Then" again removes the mark and the count

  @id:problems-in-every-kind-of-file @bazel
  Scenario Outline: A problem also shows in a ".toml" file and in a decision
    Given <file> open in the editor
    When the user writes <mistake> in it
    Then the line Probata reports is marked, its message is under the text while the cursor is on that line, and the header counts the problem

    Examples:
      | file                                              | mistake                                                       |
      | "specs/probata.toml"                              | a key Probata does not know                                   |
      | "specs/billing/refunds.toml"                      | that it depends on "nobody", a component that does not exist  |
      | the decision "specs/billing/adr/hold-payments.md" | in its header, that it supersedes "nobody", which does not exist |

  @id:one-check-per-change @bazel
  Scenario: Writing never waits for a check
    Given a check that is held until the test releases it
    When the user types 100 characters while it is held, and then it is released
    Then every character is on screen before the release
    And exactly one more check runs, on the text with the 100 characters, and what the first said of the old text is never shown
    And moving the cursor without changing the text runs no check

  @id:no-message-per-key @bazel
  Scenario: Writing sends nothing to Alondra
    When the user types 200 characters, accepts a completion, reads an explanation and goes to a definition and back
    Then the terminal has sent 0 requests since the specs of the project arrived

  @id:completion @bazel
  Scenario Outline: The editor offers what Probata says can go there
    When the user types <typed>
    Then a list with <offered> opens beside the cursor, each with what it is
    And writing more leaves only those that contain what is written, Enter or Tab writes the chosen one, and Esc closes the list and keeps the text

    Examples:
      | typed                        | offered                                            |
      | "@" over a scenario          | "unit", "capture", "decision:", "id:" and "spec:"  |
      | "@decision:" over a scenario | "hold-payments" with its title                     |
      | "[[" in a step               | the rules, terms and machines a reference can name |

  @id:completion-on-request @bazel
  Scenario: Ctrl+Space opens the list where nothing was typed yet
    Given the cursor at the start of an empty line of a scenario's description
    When Ctrl+Space is pressed
    Then the list offers the keys Probata reads there, "Rests on:" among them
    And in "specs/probata.toml" the line under the text says that there is nothing to complete here

  @id:explanation @bazel
  Scenario: The name under the cursor is explained
    When the cursor is on "@decision:hold-payments"
    Then the line under the text says what Probata says of it: that it is a decision, its title and its status

  @id:words-of-probata @bazel
  Scenario Outline: What Probata says is shown in the user's language
    Given the terminal in <language>
    When <moment>
    Then the screen shows <words>
    And the header, the notices and the row of keys are in <language>

    Examples:
      | language | moment                                                                 | words                                                                                       |
      | Spanish  | the list of completions is open after "@" over a scenario              | «ejecuta las pruebas» beside "unit", and «palabra clave» beside "decision:"                 |
      | English  | the list of completions is open after "@" over a scenario              | "runs the tests" beside "unit", and "keyword" beside "decision:"                            |
      | Spanish  | the cursor is on the scenario "partial-refunds/part", without a "Then" | «a la regla `partial-refunds/part` le falta un `then`»                                      |
      | English  | the cursor is on the scenario "partial-refunds/part", without a "Then" | "rule `partial-refunds/part` needs a `then`"                                                |
      | Spanish  | the cursor is on "@decision:hold-payments"                             | that it is a «Decisión», "billing/hold-payments", «aceptada» and its title as it is written |
      | English  | the cursor is on "@decision:hold-payments"                             | what Probata gives: "ADR", "billing/hold-payments", "accepted" and its title                |

  @id:every-sentence-of-probata @bazel
  Scenario: Every sentence of the Probata the terminal links has its Spanish
    Given an example of each sentence with which that version of Probata reports a problem, says what a completion is or explains a name
    When each is put in Spanish
    Then each gives a Spanish sentence of its own, with the names, the ids and the words of the language of the specs that the English one holds
    And in a problem that carries the English error of the reader of ".feature" files, of ".toml" files or of the disk, the Spanish one says that the file cannot be read there, without that error

  @id:sentence-without-spanish @bazel
  Scenario Outline: A sentence without its Spanish is never shown in English
    Given the terminal in Spanish and <sentence> that Alondra has no Spanish for
    When the editor shows it
    Then the user sees <shown>

    Examples:
      | sentence                                     | shown                                                                                       |
      | a problem of Probata with the code "P113"    | its line marked and «Probata señala un error en esta línea (P113)» under the text           |
      | what Probata says a completion is            | the completion in the list with its name alone, and it can be chosen as any other           |
      | an explanation of the name under the cursor  | «Probata no tiene una explicación en español de este nombre», and Ctrl+G goes to where it is |

  @id:definition @bazel
  Scenario: Going to a definition and back
    Given changes in "specs/billing/refunds.feature" and the cursor on "@decision:hold-payments"
    When Ctrl+G is pressed and then Ctrl+B
    Then the editor shows "specs/billing/adr/hold-payments.md" on the line Probata gives, and then the first file with its changes and the cursor where it was

  @id:any-file @bazel
  Scenario: Any spec file of the project can be opened
    When Ctrl+O is pressed, "recei" is written and Enter is pressed
    Then the editor shows "specs/billing/receipts.feature", and the changes of the other file are kept
    And the list holds every ".feature", ".toml" and decision Probata reads in the project, the ones already edited first and marked

  @id:too-large @bazel
  Scenario: A file too large for the editor opens to be read
    Given a spec file of 131,073 bytes
    When it is opened in Spanish
    Then the editor shows it whole, says «Este fichero pasa de 128 KiB: aquí solo se puede leer», and typing leaves it as it was

  @id:leaving-saves @bazel
  Scenario Outline: Leaving keeps what was written
    Given changes in 2 files
    When the user <leaves>
    Then the terminal sends Alondra those 2 files and nothing else, and opening the editor again shows both texts

    Examples:
      | leaves                              |
      | goes back to the map with Esc       |
      | asks for the preview with Ctrl+P    |
      | closes the terminal app with Ctrl+C |

  @id:nothing-changed @bazel
  Scenario: Leaving without changes saves nothing
    When the user types a word, undoes it and presses Esc
    Then the terminal sends 0 requests and the task holds no edit

  @id:save-that-does-not-arrive @bazel
  Scenario: A save that does not arrive loses nothing
    Given Alondra does not answer
    When the user goes back to the map with Esc
    Then the map shows at once, the terminal keeps the text and sends it again when the connection is back
    And closing the terminal app before that asks «Tu edición no se ha guardado. ¿Salir y perderla?» first

  @id:changed-in-another-terminal @bazel
  Scenario Outline: An edit saved from another terminal is not written over
    Given another terminal saved the same file after this one opened it
    When this one saves its text
    Then it asks «Has cambiado esta edición en otra terminal» with «Quedarme con este texto» and «Quedarme con el otro»
    And choosing <choice> leaves <text> in the edit

    Examples:
      | choice                    | text                           |
      | «Quedarme con este texto» | the text of this terminal      |
      | «Quedarme con el otro»    | the text of the other terminal |

  @id:specs-changed-meanwhile @bazel
  Scenario: The editor says that the file changed since the edit began
    Given a saved edit of "specs/billing/refunds.feature", which the agent then changed with a new plan
    When the editor opens it in Spanish
    Then it shows the user's text and the line «El original ha cambiado desde que empezaste: esta edición no se puede aplicar»
    And the text can still be copied and changed

  @id:another-probata @bazel
  Scenario Outline: With another version of Probata the editor only writes
    Given a terminal with Probata "0.9.0" and a daemon with Probata "<daemon>"
    When a file is opened in Spanish
    Then <help>

    Examples:
      | daemon | help                                                                                                                                                                                                |
      | 0.9.0  | problems, completions and explanations are on, and no notice is shown                                                                                                                              |
      | 0.9.1  | the notice «Esta terminal lleva otra versión de Probata (0.9.0; Alondra, 0.9.1): los errores se verán en la vista previa» is shown, with colours on and problems, completions and explanations off |

  @id:keys-in-the-help @bazel
  Scenario: Every key of the editor is in its help
    When the help is opened from the editor with F1 in English and in Spanish
    Then it lists each key the editor answers to, with what it does, and closing it returns to the same place of the text

  @id:narrow @bazel
  Scenario Outline: The editor fits the terminal
    Given a file with a line of 200 characters, 3 problems and a list of completions open
    When it is drawn at <size>
    Then the cursor, its line number, the list, the message under the text and the row of keys are all on screen, and no text is drawn over another

    Examples:
      | size                    |
      | 160 columns and 45 rows |
      | 80 columns and 24 rows  |

  @id:reads-well @capture
  Scenario: The editor and the preview read well in the real terminal
    Evidence: docs/captures/tui-spec-editor/*.png
    Criteria: each capture shows the real terminal with an invented project, with no text cut or overlapped
    Criteria: every text is in the language of the capture, what Probata says included; only the text of the spec files, with the names, the ids and the words of their language, is shown as it was written
    Criteria: the file, the state of the edit, the problems and the keys that matter now can be found at a glance
    Criteria: a problem and a change are told by a mark or a word, never only by a colour
    Given the terminal against the sandbox daemon, in English and in Spanish, in light and in dark, at 160 and at 80 columns
    When a file is edited with a problem, with the list of completions open and with an explanation, and the edit is previewed, applied and seen on the plan's card
    Then the captures show each of those moments
