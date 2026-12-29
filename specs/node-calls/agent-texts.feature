@spec:node-calls.agent-texts
Feature: What Alondra tells its agents agrees with the tools and rules they have
  Alondra starts a node with a text of its own and gives it guides to read. The start text names only
  tools the node can use, every guide it is sent to can be read, and no guide sends it to a tool only
  the orchestrator has. The note about the model of a request leaves that choice to the
  orchestrator's skill, and the node's skill keeps it away from what is not its own. Everything an
  agent reads from Alondra names tools; the commands of the terminal are for people.

  @id:every-guide-can-be-read @bazel
  Scenario: A node can read every guide its texts send it to
    Given the MCP server of a node
    When the node lists its tools
    Then read_skill offers the names "alondra", "spec-design" and "spec-validation"

  @id:start-text-names-usable-tools @bazel
  Scenario: The text a node starts with names only tools a node can use
    Given a task for a Claude node
    When Alondra writes the text the node starts with
    Then the tools it names are exactly ask, EnterPlanMode, ExitPlanMode, request_action and present_result
    And it says a finding goes in the result the node delivers

  @id:guides-name-no-orchestrator-tool @bazel
  Scenario: The guides of a node name no tool that only the orchestrator has
    Given the guides "alondra", "spec-design" and "spec-validation" of a node
    When the tools they name are compared with the tools of the orchestrator
    Then none of them is a tool the orchestrator has and a node does not

  @bazel
  Scenario Outline: What an agent reads from Alondra names tools and no command of alondra
    Given <texts>
    When they are searched for "alondra" or "alondra-spec" followed by one of the program's commands
    Then the search finds 0 places

    Examples:
      | texts                                                                             |
      | the guides of a node and of the orchestrator                                      |
      | the names, descriptions and fields of the tools of a node and of the orchestrator |
      | the texts of the refusals of the node veto                                        |
      | the missions, messages and refusals Alondra's daemon writes for an agent          |

  @agent
  Scenario: The repository's instructions tell an agent from a person
    Criteria: they say that an agent Alondra runs uses spec_validate, spec_run and record_validation
    Criteria: they say that a person, or an agent outside Alondra, uses alondra spec validate and alondra spec run in the terminal, and probata judge for a judgment
    Criteria: no line of them sends an agent Alondra runs to a command of the installed alondra
    Given the repository's AGENTS.md, docs/agents/closing.md and docs/running-tests.md
    When an agent and a person read how to validate a change
    Then they say that an agent Alondra runs uses spec_validate, spec_run and record_validation
    And they say that a person, or an agent outside Alondra, uses alondra spec validate and alondra spec run in the terminal, and probata judge for a judgment
    And no line of them sends an agent Alondra runs to a command of the installed alondra

  @id:auto-effort-follows-the-skill @bazel
  Scenario: With effort auto the orchestrator chooses the model by the rules of its skill
    Given a request for Claude with effort auto and no model requested
    When Alondra writes the note about effort for the orchestrator
    Then the note says to choose the model and effort of each task with the section "Choose the model and effort for each task" of its skill
    And the note names no model

  @id:only-own-processes @agent
  Scenario: The node's skill keeps a node from stopping or deleting what is not its own
    Criteria: it says to stop only a process the node started, by the PID or task id it holds, and never by name or by the port it listens on
    Criteria: it says what to do when another process is in the way: use another port or folder, or ask
    Criteria: it says to look at what a delete, reset or overwrite reaches before running it, and to leave alone work the node did not make
    Given the skill of a node
    When it says how to stop a process or delete something on a Mac other agents share
    Then it says to stop only a process the node started, by the PID or task id it holds, and never by name or by the port it listens on
    And it says what to do when another process is in the way: use another port or folder, or ask
    And it says to look at what a delete, reset or overwrite reaches before running it, and to leave alone work the node did not make
