@spec:task-specs-screen.requested-changes
@decision:requested-changes/requested-changes-wait-in-alondra
@decision:spec-cards-open-on-their-summary
Feature: Changes asked for on the map wait together until they are sent
  While a plan or a final delivery waits for the user, any node of its map, and any passage of the
  card's own text, can carry a change asked of the agent. Each waits in Alondra, shown on its node
  and listed in the summary, until the user sends them all at once as the card's request for
  changes. The card says how many wait and sends them too. Approving with changes still unsent asks
  first, and so does every button that takes a final delivery as good: marking it as done, merging
  any of its pull requests, or approving the plan a research delivers. It asks the same in a client
  that does not draw the map. In a map too large to be shown whole, the scenarios that stay the same
  do not repeat the action, and the one the map holds for all its elements asks for the change on them.

  @id:action-on-every-node @unit
  Scenario Outline: Every node of a waiting card's map can carry a requested change
    Given <card> of a Probata project that waits for the user, whose map has 12 nodes and takes less than 700 KB
    When its specs are opened
    Then each of the 12 nodes holds the action "Request a change" in English and «Pedir un cambio» in Spanish with the key "c"

    Examples:
      | card             |
      | a plan card      |
      | a final delivery |

  @id:asked-from-the-card @unit
  Scenario Outline: A waiting card asks for changes and sends them without its map
    Given <card> of a Probata project that waits for the user, with 2 requested changes
    When the card is built in Spanish for a client that announces "probata_map"
    Then it holds no map, it holds the actions «Pedir un cambio» with the key "c" and «Enviar los cambios pedidos» with the key "s", and the line «2 cambios pedidos sin enviar · s los envía»

    Examples:
      | card             |
      | a plan card      |
      | a final delivery |

  @id:none-once-answered @unit
  Scenario: An answered card takes no requested change
    Given a plan card the user already approved
    When the card and its map are built
    Then neither holds the action "Request a change"

  @id:shown-on-its-node @unit
  Scenario: A requested change shows on its node and in the summary
    Given a plan card whose scenario "Two refunds at the same time" carries the requested change "What if a partial refund already exists?"
    When its map is built in Spanish
    Then the detail of that scenario holds «Tu petición» with that text and the actions «Editar la petición» and «Quitar la petición»
    And the summary line ends with «1 cambio pedido sin enviar · s lo envía» and the summary lists the change under the title of its element, leading to its node

  @id:marked-in-the-tree @unit
  Scenario: The terminal marks the nodes that carry a requested change
    Given the same map in the terminal
    When its tree is drawn
    Then the line of "Two refunds at the same time" holds «✎», and no other line does

  @id:passage-of-the-text @unit
  Scenario: A passage of the card's text can carry a requested change
    Given a plan card opened in the terminal's reader
    When c is pressed on the passage "Point 2: keep the ledger in sync" and "Split this point in two" is written
    Then the change waits with the first 200 characters of the passage as what it is about, and the summary of the map lists it under «En el plan»

  @id:send-asks-first @unit
  Scenario: Sending asks first
    Given a plan card with 3 requested changes
    When s is pressed
    Then the question «¿Enviar los 3 cambios pedidos al agente?» is shown and nothing is sent yet

  @id:send-together @unit
  Scenario: Sending answers the card once with every change
    Given a plan card with 3 requested changes and the question «¿Enviar los 3 cambios pedidos al agente?» shown
    When it is confirmed
    Then the card is answered once with its option "Request changes", holding the 3 changes
    And the map holds no requested change

  @id:approve-asks-first @unit
  Scenario Outline: Approving with unsent changes asks first
    Given a plan card with 3 requested changes, whose button "Approve" was pressed and shows the menu «Tienes 3 cambios pedidos sin enviar»
    When the user chooses <choice>
    Then <result>

    Examples:
      | choice                        | result                                                                                          |
      | «Enviarlos en vez de aprobar» | the card is answered with "Request changes" holding the 3 changes, and the plan is not approved |
      | «Aprobar y descartarlos»      | the plan is approved and the 3 changes are dropped                                              |
      | nothing, with Esc             | nothing is sent and the 3 changes still wait                                                    |

  @id:delivery-asks-first @unit
  Scenario Outline: Taking a final delivery as good with unsent changes asks first
    Given the card of a final delivery <delivery> with 3 requested changes, built in Spanish for a client that <client>
    When its button <button> is pressed
    Then the menu «Tienes 3 cambios pedidos sin enviar» is shown with the choices <send> and <drop>, and nothing is sent yet

    Examples:
      | delivery                   | client                          | button             | send                                  | drop                             |
      | without pull requests      | announces "probata_map"         | «Dar por hecha»    | «Enviarlos en vez de darla por hecha» | «Darla por hecha y descartarlos» |
      | without pull requests      | does not announce "probata_map" | «Dar por hecha»    | «Enviarlos en vez de darla por hecha» | «Darla por hecha y descartarlos» |
      | with one pull request      | announces "probata_map"         | «Squash and merge» | «Enviarlos en vez de hacer merge»     | «Hacer merge y descartarlos»     |
      | with one pull request      | does not announce "probata_map" | «Squash and merge» | «Enviarlos en vez de hacer merge»     | «Hacer merge y descartarlos»     |
      | of a research, with a plan | announces "probata_map"         | «Aprobar»          | «Enviarlos en vez de aprobar»         | «Aprobar y descartarlos»         |
      | of a research, with a plan | does not announce "probata_map" | «Aprobar»          | «Enviarlos en vez de aprobar»         | «Aprobar y descartarlos»         |

  @id:delivery-choice @unit
  Scenario Outline: The choice on a final delivery sends the changes or drops them
    Given the card of a final delivery <delivery> with 3 requested changes, whose menu «Tienes 3 cambios pedidos sin enviar» is shown
    When the user chooses <choice>
    Then <result>

    Examples:
      | delivery                   | choice                                | result                                                                                                 |
      | without pull requests      | «Enviarlos en vez de darla por hecha» | the delivery is answered with "Request changes" holding the 3 changes, and it is not accepted          |
      | without pull requests      | «Darla por hecha y descartarlos»      | the delivery is accepted and the 3 changes are dropped                                                 |
      | with one pull request      | «Enviarlos en vez de hacer merge»     | the delivery is answered with "Request changes" holding the 3 changes, and its merge is not authorized |
      | with one pull request      | «Hacer merge y descartarlos»          | the merge of its pull request is authorized and the 3 changes are dropped                              |
      | of a research, with a plan | «Enviarlos en vez de aprobar»         | the delivery is answered with "Request changes" holding the 3 changes, and its plan is not approved    |
      | of a research, with a plan | «Aprobar y descartarlos»              | its plan is approved and the 3 changes are dropped                                                     |
      | with one pull request      | nothing, with Esc                     | nothing is sent and the 3 changes still wait                                                           |

  @id:every-pull-request-asks @unit
  Scenario: The merge of every pull request of a delivery asks while changes wait
    Given a final delivery with "example/repo#7" and "example/repo#8", each on its own card, and 3 requested changes
    When both cards are built in Spanish
    Then the merge button of each card shows the menu «Tienes 3 cambios pedidos sin enviar»

  @id:orphan-marked @unit
  Scenario: A change whose element is gone stays, marked
    Given a requested change on the scenario "Two refunds at the same time", and a new proposal that no longer holds it
    When the map of the new proposal is built in Spanish
    Then the summary lists the change under «Two refunds at the same time» with «su elemento ya no está»
    And it can still be edited, removed or sent

  @id:client-without-map-asks-too @unit
  Scenario: A client that does not draw the map also asks before approving
    Given a plan card with 3 requested changes, built for a client that does not announce "probata_map"
    When its button "Approve" is pressed
    Then the client shows the menu «Tienes 3 cambios pedidos sin enviar» with the same two choices
