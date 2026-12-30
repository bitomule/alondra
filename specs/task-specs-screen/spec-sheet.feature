@spec:task-specs-screen.spec-sheet
@decision:specs-are-edited-as-sheets
Feature: The specs of a Probata project are edited as a sheet, without their syntax
  Editing an element of the map turns the panel where it is read into a sheet that can be written:
  its fields by their name, one line per step, and a list to choose from wherever the answer is not
  a text. The sheet and the text of the file are two views of the same edit, so what one writes the
  other shows. Problems are said beside the field they are about, in plain words and with a way out.

  The sheet covers scenarios, specs, the decisions and the state machines, whose sheet is in
  "task-specs-screen.state-sheet". The settings of the project, and a file Probata cannot read, are
  edited as text, as "task-specs-screen.spec-editor" says.

  Background:
    Given a Probata project whose component "billing" has the decision "Never more than what is left" and, in "specs/billing/partial-refunds.feature", the spec "Partial refunds" with the scenarios "Refund part of an order" and "Two refunds at once"
    And "Refund part of an order" starts from "a paid order of 30 EUR", with a table of 2 items, does "10 EUR are refunded", ends in "the customer receives 10 EUR" and "20 EUR are left to refund", and is proven by tests
    And the map of a plan that waits open in the terminal in Spanish, at 160 columns and 45 rows

  @bazel
  Scenario Outline: Edit opens the sheet of the element
    When e is pressed on <element>
    Then the panel where it was read shows its sheet, with the fields <fields> in that order, the cursor in the first, and the tree still beside it

    Examples:
      | element                                    | fields                                                                                  |
      | the scenario "Refund part of an order"     | «Título», «Partiendo de», «Cuando», «Entonces», «Cómo se comprueba» and «Se apoya en»    |
      | the spec "Partial refunds"                 | «Título», «Explicación», «De fondo» and «Se apoya en»                                    |
      | a decision the plan adds                   | «Título» and one per heading of its text, each by the words of that heading              |

  @bazel
  Scenario: The sheet shows no syntax
    When the sheet of "Refund part of an order" is drawn
    Then its panel holds the texts of the scenario, the names of its fields and its table as a table
    And the characters of the panel that come from the file are only those texts: its tags, keywords, bars, path and line numbers appear nowhere

  @bazel
  Scenario: In a narrow terminal the sheet takes the whole panel
    Given the terminal at 80 columns and 24 rows
    When e is pressed on "Refund part of an order"
    Then the sheet fills the panel of the map, under a line with the component and the spec it belongs to
    And the field of the cursor, the number of things to put right and the row of keys are on screen while the cursor goes through every field

  @bazel
  Scenario Outline: What has no sheet opens as text and says why
    When e is pressed on <element>
    Then the text of its file opens at its line, with <reason> above it

    Examples:
      | element                                                                  | reason                                                                              |
      | "specs/probata.toml"                                                     | «Los ajustes del proyecto se editan como texto»                                      |
      | the component "billing"                                                  | «Un componente se edita como texto; sus specs y decisiones tienen ficha»              |
      | a scenario of a file Probata cannot read                                 | «Este fichero tiene un error que impide leerlo: corrígelo aquí»                      |
      | a scenario of a file whose first line is "# language: es"                | «Las specs con las palabras clave en otro idioma se editan como texto»                |

  @bazel
  Scenario Outline: A field is written directly
    Given the sheet of "Refund part of an order" with the cursor <place>
    When the user <does>
    Then <result>

    Examples:
      | place                                             | does                                      | result                                                                                              |
      | at the end of "the customer receives 10 EUR"      | presses Enter and writes "by card"        | «Entonces» has 3 lines, "by card" the second of them                                                |
      | in an empty line of «Entonces»                    | presses Backspace                         | that line is gone and the cursor is at the end of the one above                                     |
      | in "20 EUR are left to refund"                    | presses Alt+Up                            | that line is above "the customer receives 10 EUR"                                                   |
      | on «+ otra condición»                             | presses Enter and writes "the shop is open" | «Partiendo de» has that line after "a paid order of 30 EUR" and its table                         |
      | in «Cuando»                                       | presses Tab                               | the cursor is in the first line of «Entonces»                                                       |
      | in an empty line of «Entonces»                    | pastes 3 lines                            | «Entonces» has those 3 lines in place of the empty one                                              |
      | in «Título»                                       | writes "q", presses Ctrl+Z and Ctrl+Y     | the title ends as it was after the "q"                                                              |

  @bazel
  Scenario: A long line is read whole
    Given a step of 300 characters
    When the sheet that holds it is drawn at 160 and at 80 columns
    Then its 300 characters are on screen at once, in as many rows as they take, and the cursor moves through them by row

  @bazel
  Scenario Outline: A table is written by cells
    Given the cursor in the cell "20" of the table of "a paid order of 30 EUR", the last of its row
    When the user <does>
    Then <result>

    Examples:
      | does                                         | result                                                                    |
      | writes "5" at its end                        | the cell holds "205", and the columns are aligned                         |
      | presses Enter                                | there is an empty row below, with the cursor in its first cell            |
      | presses Tab                                  | the cursor is in the first cell of the next row                           |
      | writes a bar                                 | the cell stays "20" and under it reads «Una celda no puede llevar barras»       |

  @bazel
  Scenario: The cases of a scenario are a table of their own
    Given a scenario with the examples "paid" and "refunded" in 3 rows, and "<paid>" in its «Partiendo de»
    When its sheet is opened and the column "paid" is renamed "price"
    Then the sheet holds «Casos» after «Entonces», with 2 columns and 3 rows
    And the step says "price" in the colour of a column, and the file holds "<price>" in the step and "price" in the header of the examples

  @bazel
  Scenario Outline: How a scenario is checked is chosen from a list
    When «Cómo se comprueba» is opened on "Refund part of an order" and <choice> is chosen
    Then the scenario is <kept>, and the sheet <fields>

    Examples:
      | choice                                  | kept                                            | fields                                                          |
      | «Con tests automáticos»                 | proven by tests, as it was                       | holds neither «Qué se mira» nor «Ficheros que se miran»          |
      | «Lo revisa un agente»                   | tagged "@agent"                                  | gains «Qué se mira», with the cursor in it                       |
      | «Lo revisa una persona»                 | tagged "@person"                                 | gains «Qué se mira», with the cursor in it                       |
      | «Se ve en una captura»                  | tagged "@capture"                                | gains «Qué se mira» and «Ficheros que se miran»                  |
      | «Se ve en un vídeo»                     | tagged "@video"                                  | gains «Qué se mira» and «Ficheros que se miran»                  |

  @bazel
  Scenario: With several programs that run tests, the list names each one
    Given a project with the runners "bazel" and "apps"
    When «Cómo se comprueba» is opened on a scenario tagged "@bazel"
    Then the list holds «Con tests automáticos (apps)» and «Con tests automáticos (bazel)», the second marked as the current one
    And what the spec above it already says is shown with «de la spec» and cannot be taken out there

  @bazel
  Scenario: A decision is chosen by its title
    When Enter is pressed on «+ otra decisión» of "Refund part of an order" and "left" is written
    Then the list holds "Never more than what is left" by its title, and none of the decisions whose title lacks "left"
    And choosing it writes its reference in the file, and the sheet shows its title

  @bazel
  Scenario Outline: Changing the title renames the element
    Given the sheet of <element>
    When its title is changed to <title> and the cursor leaves the field
    Then <result>

    Examples:
      | element                                                                    | title                          | result                                                                                                                        |
      | the scenario "Two refunds at once", which another spec refers to            | "Two refunds at the same time" | the edit holds the new title, and that reference with the new name                                                            |
      | the scenario "Two refunds at once"                                          | "Refund part of an order"      | under the title reads «Aquí ya hay otro con ese nombre», the written title stays and no reference changes                     |
      | the scenario "Two refunds at once"                                          | "···"                          | under the title reads «Un nombre necesita al menos una letra o un número», the written title stays and no reference changes   |
      | a decision the project already had                                          | anything                       | the title stays as it was, and under it reads «Esta decisión ya estaba en el proyecto: para cambiarla, sustitúyela»            |

  @bazel
  Scenario: What the sheet does not write is shown and stays
    Given a scenario with a diagram, a crossing of a boundary, the tag "@wip" and a comment over its second step
    When its sheet is opened and that second step is changed and moved up
    Then the sheet names the diagram, the crossing, the tag and the comment under «También tiene», with «c pide el cambio al agente; F2 lo abre como texto»
    And the file holds the four, the comment still over the step it was over

  @bazel
  Scenario: Only what was written changes in the file
    When one word of a step of "Refund part of an order" is changed and the sheet is left
    Then the file is the one it was, byte for byte, except that step

  @bazel
  Scenario: The sheet reads what Probata reads
    Given every spec file of this repository
    When the sheet of each of its scenarios, specs, decisions and state machines is opened and left without writing
    Then the title, steps, tables, cases, ways of checking and decisions of each sheet are the ones Probata gives for it
    And every file is the one it was, byte for byte

  @bazel
  Scenario: The text of the file is one key away
    Given the sheet of "Refund part of an order" with "by card" just written in «Entonces»
    When F2 is pressed, "today" is written after it in the text and F2 is pressed again
    Then the text opened with the cursor after "by card", and the sheet shows "by card today" with the cursor after it
    And Ctrl+Z pressed until the start gives back the file as it was before both changes

  @bazel
  Scenario: The text that cannot be read does not go back to the sheet
    Given the text of "Refund part of an order" opened with F2, in which a line Probata cannot read was written
    When F2 is pressed
    Then the text stays, with its line marked, and says «Corrige esta línea para volver a la ficha»

  @bazel
  Scenario Outline: A problem is said beside its field, with a way out
    Given <problem>
    When the sheet of that scenario is opened
    Then under <field> reads <says>, and below it <fixes>, each one a line the cursor reaches and Enter does

    Examples:
      | problem                                                          | field                     | says                                                         | fixes                                                                        |
      | a scenario without a "Then"                                       | «Entonces»                | «Falta decir qué pasa al final»                               | «Escribir el resultado»                                                      |
      | a scenario without a "When"                                       | «Cuando»                  | «Falta decir qué se hace»                                     | «Escribir la acción»                                                         |
      | a scenario that rests on "never-more-than-what-is-lef"            | «Se apoya en»             | «No hay ninguna decisión con ese nombre»                      | «Usar «Never more than what is left»», «Elegir otra decisión» and «Quitarla» |
      | a scenario tagged "@person" without criteria                       | «Qué se mira»             | «Falta decir en qué se fija quien lo revisa»                  | «Escribir qué se mira»                                                       |
      | a scenario tagged "@capture" without evidence                      | «Ficheros que se miran»   | «Falta decir qué captura hay que mirar»                       | «Escribir el fichero»                                                        |
      | a scenario with "<price>" in a step and no column of that name     | the step                  | «No hay ninguna columna «price» en los casos»                 | «Añadir la columna» and «Quitar los signos < y >»                            |
      | two scenarios of the spec with the title "Two refunds at once"     | «Título»                  | «Aquí ya hay otro con ese nombre»                             | «Cambiar el título»                                                          |

  @bazel
  Scenario: A problem without words of its own is still said and can be put right
    Given a scenario with a problem Probata reports and the sheet has no words for
    When its sheet is opened
    Then over the fields reads what Probata says in the user's language, and below it «Verlo en el texto», which opens the text on that line

  @bazel
  Scenario: Taking a way out puts the problem right
    Given the scenario that rests on "never-more-than-what-is-lef", with "1 cosa por arreglar" in its header
    When Enter is pressed on «Usar «Never more than what is left»»
    Then the file holds the reference of that decision, the problem and its ways out are gone and the header counts nothing to put right

  @bazel
  Scenario: Ctrl+N goes to the next thing to put right
    Given a problem in the scenario of the sheet and another in "Two refunds at once"
    When Ctrl+N is pressed twice
    Then the cursor is on the first way out of the first problem, and then the sheet of "Two refunds at once" is open with the cursor on the first way out of its own

  @bazel
  Scenario Outline: A new scenario starts from what is to be described
    When a is pressed on the spec "Partial refunds" and <start> is chosen
    Then a sheet opens with the cursor in an empty «Título», and its fields show in grey the hints <hints>

    Examples:
      | start                        | hints                                                                                                              |
      | «Algo que funciona»          | «la situación de partida», «lo que alguien hace» and «lo que consigue»                                              |
      | «Algo que se rechaza»        | «la situación en la que no se puede», «lo que alguien intenta», «se rechaza con el mensaje «…»» and «todo queda como estaba» |
      | «Lo mismo con varios datos»  | «lo que cambia en cada caso va en la tabla», with «Casos» holding 2 empty columns and 2 empty rows                   |
      | «Un límite»                  | «Casos» with 2 rows, whose hints are «justo en el límite» and «justo por encima»                                    |
      | «Algo que se mira»           | «lo que se ve», with «Lo revisa una persona» chosen and «Qué se mira» with the hint «en qué hay que fijarse»         |
      | «En blanco»                  | none, with «Partiendo de», «Cuando» and «Entonces» empty                                                            |

  @bazel
  Scenario: Hints are never part of the specs
    Given a new scenario started from «Algo que se rechaza»
    When only its title, «Cuando» and the first line of «Entonces» are written, and the sheet is left
    Then the end of the file holds a scenario with those three texts, and no hint nor empty step

  @bazel
  Scenario: A new sheet left without writing leaves nothing
    When a scenario is started from «Algo que funciona» and Esc is pressed
    Then the map shows the spec "Partial refunds" selected, the terminal sent 0 requests and the task holds no edit

  @bazel
  Scenario: What is still to be written is not an error
    Given a new scenario whose title was just written
    When the cursor is in «Cuando», which is still empty
    Then «Cuando» and «Entonces» show their hints, and the header counts nothing to put right
    And once the cursor leaves «Cuando» empty, under it reads «Falta decir qué se hace»

  @bazel
  Scenario Outline: What is added opens in its sheet
    When a is pressed on <element>, <choice> is chosen and the title "Refund twice" is written
    Then the sheet of the new element opens, with that title and the cursor in <field>

    Examples:
      | element                 | choice          | field                              |
      | the component "billing" | «Una spec»      | «Explicación»                      |
      | the component "billing" | «Una decisión»  | the first field after its title    |
      | the group "Components"  | «Un componente» | «Explicación» of its first spec    |

  @bazel
  Scenario Outline: Leaving the sheet shows what was changed
    Given <state> in the sheet of "Refund part of an order"
    When Esc is pressed
    Then <result>

    Examples:
      | state                         | result                                                                                                                                    |
      | nothing written               | the map it was opened from shows, on that scenario, and the terminal sent 0 requests                                                       |
      | a changed result              | the edit is kept in Alondra and its map opens on that scenario, with «Antes» and «Ahora»                                                    |
      | a problem to put right        | the edit is kept in Alondra and the list of what is to be put right opens, each one by the title of its element                            |
      | a change, and Alondra silent  | the map it was opened from shows at once with «Guardando tu edición…», and the text is sent again when the connection is back              |

  @bazel
  Scenario: Writing in the sheet waits for nothing
    Given a check that is held until the test releases it
    When 200 characters are written in a step of the sheet while it is held
    Then every character is on screen before the release, and the terminal has sent 0 requests

  @bazel
  Scenario: With another version of Probata the sheet still writes
    Given a terminal with another version of Probata than the daemon
    When the sheet of "Refund part of an order" is opened and changed
    Then the change is written in the file, and in place of the problems reads the notice the text shows for two versions

  @bazel
  Scenario Outline: Every key of the sheet can be found
    Given the terminal in <language>
    When the cursor is on a line of text, on a table, on a list, on a «+» line and on a way out, and the help is opened with F1
    Then the row of keys says each time what Enter does there, and the help lists every key the sheet answers to, in <language>

    Examples:
      | language |
      | English  |
      | Spanish  |

  @capture
  Scenario: The sheet reads well in the real terminal
    Evidence: docs/captures/tui-spec-sheet/*.png
    Criteria: each capture shows the real terminal with an invented project, with no text cut or overlapped
    Criteria: every text of the terminal is in the language of the capture, and none of it is syntax of the spec files, except in the view as text
    Criteria: the field being written, what is to be put right and what Enter does can be found at a glance
    Criteria: a problem, a change and a hint are told by a mark or a word, never only by a colour
    Given the terminal against the sandbox daemon, in English and in Spanish, in light and in dark, at 160 columns by 45 rows and at 80 by 24
    When a scenario is written, a problem is put right, a scenario is added from «Algo que se rechaza», the states of an order are changed, and the edit is seen as text and as before and now
    Then the captures show each of those moments
