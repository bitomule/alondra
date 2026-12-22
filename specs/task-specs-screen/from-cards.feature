@spec:task-specs-screen.from-cards
@decision:specs-open-as-one-map
Feature: A card about specs opens on their map
  A card about a task's specs holds the map of those specs as its first tab and the card's own
  text as the second: the plan of a plan card, what a final delivery says, or why a change to
  approved specs is asked. A client gets these tabs only when it announces that it draws the map.
  In a project without specs nothing of this appears: the card holds no tab and nothing about
  specs it did not hold before, and every client opens it as it always did.

  @id:plan-card @unit
  Scenario: A plan card opens on the map of its proposal
    Given a plan card that waits for approval, whose task proposed "specs/billing/partial.feature" in a project with specs
    When its view "card:<id>" is built for a client that announces "spec_map"
    Then its tabs are, in order, "Specs" in English and «Specs» in Spanish, holding the map of the proposal with "Summary" selected, and "Plan" in English and «Plan» in Spanish, holding the plan's text and its points
    And its buttons "Approve" and "Request changes" belong to the card, the same on both tabs

  @id:delivery-card @unit
  Scenario: A final delivery opens on the map of what it validated
    Given a final delivery whose task has approved specs and a delivered validation of 6 scenarios
    When its view "card:<id>" is built for a client that announces "spec_map"
    Then its tabs are, in order, "Specs", holding the map with the state of each of the 6 scenarios, and "Result" in English and «Resultado» in Spanish, holding what the delivery says, its pull requests and the plan's points

  @id:change-card @unit
  Scenario: A change to approved specs opens on the map of the change
    Given a card that asks the user to approve a change to the approved spec "billing.partial"
    When its view "card:<id>" is built for a client that announces "spec_map"
    Then its tabs are, in order, "Specs", holding the map of the change with each node marked against the approved specs, and "Change" in English and «Cambio» in Spanish, holding why the change is asked

  @id:project-without-specs @unit
  Scenario Outline: In a project without specs a card holds no tab and nothing about specs
    Given a <card> of a task in <project>
    When its view "card:{id}" is built for a client that announces "spec_map"
    Then it holds no tab and no section "Specs", and the same sections it held before this change

    Examples:
      | card           | project                                           |
      | plan card      | a repository without "alondra.toml"               |
      | plan card      | a repository whose "alondra.toml" turns specs off |
      | final delivery | a repository without "alondra.toml"               |
      | final delivery | a repository whose "alondra.toml" turns specs off |

  @id:plan-without-spec-changes @unit
  Scenario: A plan that changes no spec holds no tab
    Given a plan card in a project with specs, whose proposal has the level "none" and no file
    When its view "card:<id>" is built for a client that announces "spec_map"
    Then it holds no tab, and its section "Specs" says "This plan changes no spec" in English and «Este plan no cambia ninguna spec» in Spanish

  @id:client-without-map @unit
  Scenario: A client that does not announce the map gets the card as before
    Given a plan card whose task proposed specs
    When its view "card:<id>" is built for a client that does not announce "spec_map"
    Then it holds no tab, and its section "Specs" holds the spec and decision sheets it held before this change
