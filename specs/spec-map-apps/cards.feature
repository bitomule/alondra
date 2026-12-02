@spec:spec-map-apps.cards
@decision:specs-open-as-one-map
@diagram:navigation-levels.mmd
Feature: In the apps a card about specs opens on its own text with the specs folded
  On the iPhone and the Mac a card about a task's specs opens on its own tab, the plan, the result
  or the change, with the specs folded below it: the summary line the daemon wrote and one row per
  component and per spec with its mark and its word, without their scenarios. A row opens the map
  on that node; the tab "Specs" opens it on its summary. Both tabs share the card's buttons. The
  app announces that it draws the map only to a daemon that offers it, and a card of a project
  without specs looks as it always did.

  @id:announces-the-map
  Scenario Outline: The app announces the map only to a daemon that offers it
    Given the <app> connected to a daemon whose capabilities <offer>
    When it asks for the view "card:<id>"
    Then the request <announces>

    Examples:
      | app        | offer                     | announces                                       |
      | iPhone app | include "spec_map"        | announces "spec_map" among its capabilities     |
      | Mac app    | include "spec_map"        | announces "spec_map" among its capabilities     |
      | iPhone app | do not include "spec_map" | does not announce "spec_map" and gets the sheets |

  @id:plan-opens-folded
  Scenario Outline: A plan card opens on its plan with the specs folded
    Given a plan card that waits for approval, whose proposal touches "billing" with "Partial refunds" new and "Refunds" changed, and "ledger" with "Balances" changed
    When it is opened in the <app>
    Then the selector shows "Specs" and "Plan" in English and «Specs» and «Plan» in Spanish, with "Plan" selected
    And under the plan's text and points it shows the summary "2 components · 3 specs · 5 scenarios: 4 new, 1 changed · 1 decision" as the daemon wrote it
    And one row per component, "billing" with "2 of 4 specs" and "ledger" with "1 of 3 specs", and below each one row per spec it changes with its mark and word, "+ Partial refunds new" and "~ Refunds changed", and no row for a scenario
    And the buttons "Approve" and "Request changes" show the same on both tabs

    Examples:
      | app        |
      | iPhone app |
      | Mac app    |

  @id:folded-row-opens-its-node
  Scenario: A folded row opens the map on its node
    Given the plan card of the scenario "plan-opens-folded", open on its tab "Plan" in the iPhone app
    When the row "Partial refunds" is tapped
    Then the tab "Specs" is selected and the screen of the spec "Partial refunds" is pushed, with "Summary" and "billing" behind it on the back stack

  @id:delivery-opens-folded
  Scenario: A final delivery opens on its result with what is not validated first
    Given a final delivery whose 6 scenarios are 4 validated, 1 by judgment and 1 not validated, the one not validated in "billing.partial"
    When it is opened in the iPhone app or the Mac app
    Then the tabs are "Specs" and "Result" in English and «Specs» and «Resultado» in Spanish, with "Result" selected
    And the folded specs start with the summary "6 scenarios: 4 validated · 1 by judgment · 1 not validated · on the commit 0123456" and list "Partial refunds" first, with the icon and the words "1 not validated"

  @id:change-card-opens-on-change
  Scenario: A change to approved specs opens on why it is asked
    Given a card that asks to approve a change to the approved spec "billing.partial"
    When it is opened in the iPhone app or the Mac app
    Then the tabs are "Specs" and "Change" in English and «Specs» and «Cambio» in Spanish, with "Change" selected and the changed spec folded below it with its mark

  @id:project-without-specs
  Scenario: A card of a project without specs looks as before
    Given a plan card and a final delivery of a task in a repository without "alondra.toml"
    When each is opened in the iPhone app or the Mac app
    Then it shows no selector, no folded specs and no section "Specs", and the same sections and buttons it showed before this change
