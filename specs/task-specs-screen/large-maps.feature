@spec:task-specs-screen.large-maps
@decision:a-probata-map-is-read-and-edited
Feature: The map of a very large change of specs opens on every client
  A screen of Alondra holds at most 744 KB, because an answer to the iPhone and the Mac travels
  whole. A change that moves a thousand scenarios to other components takes more than that with every
  step written out, though almost nothing of it says anything new.

  When the whole map takes more than 700 KB, what stays the same is shortened and what changes is
  shown in full. A scenario or a decision that is unchanged or only moved keeps its title, its mark,
  where it was and its state, and its spec, or the group of the decisions, says once that the rest is
  the same. A scenario that moved together with its spec leaves where it was to the spec. The lists
  that repeat the tree are left out too, and the components with what they depend on and ask of each
  other are drawn once, in the summary.

  Nor does what stays the same, or a file, repeat the action that asks for a change. In the terminal
  the map holds that action once for all its elements; the iPhone and the Mac offer it on the summary,
  on the components and on what changes. The actions that edit follow the same rule in a client that
  has the editor, which is the terminal: the same elements do not repeat them, and the map holds each
  one once and offers on the selected element the ones that element admits.

  A map of up to 700 KB is shown whole, as before. The size of a map counts its actions to edit, also
  for a client without the editor, so every client gets the same map. A change that would not fit even
  so is refused when it is proposed, and an edit of the user when it is applied, so a card never leads
  to a screen that cannot be opened.

  Background:
    Given a Probata project and a plan that moves 1000 scenarios and 40 decisions of 5 KB each of 3 components to 20 new ones in 158 files, adds the decision "Quiet pull requests are read less often", changes the "Then" of the scenario "Quiet pull requests", adds the scenario "A new one" and removes "An old one"

  @id:opens-on-every-client @unit
  Scenario Outline: The specs of 158 files open on every client
    When the <client> opens the specs from the plan's card
    Then the answer holds the map and takes at most 744 KB
    And its tree holds the 1000 moved scenarios, the changed one, the new one and the removed one, each by its title and with its mark

    Examples:
      | client                       |
      | terminal                     |
      | Mac app on the same Mac      |
      | iPhone app through the relay |

  @id:what-is-shortened @unit
  Scenario: What stays the same keeps its title and where it was
    When the map of that plan is built in English
    Then the node of a moved scenario holds its title and the mark "~" with "moved", and holds no step, no example, no method and no diagram
    And the node of its spec holds "Before" with its previous reference, and a scenario holds its own only when it was in another spec
    And the node of its spec says once "The steps of the scenarios that are unchanged or only moved are the same and are not shown"
    And the specs of a component and the scenarios of a spec are listed under it in the tree, and not again inside its node
    And the node of a spec that is unchanged or only moved does not list the decisions it rests on
    And the changed lines of a file are in the group "Files", and not again in the node of its spec

  @unit
  Scenario: A large map draws the components once, in its summary
    Given the plan also makes each of the 20 new components depend on another of them
    When the map of that plan is built in English
    Then the node "Summary" holds the diagrams "Dependencies" and "Components and what they ask of each other", with the arrow of each of those 20 dependencies in both
    And the node of a component holds neither diagram, and still says in "Depends on" the component it depends on

  @id:decisions-that-stay-the-same @unit
  Scenario Outline: A decision that stays the same keeps its title and where it was
    When the map of that plan is built in <language>
    Then the node of a moved decision holds its title, its mark, its status and its previous reference, and one that is unchanged holds its title, its mark and its status
    And neither holds its text nor what rests on it, and the group of the decisions says once "<notice>"
    And the node of the new decision holds its whole text

    Examples:
      | language | notice                                                                                  |
      | English  | The text of the decisions that are unchanged or only moved is the same and is not shown |
      | Spanish  | El texto de las decisiones que no cambian o solo se mueven es el mismo y no se muestra  |

  @id:one-action-for-what-stays-the-same @unit
  Scenario: What stays the same does not repeat the action that asks for a change
    Given the card of that plan waits for the user, and the project has a component the plan does not touch
    When its map is built in English
    Then the map holds the action "Request a change" with the key "c" once for all its elements
    And no spec, scenario or decision that is unchanged or only moved holds that action, nor does a file or the component the plan does not touch
    And every other node of the map holds it

  @id:asked-on-a-moved-scenario @unit
  Scenario: A change can still be asked for on a scenario that only moved
    Given the shortened map of that plan open in the terminal, with the moved scenario "Two refunds at the same time" selected
    When c is pressed and "What if a partial refund already exists?" is written
    Then the change is asked for on "Two refunds at the same time", with its reference and its title

  @id:edit-actions-once @unit
  Scenario: What stays the same does not repeat the actions that edit
    Given the card of that plan waits for the user, and the project has a component the plan does not touch
    When its map is built in Spanish for a client that announces "probata_map" and "spec_editor"
    Then the map holds «Editar» with the key "e", «Añadir» with the key "a", «Renombrar» with the key "R", «Sustituir» with the key "R" and «Quitar» with the key "x", once each, for the elements that do not repeat them
    And no spec, scenario or decision that is unchanged or only moved holds any of the five, nor does a file or the component the plan does not touch
    And every other node holds the actions to edit it holds in a map shown whole

  @id:edit-keys-of-each-element @unit
  Scenario Outline: The actions held once are offered by what the selected element is
    Given the shortened map of that plan open in the terminal in Spanish
    When <element> is selected
    Then the row of keys offers, of the actions to edit, exactly <actions>

    Examples:
      | element                             | actions                                      |
      | a scenario that only moved          | «Editar», «Renombrar» and «Quitar»           |
      | a spec that only moved              | «Editar», «Añadir», «Renombrar» and «Quitar» |
      | a decision that only moved          | «Editar» and «Sustituir»                     |
      | a file of the group "Files"         | «Editar»                                     |
      | a component the plan does not touch | «Editar», «Añadir», «Renombrar» and «Quitar» |

  @id:edited-on-a-moved-scenario @unit
  Scenario Outline: What stays the same is still edited from the map
    Given the shortened map of that plan open in the terminal in Spanish, with <element> selected
    When the user <does>
    Then <result>

    Examples:
      | element                                           | does                                                      | result                                                                                                                                       |
      | the moved scenario "Two refunds at the same time" | presses e                                                 | the editor opens on the file the scenario is in now, at the line of its title                                                                |
      | the moved scenario "Two refunds at the same time" | presses R and writes "Two refunds at once"                | the edit holds that title for the scenario, as renaming from its own node does, and its preview opens                                        |
      | the moved scenario "Two refunds at the same time" | presses x and confirms                                    | it was asked «¿Quitar «Two refunds at the same time» de las specs?» first, and the edit holds its file without it and its preview opens      |
      | a spec that only moved                            | presses a, picks «Un escenario» and writes "Refund twice" | the edit holds that scenario at the end of the file the spec is in now, and the editor opens on its "When"                                   |
      | the moved decision "Hold the payment"             | presses R and writes "Hold it for a day"                  | the edit holds a decision with that title that supersedes "Hold the payment" in the component it is in now, and the editor opens on its body |
      | a file of the group "Files"                       | presses e                                                 | the editor opens on the first line of that file                                                                                              |
      | a component the plan does not touch               | presses a, picks «Una spec» and writes "Refund twice"     | the edit holds a new spec with that title in that component, and the editor opens on its description                                         |

  @id:edit-only-what-was-shortened @unit
  Scenario: The actions held once work only on what does not repeat them
    Given the shortened map of that plan open in the terminal, with the node "Summary" selected
    When e, a, R and x are pressed
    Then no editor, no menu and no question opens, and the row of keys shows none of the five actions

  @id:room-of-the-actions-to-edit @unit
  Scenario: Editing takes little room in a shortened map
    When the map of that plan is built for a client that announces "probata_map" and "spec_editor", and for one that announces only "probata_map"
    Then the first takes at most 60 KB more than the second

  @id:spanish-words @unit
  Scenario: The notice follows the user's language
    When the map of that plan is built in Spanish
    Then the node of a spec with moved scenarios says «Los pasos de los escenarios que no cambian o solo se mueven son los mismos y no se muestran»

  @id:changes-stay-whole @unit
  Scenario: What changes is never shortened
    When the map of that plan is built
    Then the node of "Quiet pull requests" holds the steps it had and the steps it has now
    And the node of "A new one" holds all its steps, and the node of "An old one" holds the steps it had
    And the counts of the summary are the ones Probata gave

  @id:small-maps-stay-whole @unit
  Scenario Outline: Only a map over the limit is shortened
    Given a plan whose whole map takes <bytes> bytes
    When its map is built
    Then the steps of its unchanged scenarios are <shown>

    Examples:
      | bytes  | shown    |
      | 716800 | shown    |
      | 716801 | left out |

  @id:same-map-with-and-without-the-editor @unit
  Scenario Outline: The size counts the actions to edit in every client
    Given a plan whose whole map takes 716801 bytes with its actions to edit, and less than 716800 without them
    When its map is built for a client that <client>
    Then the steps of its unchanged scenarios are left out

    Examples:
      | client                                        |
      | announces "probata_map" and "spec_editor"     |
      | announces "probata_map" and not "spec_editor" |

  @id:delivery @unit
  Scenario: The delivery of a very large change opens too
    Given the final delivery that builds that plan, where every scenario names a test and 5 files that implement it, and one moved scenario has the state "failed" with its reason
    When its map is built
    Then it takes at most 744 KB, and every scenario the delivery still has holds its state
    And the failed one holds its reason, its tests and its files, and a moved one that passed holds neither tests nor files

  @id:too-large-is-refused @unit
  Scenario Outline: A change whose map cannot fit is refused when it is proposed
    Given a change of 1500 new scenarios whose map takes more than 700 KB after it is shortened
    When its agent calls "<tool>" with it
    Then the call is refused with "specs_too_large", with the size of the map and the limit of 700 KB, and says to propose the change in parts
    And the task holds nothing new and no card is raised

    Examples:
      | tool              |
      | propose_specs     |
      | propose_amendment |

  @id:edit-too-large-to-show @unit
  Scenario: The preview of an edit whose map cannot fit says so
    Given an edit without errors whose map, or the map of the task's specs with the edit in, takes more than 700 KB after it is shortened
    When the preview of the edit is built
    Then it holds no map, takes at most 744 KB and lists each file of the edit, each opening the editor on it
    And its button to apply is disabled with "This edit is too large to be shown: undo part of it first" in English and «Esta edición es demasiado grande para mostrarla: deshaz antes una parte» in Spanish
    And its button to discard is enabled
