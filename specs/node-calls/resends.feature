@spec:node-calls.resends
@decision:a-validation-call-is-answered-within-the-wait
Feature: The MCP server sends a validation call again until it has a sure answer
  A node's MCP server sends record_validation and ready_for_validation up to three times when an
  answer is lost or says "validation_pending": Alondra joins a call sent again to the one under
  way, so sending it again never records anything twice. The agent hears once what happened: the
  outcome, a refusal, or, after three sends without a sure answer, that Alondra may not have it yet
  and that sending the same call again is safe.

  @id:pending-is-sent-again @unit
  Scenario: A pending answer is sent again
    Given Alondra answers the first two sends of a record_validation with "validation_pending" and the third with its outcome
    When the agent calls record_validation once
    Then the MCP server sends it three times
    And the agent is told the validation is recorded at the fingerprint Alondra read of the commit the round validates

  @id:lost-answer-is-sent-again @unit
  Scenario: A lost answer is sent again
    Given Alondra gives no answer to the first send of a ready_for_validation within the 30 seconds the MCP server waits, and answers the second
    When the agent calls ready_for_validation once
    Then the MCP server sends it twice
    And the agent hears the answer to the second send

  @id:three-sends-without-a-sure-answer @unit
  Scenario: Three sends without a sure answer
    Given Alondra gives no answer to any send of a record_validation within the 30 seconds the MCP server waits
    When the agent calls record_validation once
    Then the MCP server sends it three times
    And the agent is told Alondra may not have recorded it yet, and that sending the same call again with the same arguments joins the work under way and never records it twice
    And the agent is not told the result is unconfirmed nor to inspect the durable outcome before going on

  @id:refusal-is-not-sent-again @unit
  Scenario: A refusal is answered at once
    Given Alondra refuses a record_validation with "unknown_subject"
    When the agent calls record_validation once
    Then the MCP server sends it once
    And the agent hears the refusal
