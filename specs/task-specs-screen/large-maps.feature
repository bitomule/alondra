@spec:task-specs-screen.large-maps
@decision:a-large-map-goes-on-in-parts @bazel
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

  A change of how the specs are written, such as a move to another engine, changes many scenarios and
  files without changing what they promise. In a shortened map, a scenario whose title, steps,
  examples, criteria and evidence are the same, and only says another way how it is verified or what
  it rests on, is shortened too: it says which of the two changed. A changed spec file holds no lines,
  because its specs and scenarios say what changes in them. The removed records of validation are one
  line that counts them, and a decision no longer lists what rests on it. A scenario whose title,
  steps, examples, criteria or evidence change is always shown whole.

  Nor does what stays the same, or a file, repeat the action that asks for a change. In the terminal
  the map holds that action once for all its elements; the iPhone and the Mac offer it on the summary,
  on the components and on what changes. The actions that edit follow the same rule in a client that
  has the editor, which is the terminal: the same elements do not repeat them, and the map holds each
  one once and offers on the selected element the ones that element admits.

  A map of up to 700 KB is shown whole, as before. The size of a map counts its actions to edit, also
  for a client without the editor, so every client gets the same map. A change whose map does not fit
  even shortened is proposed all the same: it opens in parts, as any large screen of a card does. The
  preview of an edit that large holds no map and can still be applied.

  Background:
    Given a Probata project and a plan that moves 1000 scenarios and 40 decisions of 5 KB each of 3 components to 20 new ones in 158 files, adds the decision "Quiet pull requests are read less often", changes the "Then" of the scenario "Quiet pull requests", adds the scenario "A new one" and removes "An old one"

  @id:opens-on-every-client
  Scenario Outline: The specs of 158 files open on every client
    When the <client> opens the specs from the plan's card
    Then the answer holds the map and takes at most 744 KB
    And its tree holds the 1000 moved scenarios, the changed one, the new one and the removed one, each by its title and with its mark

    Examples:
      | client                       |
      | terminal                     |
      | Mac app on the same Mac      |
      | iPhone app through the relay |

  @id:what-is-shortened
  Scenario: What stays the same keeps its title and where it was
    When the map of that plan is built in English
    Then the node of a moved scenario holds its title and the mark "~" with "moved", and holds no step, no example, no method and no diagram
    And the node of its spec holds "Before" with its previous reference, and a scenario holds its own only when it was in another spec
    And the node of its spec says once "The steps of the scenarios that are unchanged or only moved are the same and are not shown"
    And the specs of a component and the scenarios of a spec are listed under it in the tree, and not again inside its node
    And the node of a spec that is unchanged or only moved does not list the decisions it rests on
    And the node of a spec holds no changed line of its file, and the node of that file is in the group "Files"

  Scenario: A large map draws the components once, in its summary
    Given the plan also makes each of the 20 new components depend on another of them
    When the map of that plan is built in English
    Then the node "Summary" holds the diagrams "Dependencies" and "Components and what they ask of each other", with the arrow of each of those 20 dependencies in both
    And the node of a component holds neither diagram, and still says in "Depends on" the component it depends on

  @id:decisions-that-stay-the-same
  Scenario Outline: A decision that stays the same keeps its title and where it was
    When the map of that plan is built in <language>
    Then the node of a moved decision holds its title, its mark, its status and its previous reference, and one that is unchanged holds its title, its mark and its status
    And neither holds its text nor what rests on it, and the group of the decisions says once "<notice>"
    And the node of the new decision holds its whole text

    Examples:
      | language | notice                                                                                  |
      | English  | The text of the decisions that are unchanged or only moved is the same and is not shown |
      | Spanish  | El texto de las decisiones que no cambian o solo se mueven es el mismo y no se muestra  |

  @id:one-action-for-what-stays-the-same
  Scenario: What stays the same does not repeat the action that asks for a change
    Given the card of that plan waits for the user, and the project has a component the plan does not touch
    When its map is built in English
    Then the map holds the action "Request a change" with the key "c" once for all its elements
    And no spec, scenario or decision that is unchanged or only moved holds that action, nor does a file or the component the plan does not touch
    And every other node of the map holds it

  @id:asked-on-a-moved-scenario
  Scenario: A change can still be asked for on a scenario that only moved
    Given the shortened map of that plan open in the terminal, with the moved scenario "Two refunds at the same time" selected
    When c is pressed and "What if a partial refund already exists?" is written
    Then the change is asked for on "Two refunds at the same time", with its reference and its title

  @id:edit-actions-once
  Scenario: What stays the same does not repeat the actions that edit
    Given the card of that plan waits for the user, and the project has a component the plan does not touch
    When its map is built in Spanish for a client that announces "probata_map" and "spec_editor"
    Then the map holds «Editar» with the key "e", «Añadir» with the key "a", «Renombrar» with the key "R", «Sustituir» with the key "R" and «Quitar» with the key "x", once each, for the elements that do not repeat them
    And no spec, scenario or decision that is unchanged or only moved holds any of the five, nor does a file or the component the plan does not touch
    And every other node holds the actions to edit it holds in a map shown whole

  @id:edit-keys-of-each-element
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

  @id:edited-on-a-moved-scenario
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

  @id:edit-only-what-was-shortened
  Scenario: The actions held once work only on what does not repeat them
    Given the shortened map of that plan open in the terminal, with the node "Summary" selected
    When e, a, R and x are pressed
    Then no editor, no menu and no question opens, and the row of keys shows none of the five actions

  @id:room-of-the-actions-to-edit
  Scenario: Editing takes little room in a shortened map
    When the map of that plan is built for a client that announces "probata_map" and "spec_editor", and for one that announces only "probata_map"
    Then the first takes at most 60 KB more than the second

  @id:spanish-words
  Scenario: The notice follows the user's language
    When the map of that plan is built in Spanish
    Then the node of a spec with moved scenarios says «Los pasos de los escenarios que no cambian o solo se mueven son los mismos y no se muestran»

  @id:only-the-way-it-is-checked
  Scenario Outline: A scenario that only changes how it is verified or what it rests on is shortened
    Given the plan also changes only <what> of the scenario "Quiet pull requests are remembered"
    When the map of that plan is built in English
    Then the node of that scenario holds its title and the mark "~" with "changed", and holds no step, no example and no method
    And it says "<notice>"

    Examples:
      | what                        | notice                                                  |
      | the method that verifies it | Only how it is verified changes: it promises the same   |
      | the decision it rests on    | Only what it rests on changes: it promises the same     |
      | both of them                | Only how it is verified and what it rests on change: it promises the same |

  @id:files-the-specs-already-say
  Scenario: A large map does not repeat the lines of the spec files
    Given the plan also changes the lines of a spec file and removes 844 records of validation
    When the map of that plan is built in English
    Then the node of the changed spec file holds no line, and says "Its specs and scenarios say what changes"
    And one node of the group "Files" says "844 records of validation are removed", and no removed record has a node of its own
    And the node of the new decision holds its whole text and does not list what rests on it

  @id:changes-stay-whole
  Scenario: What changes is never shortened
    When the map of that plan is built
    Then the node of "Quiet pull requests" holds the steps it had and the steps it has now
    And the node of "A new one" holds all its steps, and the node of "An old one" holds the steps it had
    And the counts of the summary are the ones Probata gave

  Scenario Outline: A scenario that changes in any part of what it promises is shown whole
    Given the plan also changes only <part> of the scenario "Quiet pull requests are remembered"
    When the map of that plan is built in English
    Then the node of that scenario holds all that it holds in a map shown whole, its steps and its examples included
    And it does not say that it promises the same

    Examples:
      | part         |
      | the title    |
      | the steps    |
      | the examples |
      | the criteria |
      | the evidence |

  @id:small-maps-stay-whole
  Scenario Outline: Only a map over the limit is shortened
    Given a plan whose whole map takes <bytes> bytes
    When its map is built
    Then the steps of its unchanged scenarios are <shown>

    Examples:
      | bytes  | shown    |
      | 716800 | shown    |
      | 716801 | left out |

  @id:same-map-with-and-without-the-editor
  Scenario Outline: The size counts the actions to edit in every client
    Given a plan whose whole map takes 716801 bytes with its actions to edit, and less than 716800 without them
    When its map is built for a client that <client>
    Then the steps of its unchanged scenarios are left out

    Examples:
      | client                                        |
      | announces "probata_map" and "spec_editor"     |
      | announces "probata_map" and not "spec_editor" |

  @id:delivery
  Scenario: The delivery of a very large change opens too
    Given the final delivery that builds that plan, where every scenario names a test and 5 files that implement it, and one moved scenario has the state "failed" with its reason
    When its map is built
    Then it takes at most 744 KB, and every scenario the delivery still has holds its state
    And the failed one holds its reason, its tests and its files, and a moved one that passed holds neither tests nor files

  @id:too-large-goes-on-in-parts
  Scenario Outline: A change whose map does not fit even shortened is proposed and opens in parts
    Given a change of 1500 new scenarios whose map takes more than 700 KB after it is shortened
    When its agent calls "<tool>" with it, and the card and the map opened from it are asked for with all their parts
    Then the call is accepted and raises its card
    And each answer takes at most 744 KB, and together they hold the 1500 scenarios, each with all its steps

    Examples:
      | tool              |
      | propose_specs     |
      | propose_amendment |

  @id:edit-too-large-to-show
  Scenario: The preview of an edit too large for a screen lists its files and can be applied
    Given an edit without errors whose map, or the map of the task's specs with the edit in, takes more than 700 KB after it is shortened
    When the preview of the edit is built
    Then it holds no map, takes at most 744 KB and lists each file of the edit, each opening the editor on it
    And it says "This edit is too large to be previewed: once applied, its map opens in parts" in English and «Esta edición es demasiado grande para la vista previa: al aplicarla, su mapa se abre en partes» in Spanish
    And its buttons to apply and to discard are enabled
