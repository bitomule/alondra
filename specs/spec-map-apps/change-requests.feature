@spec:spec-map-apps.change-requests
@decision:specs-open-as-one-map
Feature: In the apps changes for the agent are requested from any node and sent together
  From any node that allows it the reader asks the agent for a change, in their own words. The
  requests pile up in a bar fixed at the bottom of the map, which counts them; the bar opens the
  list to review them, remove one and send them all at once, as when changes are requested on a
  plan. Alondra keeps the requests until they are sent, so they survive closing the app and show
  the same on the other device and in the terminal. Every request shows at once and the daemon
  confirms it behind.

  @id:request-from-a-node
  Scenario Outline: A change is requested from a node
    Given a plan that waits, whose scenario "billing.partial/at-once" allows "Request a change"
    When the reader chooses "Request a change" on it in the <app>, writes "Also cover a refund cancelled halfway" and adds it
    Then the bar at the bottom of the map reads "1 change requested · Review and send" in English and «1 cambio pedido · Revisar y enviar» in Spanish, before the daemon answers
    And the scenario's row shows that it has a requested change

    Examples:
      | app                                     |
      | iPhone app, from the screen's menu      |
      | Mac app, with the button or the key "c" |

  @id:bar-counts
  Scenario: The bar counts the requests of the whole map
    Given 3 changes requested on the spec "Partial refunds", the scenario "Full refund" and the decision "A refund never exceeds what is left of its order"
    When any screen of the map is shown
    Then the bar reads "3 changes requested · Review and send" in English and «3 cambios pedidos · Revisar y enviar» in Spanish

  @id:review-and-send
  Scenario: The requests are reviewed and sent together
    Given the 3 requests of the scenario "bar-counts"
    When the bar is opened
    Then it lists each request with the path of its node, "billing › Partial refunds", "billing › Refunds › Full refund" and "Decisions › A refund never exceeds what is left of its order", and its text
    When the second is removed and "Send to the agent" is chosen
    Then the 2 remaining requests go out together as one request of changes to the agent, and the bar goes away

  @id:kept-by-alondra
  Scenario: Requests not yet sent are kept by Alondra
    Given 2 changes requested in the iPhone app and not sent
    When the iPhone app is closed and the same card is opened in the Mac app
    Then the Mac shows the bar "2 changes requested · Review and send" with the same 2 requests

  @id:refused-request-stays
  Scenario: A request the daemon refuses is not lost
    Given a change requested while the daemon refuses to keep it with "This plan was already answered"
    When the refusal arrives
    Then the request leaves the bar and the app shows "This plan was already answered" with the text that was written, to copy it
