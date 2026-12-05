@spec:task-specs-screen.requested-changes
@decision:requested-changes-wait-in-alondra
@diagram:requested-changes.mmd
Feature: Changes asked for on the map wait together until they are sent
  While a plan or a final delivery waits for the user, any node of its map, and any passage of
  the card's own text, can carry a change asked of the agent. Each waits in Alondra, shown on its
  node and listed in the summary, until the user sends them all at once as the card's request for
  changes. Approving with changes still unsent asks first.

  @id:action-on-every-node
  Scenario Outline: Every node of a waiting card's map can carry a requested change
    Given <card> that waits for the user, whose map has 12 nodes
    When its map is built for a client that announces "spec_map"
    Then each of the 12 nodes holds the action "Request a change" in English and «Pedir un cambio» in Spanish with the key "c"

    Examples:
      | card             |
      | a plan card      |
      | a final delivery |

  @id:none-once-answered
  Scenario: An answered card's map carries no requested change
    Given a plan card the user already approved
    When its map is built
    Then no node holds the action "Request a change"

  @id:shown-on-its-node
  Scenario: A requested change shows on its node and in the summary
    Given a plan card whose scenario "Two refunds at the same time" carries the requested change "What if a partial refund already exists?"
    When its map is built in Spanish
    Then the scenario's line in the tree holds «✎» and its detail holds «✎ Tu petición: What if a partial refund already exists?» with the actions «Editar la petición» and «Quitar la petición»
    And the summary line ends with «1 cambio pedido sin enviar · s lo envía» and the summary lists the change under the title of its element, linked to its node

  @id:passage-of-the-text
  Scenario: A passage of the card's text can carry a requested change
    Given a plan card opened on its tab "Plan"
    When c is pressed on the passage "Point 2: keep the ledger in sync" and "Split this point in two" is written
    Then the change waits with the passage as what it is about, cut to its first 200 characters, and the summary lists it under «En el plan»

  @id:send-together
  Scenario: Sending asks first and sends them all at once
    Given a plan card with 3 requested changes
    When s is pressed
    Then the question «¿Enviar los 3 cambios pedidos al agente?» is shown
    When it is confirmed
    Then the card is answered once with its option "Request changes", holding the 3 changes
    And the map holds no requested change

  @id:approve-asks-first
  Scenario Outline: Approving with unsent changes asks first
    Given a plan card with 3 requested changes
    When its button "Approve" is pressed and <choice> is chosen from the menu «Tienes 3 cambios pedidos sin enviar»
    Then <result>

    Examples:
      | choice                        | result                                                                                          |
      | «Enviarlos en vez de aprobar» | the card is answered with "Request changes" holding the 3 changes, and the plan is not approved |
      | «Aprobar y descartarlos»      | the plan is approved and the 3 changes are dropped                                              |
      | nothing, with Esc             | nothing is sent and the 3 changes still wait                                                    |

  @id:orphan-marked
  Scenario: A change whose element is gone stays, marked
    Given a requested change on the scenario "Two refunds at the same time", and a new proposal that no longer holds it
    When the map of the new proposal is built in Spanish
    Then the summary lists the change under «Two refunds at the same time» with «su elemento ya no está», and it can still be edited, removed or sent

  @id:client-without-map-asks-too
  Scenario: A client that does not draw the map also asks before approving
    Given a plan card with 3 requested changes, shown to a client that does not announce "spec_map"
    When its button "Approve" is pressed
    Then the client asks «Tienes 3 cambios pedidos sin enviar» before it approves, and approving drops them
