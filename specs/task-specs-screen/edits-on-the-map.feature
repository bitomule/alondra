@spec:task-specs-screen.edits-on-the-map
@decision:specs-are-edited-as-sheets
@decision:task-flow/an-edit-of-the-specs-waits-in-alondra-until-it-is-applied @bazel
Feature: The specs of a Probata project are edited, previewed and applied from their map
  In a client that has the editor, each node of the map of a task under way offers to edit the file
  it comes from, to add inside it, to rename it and to take it out, beside asking the agent for the
  change. All of them change the user's edit and nothing else. The edit is seen as a map of its own,
  before and now, and from there it is applied or discarded. While an edit waits, the map and the
  cards say so in every client. In a map too large to be shown whole, what stays the same and the
  files do not repeat these actions: the map holds them once, as "task-specs-screen.large-maps" says.

  Background:
    Given a Probata project with the component "billing", which has the spec "Refunds" with the scenario "Refund in full" at the line 12 of "specs/billing/refunds.feature", the state machine "Order" in "specs/billing/order.toml", and the decision "Hold the payment", which the project already had
    And a plan that waits, which adds to "billing" the decision "A refund never exceeds what is left"
    And a client that announces "probata_map" and "spec_editor"

  @id:edit-a-node
  Scenario Outline: Every node with a file opens the editor at its line
    When the node <node> of the plan's map is built
    Then it holds the action "Edit" in English and «Editar» in Spanish with the key "e", which opens the editor at <place>
    And it still holds "Request a change" with the key "c"

    Examples:
      | node                                                  | place                                          |
      | of the scenario "Refund in full"                      | the line 12 of "specs/billing/refunds.feature" |
      | of the spec "Refunds"                                 | the line of its "Feature:"                     |
      | of the component "billing"                            | the first line of its first file               |
      | of the state machine "Order"                          | the line of its table in its file              |
      | of the decision "A refund never exceeds what is left" | the first line of its file in "adr"            |
      | of "specs/probata.toml" in the group "Files"          | the first line of that file                    |
      | of "ledger" in the group "Rest of the project"        | the first line of its first file               |

  @id:add-inside
  Scenario Outline: Adding writes the smallest piece and opens the editor on it
    When the user chooses «Añadir», with the key "a", on <node>, picks <choice> and writes the title "Refund twice"
    Then the edit holds <piece>, and the editor opens on <cursor>

    Examples:
      | node                    | choice          | piece                                                                                        | cursor          |
      | the component "billing" | «Una spec»      | "specs/billing/refund-twice.feature", tagged "@spec:billing.refund-twice", with that title   | its description |
      | the component "billing" | «Una decisión»  | "specs/billing/adr/refund-twice.md" with that title and the component "billing"              | its body        |
      | the group "Components"  | «Un componente» | "specs/refund-twice/refund-twice.feature" with that title                                    | its description |

  Scenario: Adding to a spec offers what to describe
    When «Añadir», with the key "a", is chosen on the spec "Refunds" by a client that has the sheet
    Then it offers «Algo que funciona», «Algo que se rechaza», «Lo mismo con varios datos», «Un límite», «Algo que se mira» and «En blanco», asks for no title, and the edit stays as it was until something is written in the sheet

  Scenario Outline: A new scenario is written inside the spec that was chosen
    Given the spec "Refunds" with the specs "Paid orders" and "Open orders" inside it, in that order, each a "Rule:" of its file with a scenario of its own
    When «Añadir» is chosen on the spec <chosen> by a client that has the sheet, and «En blanco» is picked
    Then the line over the sheet reads <above> before anything is written
    And once the title "Refund twice" is written, the edit holds that scenario <place>

    Examples:
      | chosen        | above                             | place                                                          |
      | "Refunds"     | "billing › Refunds"               | in "Refunds" itself, before the "Rule:" of "Paid orders"       |
      | "Paid orders" | "billing › Refunds › Paid orders" | at the end of "Paid orders", before the "Rule:" of "Open orders" |
      | "Open orders" | "billing › Refunds › Open orders" | at the end of "Open orders", the last of the file              |

  @id:rename
  Scenario Outline: Renaming changes the name and every reference to it in the specs
    When the user chooses «Renombrar», with the key "R", on <node> and writes <name>
    Then the edit holds <changed>, and the preview of the edit opens on that node

    Examples:
      | node                                               | name                  | changed                                                                                                                                                     |
      | a scenario without "@id" titled "Refund in part"   | "Refund a part"       | its new title, and every reference to "refund-in-part" between double brackets, in any spec file, as "refund-a-part"                                        |
      | a scenario with "@id:part"                         | "Refund a part"       | its new title and nothing else                                                                                                                              |
      | the decision "A refund never exceeds what is left" | "Refund what is left" | its new title, its file as "specs/billing/adr/refund-what-is-left.md", and every citation of it with the new id                                             |
      | the component "billing"                            | "payments"            | its folder as "specs/payments", its "@spec:" tags, and every "depends", decision, crossing and reference of any spec file that names "billing" as "payments" |

  @id:rename-refused
  Scenario Outline: A name that cannot be is refused where it is written
    When the user renames the scenario "Refund in full" to <name>
    Then it is refused with <message>, the written name stays in its box and the edit stays as it was

    Examples:
      | name                                       | message                                     |
      | the title of another scenario of "Refunds" | "Another one here already has that name"    |
      | "···"                                      | "A name needs at least one letter or digit" |

  @id:take-out
  Scenario Outline: Taking out asks first
    When the user chooses «Quitar», with the key "x", on <node>
    Then it asks <question>, and once confirmed the edit holds <changed> and its preview opens

    Examples:
      | node                                               | question                                                     | changed                                     |
      | the scenario "Refund in full"                      | «¿Quitar «Refund in full» de las specs?»                     | its file without that scenario and its tags |
      | the component "billing", which has 5 files         | «¿Quitar «billing» y sus 5 ficheros de las specs?»           | its 5 files removed                         |
      | the decision "A refund never exceeds what is left" | «¿Quitar «A refund never exceeds what is left» de las specs?» | its file removed                            |

  @id:decision-replaced
  Scenario: A decision the project already has is replaced
    When the node of the decision "Hold the payment" is built in Spanish
    Then it holds «Sustituir» with the key "R", which adds a decision with the title the user writes that supersedes "Hold the payment", and opens the editor on its body
    And it holds neither «Renombrar» nor «Quitar»

  @id:commands-keep-the-text
  Scenario: A command changes only its piece of the edit
    Given an edit in which the user changed a sentence of "specs/billing/refunds.feature" by hand and added a comment
    When the user renames another scenario of that file
    Then the edit holds the new name, the sentence and the comment, and every other line byte for byte

  @id:where-it-can-be-edited
  Scenario Outline: The map offers to edit only what can be edited
    Given a task <state>
    When its map is built
    Then its nodes hold <actions>

    Examples:
      | state                                                | actions                                                                 |
      | whose plan waits for approval                        | the actions to edit                                                     |
      | whose plan was approved, at any moment until it ends | the actions to edit                                                     |
      | that is done or cancelled                            | no action to edit                                                       |
      | of a project the previous engine reads               | the actions it had before, and none that opens the editor of spec files |

  @id:only-with-the-editor
  Scenario: A client without the editor keeps the map it had
    When the plan's map is built for a client that announces "probata_map" and not "spec_editor"
    Then its nodes hold no action to edit, and everything else is the same as for a client that announces both

  @id:preview
  Scenario: The preview is a map of what the edit changes
    Given an edit that changes the "Then" of "Refund in full" and adds "Refund twice"
    When the preview of the edit is built in Spanish
    Then it is a map whose stage reads «Tu edición, sin aplicar», with the marks Probata gives against the task's specs as they are now
    And "Refund in full" holds «Antes» and «Ahora» with both texts, "Refund twice" is marked «nuevo», and what the plan already changed is not marked
    And the group "Files" holds each file of the edit with its unified diff
    And it holds «Aplicar» with the key "p", «Descartar» with the key "X", and the actions to edit on each node

  @id:preview-with-errors
  Scenario: The preview of an edit with errors lists them
    Given an edit in which "Refund in full" has no "Then" and a decision is cited that does not exist
    When the preview of the edit is built
    Then it holds one line per error with its file, its line and what Probata says, each opening the editor there
    And the first is named "Refund in full" and says "What happens at the end is missing" in English and «Falta decir qué pasa al final» in Spanish, the same sentence its sheet shows
    And in Spanish an error Alondra has no Spanish for reads «Probata señala un error en esta línea», with its code
    And its button to apply is disabled with "Correct the 2 errors first" in English and «Corrige antes los 2 errores» in Spanish

  @id:apply-refused-with-errors
  Scenario: Applying an edit with errors is refused in the user's language
    Given an edit in which "Refund in full" has no "Then", and the terminal in Spanish
    When Alondra refuses to apply it because Probata cannot read it
    Then the terminal shows in Spanish that the edit cannot be applied, with "specs/billing/refunds.feature", the line of the error and «le falta un `then`»

  @id:apply-asks-what-happens
  Scenario Outline: Applying says first what it does
    Given the preview of an edit of a task <state>
    When «Aplicar» is pressed
    Then it asks <question> and nothing is applied yet

    Examples:
      | state                                   | question                                                                         |
      | whose plan waits                        | «¿Cambiar la propuesta con tu edición? El plan seguirá esperando tu aprobación.» |
      | being built                             | «¿Aplicar tu edición? Cuenta como aprobada y el agente ajustará el código.»      |
      | whose work is being validated           | «¿Aplicar tu edición? La validación se detiene y el trabajo vuelve al agente.»   |
      | whose final delivery waits for the user | «¿Aplicar tu edición? La entrega se retira y el trabajo vuelve al agente.»       |

  @id:apply-disabled
  Scenario Outline: Applying is disabled while it cannot be done, and says why
    Given the preview of an edit of a task <state>
    When it is built in Spanish
    Then «Aplicar» is disabled with <reason>, and «Descartar» and the actions to edit are enabled

    Examples:
      | state                                                                 | reason                                                                                   |
      | whose agent proposed a change of its specs that waits on its card     | «Responde antes al cambio de specs que propone el agente», with a link to that card      |
      | whose agent is drafting a change of its specs                         | «El agente está preparando un cambio de estas specs: respóndelo antes»                   |
      | whose plan was answered with "Request changes"                        | «El agente está cambiando el plan: aplícala cuando llegue el nuevo»                      |
      | with the merge of a pull request under way                            | «Se está haciendo merge de una PR de esta tarea»                                         |
      | in which "specs/billing/refunds.feature" changed since the edit began | «specs/billing/refunds.feature ha cambiado desde que empezaste. Tu texto sigue guardado» |

  @id:says-an-edit-waits
  Scenario Outline: The map and the cards say that an edit waits
    Given an edit of 2 files that is not applied
    When <view> is built in Spanish for a client that <client>
    Then it holds the line «Tienes una edición de las specs sin aplicar (2 ficheros)» with <actions>

    Examples:
      | view                           | client                          | actions                                     |
      | the plan's card                | announces "spec_editor"         | «Ver tu edición» and «Descartar la edición» |
      | the plan's card                | does not announce "spec_editor" | «Descartar la edición»                      |
      | the card of the final delivery | announces "spec_editor"         | «Ver tu edición» and «Descartar la edición» |
      | the card of the final delivery | does not announce "spec_editor" | «Descartar la edición»                      |
      | the map of the task's specs    | announces "spec_editor"         | «Ver tu edición» and «Descartar la edición» |

  @id:discard-asks
  Scenario: Discarding asks first
    Given an edit of 2 files
    When «Descartar la edición» is pressed
    Then it asks «¿Descartar tu edición de 2 ficheros? No se puede recuperar.» and the edit is gone only once it is confirmed

  @id:approve-disabled
  Scenario Outline: The plan's button to approve says why it is disabled
    Given a plan that waits and an edit that is not applied
    When its card is built in <language>
    Then its button to approve is disabled with <reason>, and the one to request changes is enabled

    Examples:
      | language | reason                                                                  |
      | English  | "Your edit of the specs is not applied: apply it or discard it first"   |
      | Spanish  | «Tu edición de las specs está sin aplicar: aplícala o descártala antes» |

  @id:delivery-asks-first
  Scenario Outline: Taking a final delivery as good with an edit asks first
    Given the card of a final delivery <delivery> and an edit that is not applied, built in Spanish for a client that <client>
    When its button <button> is pressed
    Then the menu «Tienes una edición de las specs sin aplicar» is shown with <choices>, and nothing is sent yet

    Examples:
      | delivery              | client                          | button             | choices                                                   |
      | with one pull request | announces "spec_editor"         | «Squash y merge»   | «Volver a tu edición» and «Hacer merge y descartarla»     |
      | without pull requests | announces "spec_editor"         | «Dar por hecha»    | «Volver a tu edición» and «Darla por hecha y descartarla» |
      | with one pull request | does not announce "spec_editor" | «Squash y merge»   | «Hacer merge y descartarla»                               |

  @id:delivery-with-requested-changes-too
  Scenario: An edit and requested changes are asked about one after the other
    Given the card of a final delivery with one pull request, an edit that is not applied and 3 requested changes
    When «Squash y merge» is pressed and «Hacer merge y descartarla» is chosen
    Then the menu «Tienes 3 cambios pedidos sin enviar» is shown next, and the edit and the 3 changes still wait
    And choosing «Hacer merge y descartarlos» there authorizes the merge and drops both in the same step, and Esc leaves both waiting

  @id:edited-by-the-user
  Scenario: A plan whose specs the user edited says so
    Given the user applied an edit to the proposal of a plan that waits
    When its card is built in Spanish
    Then its count line is the one of the specs with the edit in
    And over the author's summary it says «Has editado estas specs después de este resumen»
