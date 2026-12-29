@spec:spec-map-apps.cards
@decision:task-specs-screen/spec-cards-open-on-their-summary
@decision:task-specs-screen/a-probata-map-holds-only-what-probata-reads
Feature: In the apps a card about specs says what changes and leads to its map
  In a project whose specs Probata reads, a card about a task's specs holds no tab and no map on the
  iPhone and the Mac. A plan card opens with the author's summary and shows the count line after the
  plan, as the daemon wrote them; a final delivery, the card of a change and the card of a lasting
  decision show their own text. Each has the button "See the specs", which opens the map of that card
  on the node the daemon selected: the summary of a plan that waits, the first thing that changes or,
  in a delivery, the first scenario not validated.

  The apps announce that they draw this map only to a daemon that offers it, and never announce the
  map of the previous engine: a project of that engine keeps the cards and the editor it had, and a
  card of a project without specs looks as it always did.

  Background:
    Given a plan card that waits for approval, whose map has the component "billing" with the spec "Refunds", its changed scenario "Refund in full" and the new spec "Partial refunds", and has "Refund in full" as its selected node

  @id:announces-the-map @unit
  Scenario Outline: The app announces the map of Probata projects only to a daemon that offers it
    Given the <app> connected to a daemon whose capabilities <offer>
    When it asks for the view of a card
    Then the request <announces>

    Examples:
      | app        | offer                                    | announces                                                |
      | iPhone app | include "probata_map" and "spec_map"     | announces "probata_map" and does not announce "spec_map" |
      | Mac app    | include "probata_map" and "spec_map"     | announces "probata_map" and does not announce "spec_map" |
      | iPhone app | include "spec_map" and not "probata_map" | announces neither                                        |
      | Mac app    | include "spec_map" and not "probata_map" | announces neither                                        |

  @id:plan-shows-its-summary @unit
  Scenario Outline: A plan card opens with the summary of its specs
    Given the count line of its map is "Specs and scenarios: 3 new, 1 changed, 1 removed · Decisions: 1 new" and the headline of its summary is "A customer can get part of an order back"
    When it is opened in the <app>
    Then it shows, in order, that headline with the blocks and the why of the summary, the plan's text and points, that count line, and the button "See the specs" once, with the buttons of the card
    And it shows no selector and no row of the map

    Examples:
      | app        |
      | iPhone app |
      | Mac app    |

  @id:button-opens-the-first-change @unit
  Scenario Outline: "See the specs" opens the map on the node the daemon selected
    Given that card open in the <app>, whose specs have a summary, so its map has "Summary" as its selected node
    When "See the specs" is chosen
    Then <shown>

    Examples:
      | app        | shown                                                                                                               |
      | iPhone app | the screen "Summary" is shown, with the author's summary above the groups of the map, and going back shows the card |
      | Mac app    | "Summary" is selected in the sidebar, and the author's summary is shown beside it                                   |

  @id:other-cards-open-their-map @unit
  Scenario Outline: A delivery, a change and a lasting decision lead to their own map
    Given <card>
    When it is opened in the iPhone app or the Mac app and "See the specs" is chosen
    Then the card showed no selector and no row of the map
    And the map opens on <node>, and <map>

    Examples:
      | card                                                                                                           | node                      | map                                                                      |
      | a final delivery that waits, at the commit "0123456", whose first scenario not validated is "Part of an order" | "Part of an order"        | its stage names the commit "0123456" and its scenarios show their states |
      | a card that asks to approve a change to the approved scenario "Refund in full"                                 | "Refund in full"          | no node of it offers "Request a change"                                  |
      | a card that asks to accept the lasting decision "A refund never exceeds what is left"                          | the node of that decision | no node of it offers "Request a change"                                  |

  @id:task-detail-opens-the-map @unit
  Scenario: The detail of a task opens the same map
    Given a task of that project whose plan was approved
    When "See the specs" is chosen in its detail, in the iPhone app or the Mac app
    Then the map of the approved specs opens on "Refund in full", the first thing that changes, and no node of it offers an action

  @id:other-projects-look-as-before @unit
  Scenario Outline: A card of a project without this map looks as before
    Given <card>
    When it is opened in the iPhone app or the Mac app
    Then it shows no selector and no bar of requested changes, and the sections and buttons the daemon put on it

    Examples:
      | card                                                           |
      | a plan card of a repository without "alondra.toml"             |
      | a final delivery of a repository without "alondra.toml"        |
      | a plan card of a project whose specs the previous engine reads |
