@spec:delivery-card.boundary
@decision:component-boundaries
Feature: What the delivery card may reach
  The delivery card draws what Alondra already read and kept of a delivery. It never
  reads a worktree, runs a program or asks the network while a card is drawn, so the
  same state draws the same card in every client and on a replay.

  @id:draws-from-state-only @boundary:dependencies
  Scenario: The card's Rust code never reaches the disk, the network, a program or a thread
    Given the Rust files the component "delivery-card" owns
    When they are searched for "std::fs", "std::process", "std::net" and "std::thread"
    Then none of them is used

  @id:depends-only-on-task-flow @boundary:dependencies
  Scenario: The only component the card depends on is the task flow
    Given the boundary of "delivery-card"
    When the components it depends on are listed
    Then they are exactly "task-flow"
