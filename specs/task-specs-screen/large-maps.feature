@spec:task-specs-screen.large-maps
@decision:a-probata-map-is-read-and-edited
Feature: The map of a very large change of specs opens on every client
  A screen of Alondra holds at most 744 KB, because an answer to the iPhone and the Mac travels
  whole. A change that moves a thousand scenarios to other components takes more than that with every
  step written out, though almost nothing of it says anything new.

  When the whole map takes more than 700 KB, what stays the same is shortened and what changes is
  shown in full. A scenario that is unchanged or only moved keeps its title, its mark, where it was
  and its state, and its spec says once that those steps are the same. Nor does it repeat the action
  that asks for a change: the map holds that action once for all its elements, so a change can still
  be asked for on any of them. The actions that edit, rename and take out a scenario are held once
  too, in a client that has the editor, and work on any scenario that was shortened. A map of up to
  700 KB is shown whole, as before. The size of a map counts its actions to edit, also for a client
  without the editor, so every client gets the same map. A change that would not fit even so is
  refused when it is proposed, and an edit of the user when it is applied, so a card never leads to a
  screen that cannot be opened.

  Background:
    Given a Probata project and a plan that moves 1000 scenarios of 3 components to 20 new ones in 158 files, changes the "Then" of the scenario "Quiet pull requests", adds the scenario "A new one" and removes "An old one"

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
    Then the node of a moved scenario holds its title, the mark "~" with "moved" and "Before" with its previous reference, and holds no step, no example, no method and no diagram
    And the node of its spec says once "The steps of the scenarios that are unchanged or only moved are the same and are not shown"
    And the scenarios of a spec are listed under it in the tree, and not again inside its node
    And the changed lines of a file are in the group "Files", and not again in the node of its spec

  @id:one-action-for-what-stays-the-same @unit
  Scenario: What stays the same does not repeat the action that asks for a change
    Given the card of that plan waits for the user
    When its map is built in English
    Then the map holds the action "Request a change" with the key "c" once for all its elements
    And no node of a moved scenario holds that action, and every other node of the map holds it

  @id:asked-on-a-moved-scenario @unit
  Scenario: A change can still be asked for on a scenario that only moved
    Given the shortened map of that plan open in the terminal, with the moved scenario "Two refunds at the same time" selected
    When c is pressed and "What if a partial refund already exists?" is written
    Then the change is asked for on "Two refunds at the same time", with its reference and its title

  @id:edit-actions-once @unit
  Scenario: What stays the same does not repeat the actions that edit
    Given the card of that plan waits for the user
    When its map is built in Spanish for a client that announces "probata_map" and "spec_editor"
    Then the map holds «Editar» with the key "e", «Renombrar» with the key "R" and «Quitar» with the key "x", once each, for the scenarios it shortened
    And no node of a moved scenario holds any of the three
    And every other node holds the actions to edit it holds in a map shown whole

  @id:edited-on-a-moved-scenario @unit
  Scenario Outline: A scenario that only moved is still edited from the map
    Given the shortened map of that plan open in the terminal in Spanish, with the moved scenario "Two refunds at the same time" selected
    When the user <does>
    Then <result>

    Examples:
      | does                                       | result                                                                                                                                  |
      | presses e                                  | the editor opens on the file the scenario is in now, at the line of its title                                                           |
      | presses R and writes "Two refunds at once" | the edit holds that title for the scenario, as renaming from its own node does, and its preview opens                                   |
      | presses x and confirms                     | it was asked «¿Quitar «Two refunds at the same time» de las specs?» first, and the edit holds its file without it and its preview opens |

  @id:edit-only-what-was-shortened @unit
  Scenario: The actions held once work only on what was shortened
    Given the shortened map of that plan open in the terminal, with the node "Summary" selected
    When e, R and x are pressed
    Then no editor and no question opens, and the row of keys shows none of the three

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
