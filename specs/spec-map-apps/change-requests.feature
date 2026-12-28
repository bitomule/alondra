@spec:spec-map-apps.change-requests
@decision:task-specs-screen/spec-cards-open-on-their-summary
@decision:requested-changes/requested-changes-wait-in-alondra
Feature: In the apps changes for the agent are requested from any node and sent together
  While a plan or a final delivery waits, the reader asks the agent for a change on any node of the
  map, or on any passage of the card's own text, in their own words. The requests pile up in a bar
  fixed at the bottom of the card and of its map, which counts them; the bar opens the list to
  review them, edit or remove one and send them all at once, after a question. Approving, or taking
  a delivery as good, with requests unsent asks first.

  Alondra keeps the requests until they are sent, so they survive closing the app and show the same
  on the other device and in the terminal. The daemon decides what can be asked, the questions and
  their choices; the app shows each request at once and the daemon confirms it behind. The list of
  the requests comes with the map and not with the card, so the app reads the map of a waiting card
  behind it. Without that map the card has no bar, and shows what the daemon put on it.

  Background:
    Given a plan card that waits, whose map has the spec "Partial refunds" of "billing" with the scenario "Two refunds at the same time", and the decision "A refund never exceeds what is left"

  @id:request-from-a-node @unit
  Scenario Outline: A change is requested from a node
    When the reader chooses "Request a change" on "Two refunds at the same time" in the <app>, writes "Also cover a refund cancelled halfway" and adds it
    Then the bar reads "1 change requested · Review and send" in English and «1 cambio pedido · Revisar y enviar» in Spanish, before the daemon answers
    And that scenario's row shows that it has a requested change, and its node shows the text under "Your request" with "Edit the request" and "Remove the request"

    Examples:
      | app                                     |
      | iPhone app, from the screen's menu      |
      | Mac app, with the button or the key "c" |

  @id:request-from-a-passage @unit
  Scenario Outline: A change is requested on a passage of the card's text
    Given the card open in the <app>
    When the reader chooses the passage "Point 2: keep the ledger in sync", writes "Split this point in two" and adds it
    Then it joins the same bar as the requests of the map, and the app keeps no comment of its own on that passage
    And it is sent to the daemon with the first 200 characters of the passage as what it is about

    Examples:
      | app        |
      | iPhone app |
      | Mac app    |

  @id:card-and-map-agree @unit
  Scenario Outline: A request made on the card or on its map shows on both at once
    Given the card open in the iPhone app or the Mac app, with its map read and no request waiting
    When the reader adds a request on <origin> and goes to <other> before the daemon answers
    Then <shown>

    Examples:
      | origin                                                     | other    | shown                                                                                             |
      | the passage "Point 2: keep the ledger in sync" of the card | its map  | the bar of the map counts 1, and its list holds the request under "In the plan"                   |
      | the scenario "Two refunds at the same time" of the map     | the card | the bar of the card counts 1, and its list holds the request about "Two refunds at the same time" |

  @id:bar-counts @unit
  Scenario: The bar counts the requests of the whole card
    Given 3 changes requested: on "Partial refunds", on "A refund never exceeds what is left" and on the passage "Point 2: keep the ledger in sync"
    When any screen of the map or the card is shown
    Then the bar reads "3 changes requested · Review and send" in English and «3 cambios pedidos · Revisar y enviar» in Spanish
    And with no request waiting there is no bar

  @id:map-not-read @unit
  Scenario Outline: A card whose map could not be read shows what the daemon put on it
    Given that card with 2 requested changes the daemon holds, whose map the <app> could not read
    When it is opened in Spanish
    Then it shows no bar, and shows the line «<line>» and the action «Enviar los cambios pedidos», which asks first
    And «Pedir un cambio» is offered on the passages of its text
    And once the map is read, the bar «2 cambios pedidos · Revisar y enviar» takes the place of that line and that action

    Examples:
      | app        | line                                       |
      | iPhone app | 2 cambios pedidos sin enviar               |
      | Mac app    | 2 cambios pedidos sin enviar · s los envía |

  @id:review-list @unit
  Scenario: The bar opens the list of requests
    Given the 3 requests of the scenario "bar-counts"
    When the bar is opened
    Then it lists each request with its text and what it is about: "billing › Partial refunds", "Decisions › A refund never exceeds what is left" and, under "In the plan", "Point 2: keep the ledger in sync"
    And each can be edited or removed there, and the list and the bar show the change before the daemon answers

  @id:element-gone @unit
  Scenario: A request whose element is gone stays in the list, marked
    Given a requested change on "Two refunds at the same time", and a new version of the map that no longer holds that scenario
    When the bar is opened
    Then the request is listed under "Two refunds at the same time" with "its element is gone" in English and «su elemento ya no está» in Spanish
    And it can still be edited, removed or sent, and the bar still counts it

  @id:send-asks-first @unit
  Scenario Outline: Sending asks first
    Given 3 requested changes and their list open in Spanish
    When "Send the requested changes" is chosen and the question «¿Enviar los 3 cambios pedidos al agente?» is <answer>
    Then <result>

    Examples:
      | answer    | result                                                                              |
      | confirmed | the 3 changes go out in one action, and the bar goes away before the daemon answers |
      | cancelled | nothing is sent and the bar still counts 3                                          |

  @id:taking-as-good-asks-first @unit
  Scenario Outline: Taking a card as good with requests unsent shows the daemon's question
    Given <card> with 3 requested changes, open in Spanish in the iPhone app or the Mac app
    When its button <button> is pressed
    Then the menu «Tienes 3 cambios pedidos sin enviar» is shown with the choices <send> and <drop>, and nothing is sent yet
    And each choice sends that button's action once with that choice, and closing the menu sends nothing

    Examples:
      | card                                   | button             | send                                  | drop                             |
      | a plan card                            | «Aprobar»          | «Enviarlos en vez de aprobar»         | «Aprobar y descartarlos»         |
      | a final delivery without pull requests | «Dar por hecha»    | «Enviarlos en vez de darla por hecha» | «Darla por hecha y descartarlos» |
      | a final delivery with one pull request | «Squash and merge» | «Enviarlos en vez de hacer merge»     | «Hacer merge y descartarlos»     |

  @id:unconfirmed-request-goes-first @unit
  Scenario Outline: A request the daemon has not confirmed is never left behind
    Given a requested change shown in the bar that the daemon has not answered yet
    When the reader <act>
    Then the app sends nothing else until the daemon answers that request
    And then <result>

    Examples:
      | act                           | result                                                                    |
      | confirms sending the requests | they are sent with that request among them                                |
      | presses "Approve"             | the question about the requests not sent is shown, and nothing is approved |

  @id:kept-by-alondra @unit
  Scenario: Requests not yet sent are kept by Alondra
    Given 2 changes requested in the iPhone app and confirmed by the daemon, and not sent
    When the iPhone app is closed and the same card is opened in the Mac app
    Then the Mac shows the bar "2 changes requested · Review and send" with the same 2 requests

  @id:refused-request-stays @unit
  Scenario Outline: A request the daemon refuses is not lost
    Given <change> while the daemon refuses it with "<message>"
    When the refusal arrives
    Then the bar and the list show again what the daemon holds
    And the app shows "<message>" with the text that was written, to correct it or copy it

    Examples:
      | change                 | message                                                            |
      | a new requested change | At most 100 requested changes wait at once: send them first        |
      | an edited request      | A requested change holds at most 4,000 characters                  |
      | a new requested change | Changes are asked for while the plan or the delivery waits for you |

  @id:answered-card @unit
  Scenario: An answered card takes no requests
    Given that plan card, already approved
    When it is opened in the iPhone app or the Mac app
    Then it shows no bar, and neither its map nor its text offers "Request a change"

  @id:no-key-on-the-iphone @unit
  Scenario Outline: The line about unsent changes names the key that sends only where there are keys
    Given that plan card with 1 requested change
    When <built> is built in Spanish for the <client>
    Then its line about unsent changes ends with <ending>

    Examples:
      | built    | client     | ending                                    |
      | its map  | iPhone app | «1 cambio pedido sin enviar»              |
      | its map  | Mac app    | «1 cambio pedido sin enviar · s lo envía» |
      | its map  | terminal   | «1 cambio pedido sin enviar · s lo envía» |
      | the card | iPhone app | «1 cambio pedido sin enviar»              |
      | the card | Mac app    | «1 cambio pedido sin enviar · s lo envía» |
      | the card | terminal   | «1 cambio pedido sin enviar · s lo envía» |
