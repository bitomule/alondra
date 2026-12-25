@spec:spec-map-apps.cards
@decision:task-specs-screen/specs-open-as-one-map
@decision:task-specs-screen/a-probata-map-holds-only-what-probata-reads
Feature: In the apps a card about specs opens on its own text with the specs folded
  In a project whose specs Probata reads, a card about a task's specs opens on the iPhone and the
  Mac on its own tab, the plan, the result or the change, with the specs folded below it: the
  summary line the daemon wrote and one row per component and per spec that changes, with its mark
  and its word, without their scenarios. A row opens the map on that node; the tab "Specs" opens it
  on its summary. Both tabs share the card's buttons.

  The apps announce that they draw this map only to a daemon that offers it, and never announce the
  map of the previous engine: a project of that engine keeps the cards and the editor it had, and a
  card of a project without specs looks as it always did.

  Background:
    Given a plan card that waits for approval, whose map has the component "billing" with the word "3 new, 1 changed, 1 removed", its spec "Refunds" with "1 changed, 1 removed", its spec "Partial refunds" with "new" and its spec "Receipts" with "unchanged"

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

  @id:plan-opens-folded @unit
  Scenario Outline: A plan card opens on its plan with the specs folded
    When it is opened in the <app>
    Then the selector shows "Specs" and "Plan", with "Plan" selected
    And under the plan's text and points it shows the summary line "Specs and scenarios: 3 new, 1 changed, 1 removed · Decisions: 1 new" as the daemon wrote it
    And one row for "billing" with "~" and "3 new, 1 changed, 1 removed", and below it one for "Refunds" with "~" and "1 changed, 1 removed" and one for "Partial refunds" with "+" and "new"
    And no row for "Receipts", which does not change, and none for a scenario
    And the buttons "Approve" and "Request changes" show the same on both tabs

    Examples:
      | app        |
      | iPhone app |
      | Mac app    |

  @id:folded-row-opens-its-node @unit
  Scenario Outline: A folded row opens the map on its node
    Given that card open on its tab "Plan" in the <app>
    When the row "Partial refunds" is chosen
    Then the tab "Specs" is selected and <shown>

    Examples:
      | app        | shown                                                                                              |
      | iPhone app | the screen of "Partial refunds" is shown, with "Summary" and "billing" behind it on the back stack |
      | Mac app    | "Partial refunds" is selected in the sidebar, with its detail beside it                            |

  @id:delivery-opens-folded @unit
  Scenario: A final delivery opens on its result with the state of its specs
    Given a final delivery at the commit "0123456" whose spec "Partial refunds" has the state "out of date" and whose spec "Refunds" has the state "passed"
    When it is opened in the iPhone app or the Mac app
    Then the tabs are "Specs" and "Result" in English and «Specs» and «Resultado» in Spanish, with "Result" selected
    And the folded specs name the commit "0123456", and the rows of "Partial refunds" and "Refunds" hold, beside their mark and word, the icon and the word of their state, "out of date" and "passed"

  @id:change-card-opens-on-change @unit
  Scenario: A change to approved specs opens on why it is asked
    Given a card that asks to approve a change to the approved spec "Partial refunds"
    When it is opened in the iPhone app or the Mac app
    Then the tabs are "Specs" and "Change" in English and «Specs» and «Cambio» in Spanish, with "Change" selected and the changed spec folded below it with its mark and its word
    And no node of its map offers "Request a change"

  @id:task-detail-opens-the-map @unit
  Scenario: The detail of a task opens the same map
    Given a task of that project whose plan was approved
    When "See the specs" is chosen in its detail, in the iPhone app or the Mac app
    Then the map of the approved specs opens on its summary, and no node of it offers an action

  @id:other-projects-look-as-before @unit
  Scenario Outline: A card that brings no map looks as before
    Given <card>
    When it is opened in the iPhone app or the Mac app
    Then it shows no selector and no folded specs, and the same sections and buttons it showed before this change

    Examples:
      | card                                                                   |
      | a plan card of a repository without "alondra.toml"                     |
      | a final delivery of a repository without "alondra.toml"                |
      | a plan card of a project whose specs the previous engine reads         |
      | a plan card of a Probata project stored by an Alondra that kept no map |
