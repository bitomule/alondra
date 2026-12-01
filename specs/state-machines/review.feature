@spec:state-machines.review
Feature: Every change of state is reviewed and documented
  A change to the code that holds the state of tasks, nodes, the store, the providers or the relay
  is reviewed against "docs/architecture/state-machines-review.md", and
  "docs/architecture/state-machines.md" is kept saying what the code does. Both are judgments: the
  validator reads the changed tree and the two documents and records whether they hold.

  @id:every-state-answers-seven-questions @judged
  Scenario: Every changed piece of state answers the seven questions
    Given a commit that changes files the inputs of "state-machines" match
    When the changed tree is reviewed with "docs/architecture/state-machines-review.md"
    Then every changed piece of state answers its seven questions: one source of truth, allowed transitions, no state without a way out, old answers not applied again, what survives a restart, concurrency, and time decides nothing a fact should decide
    And each answer names the path and line of the changed tree that shows it
    And no finding the change introduces is left unfixed

  @id:document-says-what-the-code-does @judged
  Scenario: The state machines document says what the code does
    Given a commit that changes files the inputs of "state-machines" match
    When "docs/architecture/state-machines.md" is read against the changed tree
    Then the section, the state-machine block, the state-files block and the timers block of every machine the change touches say what the code now does
