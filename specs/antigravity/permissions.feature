@spec:antigravity-permissions.permissions
Feature: agy's permission requests become the node's decisions
  A permission agy asks for a tool call during a turn
  ("session/request_permission") becomes a decision of the
  node: a permission when agy offers an option to allow once or to
  reject once, and otherwise a question whose options are agy's own. Alondra
  answers with exactly one of agy's options, never one that would write a
  lasting rule into the user's agy settings ("allow_always",
  "reject_always"). The host answers by itself only what needs no person:
  what a node may never do, refused in every mode before anyone is asked;
  what agy's sandbox already confines and Alondra's own tools, as the spec
  "antigravity.sandbox" says; and everything else in the mode that never
  asks. A call agy runs without asking never reaches the host, so the refusal
  covers only the calls agy asks about. A decision names agy's own tool
  ("run_command", "write_file") and carries the command, its summary and the
  file it touches where the card looks for them, beside agy's request as it
  was sent, so the card never shows the request's JSON.

  @id:request-becomes-a-permission @unit
  Scenario: A request with an allow once option is asked as a permission
    Given a turn in which agy asks permission for the tool call "call_1" named "run_command" and titled "make test", whose arguments have "BypassSandbox" true, "CommandLine" "make test" and "toolSummary" "Run the tests", offering "Allow" (allow_once), "Always allow" (allow_always) and "Deny" (reject_once)
    When the host reports it
    Then it reports a decision of kind "permission" with the request id "string:1" and the tool use id "call_1"
    And the decision names the provider "antigravity", the method "session/request_permission", the tool "run_command", agy's options and tool call as sent and agy's session
    And its input has "command" "make test" and "description" "Run the tests"
    And a tool call with no name is named by its title

  @id:allow-selects-allow-once @unit
  Scenario: Allowing selects the allow once option and nothing else
    Given a permission request offering "Always allow" (allow_always), "Allow" (allow_once) and "Deny" (reject_once)
    When the node allows it
    Then agy receives the option "allow" selected
    And the request is settled "answered"

  @id:never-an-always-option @unit
  Scenario: Alondra never selects an option that writes a lasting rule
    Given a permission request offering "Always allow" (allow_always) and "Deny" (reject_once) and no allow once option
    When the node allows it, or answers it with the "allow_always" option
    Then the answer is refused and agy receives nothing

  @id:stale-or-repeated-answer-refused @unit
  Scenario: An answer for another epoch, or a second answer, is refused
    Given an open permission request
    When the node answers it with an epoch that is not the request's
    Then that answer is refused
    And after one answer is taken, answering the same request again is refused

  @id:deny-selects-reject-once @unit
  Scenario: Denying selects the reject once option
    Given a permission request offering "Allow" (allow_once) and "Deny" (reject_once)
    When the node denies it with the message "Not now"
    Then the host is told to deny with "Not now", and agy receives the option "deny" selected

  @id:request-without-allow-or-reject-is-a-question @unit
  Scenario: A request that offers neither allow once nor reject once is a question
    Given a permission request titled "make test" offering only "Use the new parser" and "Keep the old parser", both of kind "other"
    When the host reports it
    Then it reports a decision of kind "question" asking "make test" with the options "Use the new parser" and "Keep the old parser"
    And answering with the option "option-b" selects "option-b" for agy, while an option agy did not offer is refused
    And denying the question answers agy "cancelled"

  @id:question-answered-by-its-own-options @unit
  Scenario: A question is answered with exactly one of its own options
    Given a question offering "Keep the current schema", "Migrate the schema" and "Remember: always migrate" (allow_always)
    When the node answers it
    Then the answer "Migrate the schema" selects that option
    And the answers "Remember: always migrate", "Something the request does not offer" and two answers at once are refused

  @id:other-answers-are-refused @unit
  Scenario: Answers that are not Antigravity's to take are refused
    Given a permission request offering "Allow" (allow_once)
    When the node answers it as superseded, declined, accepted with text, or with a free answer
    Then each answer is refused

  @id:own-tools-asked-in-plan-mode @unit
  Scenario: In plan mode, Alondra's own tools are asked like any other
    Given an agy that offers the modes "default", "accept-edits" and "plan", and a node that switches to the mode "plan"
    When agy asks permission for "call_mcp_tool" with "ServerName" "alondra" and "ToolName" "present_result"
    Then agy received "session/set_mode" "plan" and the request is reported as a decision

  @id:own-answers-are-not-counted @unit
  Scenario: Requests the host answers by itself never use up the decisions a session keeps
    Given a node in Alondra's default mode whose agy asks 300 times for "call_mcp_tool" with "ServerName" "alondra" and then asks for a command that leaves the sandbox
    When the turn runs
    Then the host answers the 300 requests itself
    And the request "string:301" is reported as a decision, can be allowed, and the turn ends "end_turn"

  @id:interrupt-cancels-pending-request @unit
  Scenario: Interrupting a turn cancels its open request
    Given a turn waiting on a permission request
    When the node interrupts the turn
    Then the request is settled "cancelled" and agy's request is answered "cancelled"
    And a later answer to that request is refused

  @id:own-tools-never-ask-the-user @unit
  Scenario: A node's call to Alondra's own tools never asks the user
    Given a node in Alondra's default mode, whatever modes agy offers
    When agy asks permission for one of Alondra's own tools
    Then the host answers it with its allow once option and no decision reaches the user

  @id:oversized-request-is-refused @unit
  Scenario: A permission request too large to keep is refused and the session goes on
    Given a node in the middle of a turn
    When agy asks a permission whose request takes more than 458752 bytes
    Then the host answers it with its reject once option, or "cancelled" when it has none
    And it reports "decision_too_large" and the session goes on

  @id:long-session-keeps-answering @unit
  Scenario: A long session keeps asking and answering
    Given a session in which the user answered 300 permission cards, never more than a few open at once
    When agy asks for another permission
    Then it reaches the user as a decision that can be answered, and the session goes on

  @id:veto-refuses-a-command @unit
  Scenario: A command a node may never run is refused before anyone is asked
    Given a node in Alondra's default mode
    When agy asks permission for a "run_command" call whose "CommandLine" is "alondra answer t-1 yes", offering "Allow" (allow_once) and "Deny" (reject_once)
    Then the host answers it with the option "deny" selected
    And no decision is reported, and the turn ends "end_turn"

  @id:veto-refuses-a-path @unit
  Scenario: Reading or writing a path a node may never touch is refused
    Given a node in Alondra's default mode
    When agy asks permission to read the "AbsolutePath" "/Users/ana/Library/Containers/com.example/data", and then to write the "TargetFile" "/Users/ana/.alondra/tui-key.pem"
    Then the host answers both with the option "deny" selected and reports no decision

  @id:veto-cancels-without-reject @unit
  Scenario: A refused call without a reject once option is cancelled
    Given a node in Alondra's default mode
    When agy asks permission for the command line "find ~ -name x" offering only "Allow" (allow_once)
    Then the host answers it "cancelled" and reports no decision

  @id:veto-in-plan-mode @unit
  Scenario: Plan mode refuses the same calls
    Given a node that switches to the mode "plan"
    When agy asks permission for the command line "alondra send orchestrator hola"
    Then the host answers it with the option "deny" selected and reports no decision

  @id:veto-same-answers @unit
  Scenario: agy's calls get the answers of the shared list of cases
    Given every case of the shared list of what nodes may never do, as agy asks it: a command in "CommandLine", a read in "AbsolutePath", a write in "TargetFile"
    When the host checks each
    Then each refused case is refused with the reason the list gives, and each allowed case goes on to the normal permission flow

  @id:recorded-edit-request-reads-as-a-file @unit
  Scenario: The edit request a real agy sent reaches the user as a file, not as JSON
    Given the request a real agy sent for the tool call named "write_file" of kind "edit", titled "File .scratch/.gitignore", whose arguments have "Path" "/Users/ana/Projects/lumo-wt/.scratch/.gitignore", "Content" "*" and "Overwrite" true, with its diff and its location, in a node in plan mode
    When it reaches the user
    Then the card is titled "write_file: /Users/ana/Projects/lumo-wt/.scratch/.gitignore"
    And its body names that file and shows the new content "*"
    And its body holds none of the request's JSON: no "toolCall", "rawInput", "options" or "sessionUpdate"
