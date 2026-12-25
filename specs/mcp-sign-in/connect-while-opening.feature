@spec:mcp-sign-in.connect-while-opening
Feature: Connect while Claude is still opening the sign-in
  A node that rested starts its host and resumes its session before its Claude can open a
  sign-in, which may take longer than an app waits for a reply: 20 s over a direct or an iroh
  connection. Connect waits up to 12 s for Claude's answer. When Claude has not answered by then,
  it says that Claude is still opening the sign-in, and the next Connect waits for that same
  sign-in instead of asking Claude for another. The Mac and iPhone apps and the TUI ask again by
  themselves, up to 12 times, so one press of Connect opens the browser.

  @id:still-opening-answer @unit
  Scenario: Connect says Claude is still opening the sign-in, and the next Connect gets its page
    Given a task waits for the MCP server "linear" and its node's Claude has not answered the sign-in yet
    When the user presses Connect
    Then Connect answers that Claude is still opening the sign-in to "linear"
    And when Claude opens it, the next Connect answers its page without asking Claude for another sign-in
    And every Connect after answers the same page while Claude listens

  @id:tui-asks-again @unit
  Scenario: The TUI asks again while Claude is still opening the sign-in
    Given the Mac answers Connect twice with "opening" and then with the sign-in page
    When the user presses Connect in the TUI
    Then the TUI asks three times, pausing between two asks, and gets the page
    And it stops asking after its last ask, and an error is not asked again

  @id:apps-ask-again @unit
  Scenario: The Mac and iPhone apps ask again while Claude is still opening the sign-in
    Given the Mac answers Connect twice with "opening" and then with a sign-in page that comes back to port 53682
    When the sign-in sheet appears
    Then the app asks three times and opens the page
    And when the Mac keeps answering "opening", the sheet says no node can open it now
