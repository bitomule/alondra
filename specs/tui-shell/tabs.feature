@spec:tui-shell.tabs
@decision:specs-open-as-one-map
Feature: A card with tabs opens on its first tab
  The terminal opens a card the daemon sends with tabs on the first one, and Tab moves between
  them. A card without tabs opens in the reader, as it always did. The card's buttons and the
  changes the user asks for belong to the card, not to a tab, so they work the same from every
  tab.

  @id:enter-opens-first-tab
  Scenario: Enter opens a card with tabs on its first tab
    Given the Inbox at 160 columns in Spanish with a plan card selected whose view holds the tabs "Specs" and "Plan"
    When Enter is pressed
    Then the screen's frame reads «Specs · Refund part of an order» and its tab row reads «Specs   Plan» with «Specs» marked as the current tab
    And the screen shows the map of the specs with «Resumen» selected

  @id:tab-switches
  Scenario: Tab moves to the next tab and back
    Given a plan card opened on its tab "Specs" with the scenario "Two refunds at the same time" selected
    When Tab is pressed
    Then the tab "Plan" is the current one and the screen shows the plan's text and its points
    When Tab is pressed again
    Then the tab "Specs" is the current one and "Two refunds at the same time" is still selected
    And Shift+Tab moves through the tabs in the other direction

  @id:no-tabs-opens-reader
  Scenario Outline: A card without tabs opens in the reader as before
    Given <card> whose view holds no tab
    When Enter is pressed on it in the Inbox
    Then the reader opens with the card's text, as it did before this change, and no tab row is drawn

    Examples:
      | card                                                                  |
      | a plan card of a repository without "alondra.toml"                    |
      | a final delivery of a repository whose "alondra.toml" turns specs off |
      | a plan card whose plan changes no spec                                |

  @id:buttons-on-every-tab
  Scenario Outline: The card's buttons work from every tab
    Given a plan card opened on its tab "<tab>"
    When the key of its button "Approve" is pressed
    Then the card is answered with its option "Approve", as it is when the same key is pressed in the Inbox
    And the keys row lists the card's buttons with the keys the daemon gives them

    Examples:
      | tab   |
      | Specs |
      | Plan  |

  @id:changes-on-every-tab
  Scenario: Changes asked for on either tab are sent together
    Given a plan card whose plan waits, opened on its tab "Specs"
    When a change is asked for with c on the scenario "Two refunds at the same time", Tab is pressed, and a change is asked for with c on the plan's passage "Point 2"
    And s is pressed and the sending is confirmed
    Then the card is answered once with its option "Request changes", holding both changes, each with what it is about

  @id:esc-goes-back
  Scenario: Esc goes back to the Inbox
    Given a plan card opened from the Inbox on its tab "Specs" with «Resumen» selected
    When Esc is pressed
    Then the Inbox shows again with the same card selected
