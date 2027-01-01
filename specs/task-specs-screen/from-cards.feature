@spec:task-specs-screen.from-cards
@decision:spec-cards-open-on-their-summary @bazel
Feature: A card about specs opens on its summary and leads to the specs
  A card about a task's specs holds no tab and no map: it says what changes and has one button to
  the specs. The plan card opens with the author's summary and holds, after the plan, the count line
  of the map; the card of a change or of a lasting decision is that summary; a final delivery keeps
  its rows per spec. The button opens the map: on its summary for a plan that waits with one, on the
  first scenario not validated for a delivery that has one, and on the first thing that changes for
  every other card. In a project without specs nothing of this appears.

  @id:plan-card
  Scenario Outline: A plan card says the count, the summary and leads to the specs
    Given a plan card that waits for approval in <project>, whose task proposed specs with a summary
    When its view "card:{id}" is built in <language>
    Then it holds no tab, the headline of the summary, its blocks and why, then the plan's text and points, then under "Specs" the count line of the map
    And it holds no spec sheet, no decision sheet and no file of the specs
    And in the whole view there is one button to the specs, with the buttons of the card and not under "Specs": it reads <button> and links to "task_specs:{task}"

    Examples:
      | project                                | language | button               |
      | a Probata project                      | English  | "See the specs"      |
      | a Probata project                      | Spanish  | «Ver las specs»      |
      | a project the previous engine reads    | English  | "Edit the specs"     |
      | a project the previous engine reads    | Spanish  | «Editar las specs»   |

  @id:plan-stored-before
  Scenario: A plan proposed before summaries still leads to its specs
    Given a plan card whose proposed specs were stored with no summary
    When its view is built
    Then it holds the count line and the button to the specs, and no summary

  @id:delivery-card
  Scenario: A final delivery keeps its rows and leads to the specs
    Given a final delivery whose task has approved specs and a delivered validation of 6 scenarios
    When its view "card:{id}" is built
    Then it holds no tab, and its section "Specs" holds its rows per spec followed by one button "See the specs" that links to "task_specs:{task}:card:{id}"

  @id:change-card
  Scenario Outline: The card of a change or of a decision leads to its specs
    Given <card> of a task, with a summary
    When its view "card:{id}" is built
    Then it holds no tab, its text is the summary, and its buttons are <buttons> and "See the specs", which links to "task_specs:{task}:card:{id}"

    Examples:
      | card                                    | buttons                                                  |
      | a change to approved specs              | "Approve the change", "Keep the approved specs"          |
      | a proposed lasting decision             | "Accept the decision", "Reject the decision"             |

  @id:opened-from-a-card
  Scenario Outline: The specs of a card open on its own map
    Given <card> of a Probata project
    When the view its button links to is built for a client that announces "probata_map"
    Then it holds the map <of>, also once the card was answered and the worktree is gone

    Examples:
      | card                     | of                                                              |
      | the card of a change     | of the change, marked against the approved specs                |
      | the card of a decision   | with that decision, marked new                                  |
      | a final delivery         | of what that delivery validated, with the state of each scenario |

  @id:project-without-specs
  Scenario Outline: In a project without specs a card holds nothing about specs
    Given a <card> of a task in <project>
    When its view "card:{id}" is built
    Then it holds no tab, no section "Specs" and no button to the specs

    Examples:
      | card           | project                                           |
      | plan card      | a repository without "alondra.toml"               |
      | plan card      | a repository whose "alondra.toml" turns specs off |
      | final delivery | a repository without "alondra.toml"               |
      | final delivery | a repository whose "alondra.toml" turns specs off |

  @id:plan-without-spec-changes
  Scenario: A plan that changes no spec only says so
    Given a plan card in a project with specs, whose proposal has the level "none" and no file
    When its view "card:{id}" is built
    Then its section "Specs" says "This plan changes no spec" in English and «Este plan no cambia ninguna spec» in Spanish, with no button to the specs
