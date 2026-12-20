@spec:node-calls.validation-calls
@decision:a-validation-call-is-answered-within-the-wait
Feature: A validation call always gets a sure answer
  Recording a validation (record_validation) and asking for validation (ready_for_validation) make
  Alondra read the task's commit with git. On a busy Mac that read can outlast the 30 seconds a
  node's MCP server waits for an answer. Alondra answers each of these calls within 20 seconds:
  with its outcome, or with "validation_pending", which says nothing is recorded yet and that the
  same call sent again joins the work under way. The work goes on when the node stops waiting. The
  same call sent again, by the same node with the same arguments, joins it instead of starting
  another, whatever command id it carries. Reading the commit never holds back the calls of other
  nodes. What it answers to ready_for_validation says what the agent does next: the agent of a task
  without stages validates the round itself, so it is told to run and record the checks, never to
  end its turn as if another agent took the round over.

  @id:slow-record-answers-pending @unit
  Scenario: A record that waits on git is answered within the wait
    Given round 1 of a task's validation is open on commit "c1", which git reads slower than the 20 seconds Alondra answers within
    When the agent records "billing/unit" (suite) as met
    Then Alondra answers within 20 seconds with "validation_pending"
    And the answer says nothing is recorded yet and that the same call sent again joins the reading under way
    And the round holds no record of "billing/unit" yet

  @id:cut-record-is-recorded-once @unit
  Scenario: A record whose call was cut is recorded once
    Given round 1 of a task's validation is open on commit "c1", which git reads slower than the 20 seconds Alondra answers within
    And the agent recorded "billing/unit" (suite) as met and its MCP server stopped waiting before any answer
    When git finishes reading "c1"
    Then the round holds exactly one record of "billing/unit" (suite), met, at the fingerprint Alondra read of "c1"

  @id:cut-record-is-recorded-once-2 @unit
  Scenario: A record whose call was cut is recorded once (2)
    Given round 1 of a task's validation is open on commit "c1", which git reads slower than the 20 seconds Alondra answers within
    And the agent recorded "billing/unit" (suite) as met and its MCP server stopped waiting before any answer
    And git finishes reading "c1"
    And the round holds exactly one record of "billing/unit" (suite), met, at the fingerprint Alondra read of "c1"
    When the agent sends the same record again with another command id
    Then Alondra answers it with the outcome of the first send
    And the round still holds exactly one record of "billing/unit" (suite)

  @id:resend-joins-the-reading @unit
  Scenario: Sending the same record again while it runs joins it
    Given round 1 of a task's validation is open on commit "c1", which git reads slower than the 20 seconds Alondra answers within
    And the agent recorded "billing/unit" (suite) as met and was answered "validation_pending"
    When it sends the same record again with another command id before git finishes
    And git finishes reading "c1"
    Then the second send is answered with the outcome of the record
    And git read the files of "c1" once for both sends

  @id:another-record-runs-on-its-own @unit
  Scenario: A different record never takes the outcome of another
    Given round 1 of a task's validation is open on commit "c1", which git reads slower than the 20 seconds Alondra answers within
    And the agent recorded "billing/unit" (suite) as met and was answered "validation_pending"
    When it records "billing.partial/part" (adequate) as met
    And git finishes reading "c1"
    Then the round holds one record of "billing/unit" (suite) and one of "billing.partial/part" (adequate)

  @id:ready-sent-again-joins @unit
  Scenario: Asking for validation again while the first call runs joins it
    Given a task without stages whose specs the user approved, with no round open, at commit "c1", which git reads slower than the 20 seconds Alondra answers within
    And the agent called ready_for_validation and was answered "validation_pending"
    When it calls ready_for_validation again before git finishes
    And git finishes reading "c1"
    Then the second call is answered with the outcome of the first
    And the task has exactly one round of validation, open on "c1"

  @id:reading-holds-back-no-other-call @unit
  Scenario: Readings that wait on git do not hold back other calls
    Given two records of different validations of a round, both waiting on git to read the round's commit
    When the agent asks the user a question
    Then the question's card is stored while both records still wait on git

  @id:own-round-answer @unit
  Scenario: The agent that validates its own round is told to validate it
    Given a task without stages with approved specs whose commit the engine lists as not validated
    When its agent calls ready_for_validation and the round opens
    Then the answer says the agent validates the round itself and no other agent takes it over
    And the answer tells it to run and judge each listed check, record each with record_validation and deliver with present_result
    And the answer does not tell it to end its turn
