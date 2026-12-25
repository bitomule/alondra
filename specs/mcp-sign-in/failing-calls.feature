@spec:mcp-sign-in.failing-calls
@decision:node-reports-failing-calls
Feature: A node waits for a connected MCP server whose calls fail
  Claude Code calls a server connected when its connection opens and it lists its tools, whatever
  its calls answer. A server signed in with an account that lost access (disabled, out of the
  organization, without permission) stays connected while every call fails. Alondra makes no call
  of its own to find out: the node that saw its calls fail says so when it waits, with the error
  it saw, and Alondra accepts the wait although the server is connected. The card then says which
  server it is (a claude.ai connector or a server of the user's Claude Code configuration), the
  error the node saw and, for a connector, the Claude account it belongs to. Connect on that card
  signs out of the server and opens a new sign-in, so the user can sign in with another account; a
  connector is changed on claude.ai. Such a wait ends when the server connects again after the
  user's Connect or Reconnect, or when the user goes on without it.

  @id:tool-takes-failing @unit
  Scenario: wait_for_mcp takes how the calls fail
    When a node reads the tools of Alondra's MCP server
    Then wait_for_mcp takes "task_id", "server" and an optional "failing", described as "When the server is connected but its calls fail: the error they answer"

  @id:connected-without-failing-refused @unit
  Scenario: A wait for a connected server that says nothing of its calls is refused
    Given the node of task "t-1" reported "linear" connected
    When the node waits for "linear"
    Then the wait is refused with code "conflict" and the message "linear is connected: use its tools and go on. If its calls fail, wait for it again with failing set to the error they answer."

  @id:connected-and-failing-waits @unit
  Scenario: A node whose calls fail waits for a connected server
    Given the node of task "t-1" reported "linear" connected
    When the node waits for "linear" with failing "403: this member is disabled"
    Then task "t-1" waits for "linear" on its card
    And the card keeps the error "403: this member is disabled"

  @id:failing-text-limits @unit
  Scenario: The error a node reports is one line of at most 240 characters
    Given the node of task "t-1" reported "linear" connected
    When the node waits for "linear" with failing made of 300 characters over two lines
    Then the card keeps the first 240 characters of the error as one line
    And a wait with failing set to "" or only spaces is refused with code "invalid_input" on the field "failing"

  @id:connected-report-keeps-failing-wait @unit
  Scenario: A report that the server is still connected does not end the wait
    Given task "t-1" waits for "linear", connected, because its calls fail
    When the node reports its servers again with "linear" connected
    Then task "t-1" still waits for "linear"

  @id:connects-again-ends-failing-wait @unit
  Scenario: The wait ends once the server connects again after a sign-in
    Given task "t-1" waits for "linear", connected, because its calls fail
    When the node reports "linear" needing a sign-in
    And then reports "linear" connected
    Then task "t-1" goes on with "linear is connected: go on with your task from where it stopped."

  @id:reconnect-ends-failing-wait @unit
  Scenario: Reconnect on the card has every waiting task try its calls again
    Given task "t-1" waits for the claude.ai connector "claude.ai Linear", connected, because its calls fail
    When the user presses Reconnect on its card
    Then the node's Claude connects "claude.ai Linear" again
    And task "t-1" goes on with "claude.ai Linear was connected again: try your call again. If it still fails, wait for it again with the error."

  @id:connect-signs-in-anew @unit
  Scenario: Connect signs out of a failing server and opens a new sign-in
    Given task "t-1" waits for "linear", a remote server with OAuth that Claude signs in to, connected, because its calls fail
    And task "t-2" uses "linear" too
    When the user presses Connect on its card
    Then the node of "t-1" has its Claude forget its sign-in to "linear"
    And the node of "t-2" connects "linear" again
    And once Claude reports "linear" needing a sign-in, it opens a new sign-in and Connect answers its page

  @id:connect-connector-opens-claude-ai @unit
  Scenario: Connect on a failing claude.ai connector opens claude.ai
    Given task "t-1" waits for the claude.ai connector "claude.ai Linear", connected, because its calls fail
    When the user presses Connect on its card
    Then Connect answers the page of connectors on claude.ai
    And Claude keeps its connection to "claude.ai Linear"

  @id:card-names-server-error-account @unit
  Scenario: The card says which server fails, how, and with which account
    Given task "t-1" runs on the Claude account "Work"
    And it waits for the claude.ai connector "claude.ai Linear", connected, because its calls fail with "403: this member is disabled"
    And task "t-2" waits for "linear", a server of the user's Claude Code configuration, connected, because its calls fail with "401: token revoked"
    When the user reads both cards in Spanish
    Then the card of "claude.ai Linear" asks "Cambia la cuenta de claude.ai Linear: espera una tarea"
    And its explanation says "claude.ai Linear es un conector de claude.ai de la cuenta de Claude «Work». Está conectado, pero sus llamadas fallan: «403: this member is disabled». Conectar lo abre en claude.ai para que cambies de cuenta; después pulsa Reconectar y las tareas que esperan lo vuelven a probar."
    And the card of "linear" asks "Cambia la cuenta de linear: espera una tarea"
    And its explanation says "linear es un servidor de tu configuración de Claude Code. Está conectado, pero sus llamadas fallan: «401: token revoked». Conectar cierra su sesión y abre un nuevo inicio de sesión, con otra cuenta si hace falta; al terminar, las tareas que esperan siguen solas."

  @id:one-card-shows-failing @unit
  Scenario: One card stands for the server and says its calls fail
    Given task "t-1" waits for "linear" because it needs a sign-in
    And then task "t-2" waits for "linear", connected, because its calls fail with "403: this member is disabled"
    When the user's cards are listed
    Then one card stands for "linear" and its explanation says its calls fail with "403: this member is disabled"

  @id:cards-before-failing-read @unit
  Scenario: A card stored before waits said how calls fail reads as a wait for a sign-in
    Given a stored card of a wait for "linear" written without a failing error
    When the daemon reads it after an update
    Then it is a wait for "linear" to be signed in to, ended by its first report of "linear" connected
