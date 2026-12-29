@spec:finished-work.reading @bazel
Feature: A result opens whole
  A result shows a fragment. Its reference opens the whole delivery, decision, request or task, as
  Alondra keeps it, and changes nothing.

  Scenario: A decision opens with what was asked and what was answered
    Given a done task with a question that has a title, a reason, a content and the options "Keep both" and "Keep one"
    And the user answered "Keep one" and wrote "The second is never used"
    When its reference is opened
    Then it gives the title, the reason, the whole content, both options with their descriptions, the answer "Keep one. The second is never used", that the user answered it and when

  Scenario: A delivery opens with its body, its plan and what the user asked to change
    Given a done task whose final result has a body and a plan and came back once with "Use the short name"
    When its reference is opened
    Then it gives the whole body, the whole plan, "Use the short name" as the user's and the pull requests of the task

  Scenario: A task and a request open with what they hold
    Given a task cancelled with a reason, and its closed request with an answer
    When the reference of each is opened
    Then the task gives its title, its reason and the references of its deliveries and decisions
    And the request gives its whole text, its answer and the ids, titles and states of its tasks

  Scenario: A long text comes in pages that join into the whole
    Given a delivery whose body has 50,000 bytes with accents and emoji
    When its reference is opened and every next page is followed
    Then each page holds at most 12,000 bytes of text
    And the pages joined are exactly the text Alondra keeps

  Scenario: A text Alondra shortened long ago says so
    Given a delivery that an earlier version of Alondra shortened
    When its reference is opened
    Then it says the text was shortened

  Scenario: Work that is open again does not open
    Given the reference of a delivery of a done task that was reopened later
    When the reference is opened
    Then it is refused with the code "not_found"

  Scenario: Searching and opening change nothing of the work
    Given finished work with a result the user has not read
    When it is searched and its delivery is opened
    Then the tasks, requests and cards are as they were and the result is still unread
