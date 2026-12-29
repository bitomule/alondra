@spec:task-ownership.card-owner
@decision:a-node-card-belongs-to-its-task
Feature: A card a task's node writes belongs to the task
  A task may run in several sessions one after another: a new session after a refused launch, a
  change of account, a stage handover. A card any of them writes for the user belongs to the task,
  not to the session that wrote it. The session that holds the task now acts on it as its author
  would: it lists it among its open cards, withdraws it, replaces it, and is held to the rules a
  card puts on its author (one blocking question at a time, a clarification answered before
  anything else). The delivery gate already counts every unanswered card of the task, so the
  session that delivers can always clear what holds it back. A blocking question an earlier session
  asked the orchestrator is the task's too: the session that holds the task now waits on it when it
  rests, and gets its answer. A session of another task still never
  lists, withdraws or replaces it, a node never withdraws a card the orchestrator or Alondra wrote,
  and the orchestrator never withdraws a node's card.

  @id:listed-by-the-next-session @unit
  Scenario: The session that holds the task now lists the card an earlier session wrote
    Given session "a" of task "t1" asked the user "Go back to the previous toolchain?"
    And session "a" ended and session "b" holds task "t1" now
    When session "b" reads the open cards of task "t1"
    Then the list holds the card "Go back to the previous toolchain?"
    And session "c" of task "t2" reads no card of task "t1"

  @id:withdrawn-then-delivered @unit
  Scenario: The session that holds the task now withdraws the earlier card and delivers
    Given session "a" of task "t1" asked the user "Go back to the previous toolchain?"
    And session "a" ended and session "b" holds task "t1" now
    And a final result of session "b" is refused with "unanswered_questions"
    When session "b" withdraws the card "Go back to the previous toolchain?"
    Then the card is closed without an answer
    And the final result of session "b" is accepted for the user's review

  @id:replaced-by-the-next-session @unit
  Scenario: The session that holds the task now replaces the earlier card
    Given session "a" of task "t1" asked the user "Go back to the previous toolchain?"
    And session "a" ended and session "b" holds task "t1" now
    When session "b" asks "Keep the current toolchain?" replacing the card "Go back to the previous toolchain?"
    Then the card "Go back to the previous toolchain?" is closed and "Keep the current toolchain?" is open

  @id:held-to-the-card-rules @unit
  Scenario Outline: The session that holds the task now is held to the rules of the earlier card
    Given session "a" of task "t1" asked the user a blocking "Go back to the previous toolchain?"
    And <what happened to the card>
    And session "a" ended and session "b" holds task "t1" now
    When session "b" asks the user a blocking "Keep the current toolchain?" without replacing it
    Then the question is refused with "<code>"

    Examples:
      | what happened to the card                                         | code                  |
      | nothing more happened                                             | ask_already_open      |
      | the user asked to clarify it, and the request reached session "b" | clarification_pending |

  @id:waits-on-the-orchestrator @unit
  Scenario: The session that holds the task now waits on the question an earlier session asked the orchestrator
    Given session "a" of task "t1" asked the orchestrator a blocking "Go back to the previous toolchain?"
    And session "a" ended and session "b" holds task "t1" now
    When a turn of session "b" ends with nothing else under way
    Then task "t1" waits for the orchestrator on "Go back to the previous toolchain?"
    And session "b" is told nothing until the orchestrator answers
    And when the orchestrator answers "yes", session "b" gets the answer exactly once

  @id:only-the-tasks-node @unit
  Scenario Outline: Only the node of the card's task acts on a node's card
    Given session "a" of task "t1" asked the user "Go back to the previous toolchain?"
    And the orchestrator wrote the card "Which account?" on task "t1"
    And session "a" ended and session "b" holds task "t1" now
    When <who> <does what>
    Then it is refused with "forbidden" and the card stays open

    Examples:
      | who                      | does what                                                    |
      | session "c" of task "t2" | withdraws the card "Go back to the previous toolchain?"      |
      | session "c" of task "t2" | sends a card replacing "Go back to the previous toolchain?"  |
      | session "b" of task "t1" | withdraws the card "Which account?"                          |
      | the orchestrator         | withdraws the card "Go back to the previous toolchain?"      |
