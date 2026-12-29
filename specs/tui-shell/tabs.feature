@spec:tui-shell.tabs
@decision:task-specs-screen/spec-cards-open-on-their-summary @bazel
Feature: A card with tabs opens on its first tab
  The terminal opens a card the daemon sends with tabs on the first one, and Tab moves between them.
  A card without tabs opens in the reader. Alondra sends every card about specs that way; one that
  comes with tabs opens on the first. The card's buttons and the changes the user asks for belong to
  the card, not to a tab, so they work the same from every tab.

  @id:enter-opens-first-tab
  Scenario: Enter opens a card with tabs on its first tab
    Given the Inbox in Spanish with the plan card "Refund part of an order" selected, whose view holds the tabs "Specs" and "Plan"
    When Enter is pressed
    Then the tab row reads «Specs   Plan» with «Specs» marked as the current tab, in words or signs and not only by colour
    And the screen shows the map of the specs with «Resumen» selected

  @id:tab-switches
  Scenario Outline: Tab and Shift+Tab move between the tabs
    Given that card opened on its tab "<from>"
    When <key> is pressed
    Then the tab "<to>" is the current one and the screen shows <shown>

    Examples:
      | from  | key       | to    | shown                          |
      | Specs | Tab       | Plan  | the plan's text and its points |
      | Plan  | Tab       | Specs | the map of the specs           |
      | Specs | Shift+Tab | Plan  | the plan's text and its points |

  @id:selection-kept
  Scenario: Each tab keeps what was selected in it
    Given that card opened on its tab "Specs" with the scenario "Two refunds at the same time" selected
    When Tab is pressed twice
    Then the tab "Specs" is the current one and that scenario is still selected

  @id:no-tabs-opens-reader
  Scenario Outline: A card without tabs opens in the reader
    Given the Inbox with <card> selected
    When Enter is pressed
    Then the reader opens with the card's text and no tab row is drawn

    Examples:
      | card                                                             |
      | a plan card of a project without specs                           |
      | a plan card of a project whose specs the previous engine reads   |
      | a plan card whose plan changes no spec                           |
      | a plan card of a Probata project with proposed specs             |

  @id:buttons-on-every-tab
  Scenario Outline: The card's buttons work from every tab
    Given that card opened on its tab "<tab>"
    When the key of its button "Approve" is pressed
    Then the card is answered with its option "Approve", as it is when the same key is pressed in the Inbox
    And the keys row listed the card's buttons with the keys the daemon gives them

    Examples:
      | tab   |
      | Specs |
      | Plan  |

  @id:changes-on-every-tab
  Scenario: Changes asked for on both tabs are sent together
    Given that card with a change asked for on the scenario "Two refunds at the same time" in its tab "Specs" and another on the passage "Point 2" in its tab "Plan"
    When s is pressed on either tab and the sending is confirmed
    Then the card is answered once with its option "Request changes", holding both changes, each with what it is about

  @id:esc-goes-back
  Scenario: Esc goes back to the Inbox
    Given that card opened from the Inbox on its tab "Specs" with «Resumen» selected
    When Esc is pressed
    Then the Inbox shows again with the same card selected
