@spec:node-stall.interrupt
Feature: The orchestrator interrupts the agent a task runs now
  The orchestrator interrupts the turn of the agent that works on a task, which runs through
  the Agent SDK, as every stage of a task in stages does. An agent whose stage already ended
  has no turn to interrupt: the refusal says so and names the agent the task runs now.

  @id:sdk-agent @unit
  Scenario: The validator of a staged task runs through the Agent SDK
    Given staged task "t-a" whose validator "agent-v" runs a turn through the Agent SDK
    When the orchestrator interrupts "agent-v"
    Then the reply is the JSON object with "interrupted" set to "agent-v"
    And the turn of "agent-v" is interrupted

  @id:sdk-agent-resting @unit
  Scenario: Nothing runs on an agent of the Agent SDK
    Given staged task "t-a" whose validator "agent-v" runs through the Agent SDK and rests between turns
    When the orchestrator interrupts "agent-v"
    Then it is refused with "conflict" and the refusal "nothing_to_interrupt"

  @id:ended-stage-agent @unit
  Scenario: An agent of a stage that ended
    Given staged task "t-a" whose author "agent-a" handed it over to its implementer "agent-i"
    When the orchestrator interrupts "agent-a"
    Then it is refused with "agent_ended" naming "agent-i" as the agent "t-a" runs now
