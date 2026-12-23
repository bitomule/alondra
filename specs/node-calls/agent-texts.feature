@spec:node-calls.agent-texts
Feature: What Alondra tells its agents agrees with the tools and rules they have
  Alondra starts a node with a text of its own and a skill, and gives the orchestrator a note about
  the model of each request. Those texts name only tools the agent can call, send it to guides it
  can read, and leave each rule in one place, so two texts never tell the same agent opposite things.

  @id:every-guide-can-be-read @unit
  Scenario: A node can read every guide its texts send it to
    Given the MCP server of a node
    When the node lists its tools
    Then read_skill offers the names "alondra", "spec-design" and "spec-validation"

  @id:start-text-names-usable-tools @unit
  Scenario: The text a node starts with names only tools a node can use
    Given a task for a Claude node
    When Alondra writes the text the node starts with
    Then the tools it names are exactly ask, EnterPlanMode, ExitPlanMode, request_action and present_result
    And it says a finding goes in the result the node delivers

  @id:auto-effort-follows-the-skill @unit
  Scenario: With effort auto the orchestrator chooses the model by the rules of its skill
    Given a request for Claude with effort auto and no model requested
    When Alondra writes the note about effort for the orchestrator
    Then the note says to choose the model and effort of each task with the section "Choose the model and effort for each task" of its skill
    And the note names no model

  @id:only-own-processes @review
  Scenario: The node's skill keeps a node from stopping or deleting what is not its own
    Criteria: it says to stop only a process the node started, by the PID or task id it holds, and never by name or by the port it listens on
    Criteria: it says what to do when another process is in the way: use another port or folder, or ask
    Criteria: it says to look at what a delete, reset or overwrite reaches before running it, and to leave alone work the node did not make
    Given the skill of a node
    When it says how to stop a process or delete something on a Mac other agents share
    Then it says to stop only a process the node started, by the PID or task id it holds, and never by name or by the port it listens on
    And it says what to do when another process is in the way: use another port or folder, or ask
    And it says to look at what a delete, reset or overwrite reaches before running it, and to leave alone work the node did not make
