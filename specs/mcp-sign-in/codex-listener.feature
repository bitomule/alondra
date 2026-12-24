@spec:mcp-sign-in.codex-listener
Feature: A Codex node says where its sign-in comes back to
  Codex signs in to a remote MCP server with OAuth by itself, as Claude does: it listens on
  127.0.0.1, at a port it picks, inside its own process, and waits there up to five minutes for
  the browser's return. Its answer to a sign-in holds only the provider's page, but that page
  carries where the browser comes back to (its redirect_uri) and the sign-in's state. The Codex
  host reads both from the page and reports the listener's port and the state, as Claude's host
  does, so a resting node keeps its host while Codex listens, and a return pasted on another
  device reaches Codex's listener. Unless the provider names itself in its answer, Codex sends the
  browser back to /callback/<id>, an id it derives from the server's address. Alondra takes a
  return to /callback, or to /callback with one more segment, and hands it to the listener at the
  path the browser came back to; the listener checks that id itself.

  @id:host-reports-listener @unit
  Scenario: The Codex host reports the port and the state its sign-in page comes back to
    Given Codex answers a sign-in to "linear" with a page whose redirect_uri is "http://127.0.0.1:49300/callback/AbCdEfGhIjKl" and whose state is "s1"
    When Alondra asks the Codex host to open the sign-in to "linear"
    Then the host answers that page with the callback port 49300 and the state "s1"
    And Alondra records that the sign-in to "linear" comes back to port 49300 with the state "s1"

  @id:page-not-back-to-this-mac @unit
  Scenario: A Codex sign-in page that comes back elsewhere reports no listener
    Given Codex answers a sign-in to "linear" with a page whose redirect_uri is "https://example.com/callback"
    When Alondra asks the Codex host to open the sign-in to "linear"
    Then the host answers that page without a callback port and without a state

  @id:return-with-callback-id @unit
  Scenario: A return to /callback/<id> reaches the listener at that path
    Given the node of a task opened a sign-in to "linear" that comes back to port 49300 with the state "s1"
    When the user gives back "http://127.0.0.1:49300/callback/AbCdEfGhIjKl?code=c1&state=s1"
    Then Alondra asks the listener on port 49300 for "/callback/AbCdEfGhIjKl?code=c1&state=s1"
    And the sign-in to "linear" is no longer open
    And "http://127.0.0.1:49300/callback/a/b?code=c1&state=s1" is refused as not the address a sign-in comes back to

  @id:apps-take-callback-id @unit
  Scenario: The Mac and iPhone apps take a return to /callback/<id>
    Given the sign-in sheet waits for a return to port 49300
    When the browser comes back to "/callback/AbCdEfGhIjKl?code=c1&state=s1" on that port, or the user pastes "http://127.0.0.1:49300/callback/AbCdEfGhIjKl?code=c1&state=s1"
    Then the app takes that whole address to hand to the Mac
    And a return to "/callback/a/b?code=c1&state=s1" or "/other?code=c1&state=s1" is not taken
