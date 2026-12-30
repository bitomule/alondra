@spec:finished-work.setbacks @bazel
Feature: The setbacks of a project are listed by date
  Finding what goes wrong more than once needs every setback of a period, not the ones that hold a
  word. The search of finished work also lists them: the changes the user asked for, the validations
  sent back and the questions the user answered, in the tasks that ended between two moments. It
  keeps the rules of the search: nothing still open, and an agent sees only its project.

  Rule: What is a setback
    When: the setbacks of a period are listed
    Then: the results are what came back or had to be asked in the tasks that ended in it, and nothing else

    Scenario Outline: Each setback is listed once, with its kind
      Given a done task that ended in the period and has only <setback>
      When the setbacks of the period are listed
      Then there is exactly 1 result, of kind "<kind>", whose fragment holds "marmot"

      Examples:
        | setback                                                             | kind       |
        | a delivery the user sent back with "Rename marmot"                  | change     |
        | a round of validation sent back with the findings "marmot untested" | validation |
        | a question the user answered with "Use marmot"                      | answer     |

    Scenario Outline: What is no setback is not listed
      Given a done task that ended in the period and has only <event>
      When the setbacks of the period are listed
      Then there are 0 results

      Examples:
        | event                                                 |
        | a delivery the user accepted                          |
        | a round of validation that was delivered              |
        | a merge that failed because of conflicts              |
        | a question the orchestrator answered                  |
        | a permission the user gave                            |
        | a plan the user approved without writing anything     |

    Scenario: A cancelled task counts and one that is still open does not
      Given a cancelled task that ended in the period and a running task, each with a delivery the user sent back
      When the setbacks of the period are listed
      Then there is exactly 1 result, the one of the cancelled task

  Rule: Which period is listed
    When: setbacks are listed between two moments
    Then: a task belongs to the period its end falls in, so two periods that follow each other share no task and miss none

    Scenario: The start is inside the period and the end is not
      Given tasks with a setback that ended on 2026-12-07 at 09:00:00, 2026-12-10 at 12:00:00 and 2026-12-14 at 09:00:00 UTC
      When the setbacks since "2026-12-07T09:00:00Z" until "2026-12-14T09:00:00Z" are listed
      Then the results are those of the tasks of 2026-12-07 and 2026-12-10

    Scenario: A setback goes with the end of its task
      Given a task whose delivery the user sent back on 2026-12-05 and that ended on 2026-12-10
      When the setbacks since "2026-12-07T09:00:00Z" until "2026-12-14T09:00:00Z" are listed
      Then that change is listed, with the date it was asked, "2026-12-05"

    Scenario Outline: A list that cannot be made is refused
      When the setbacks are asked <how>
      Then it is refused with the code "invalid_input" and the message "<message>"

      Examples:
        | how                                                      | message                                                 |
        | with words                                               | Send words or setbacks, not both                        |
        | since "last week"                                        | Write since and until as 2026-12-07T09:00:00Z           |
        | since a moment later than until                          | since must be earlier than until                        |
        | without since, by an agent whose task no schedule started | Say since when, as 2026-12-07T09:00:00Z                 |

  Rule: How setbacks are read
    When: a list of setbacks comes back
    Then: every result names its task and can be opened whole

    Scenario: Results are in the order of their tasks and come in pages
      Given 12 tasks that ended in the period, each with 2 changes the user asked for
      When the setbacks are listed and every next page is followed
      Then the pages hold 10, 10 and 4 results, the total is 24 and each is listed once
      And the results go from the task that ended first to the one that ended last, those of one task together

    Scenario: A validation that was sent back opens with its reasons
      Given a round of validation sent back with findings of 3,000 characters and 2 checks unmet, each with its reasoning
      When its reference is opened
      Then it gives the whole findings, both checks with their whole reasoning and the task they belong to

    Scenario: An agent lists only the setbacks of its project
      Given tasks of the projects "shop" and "blog" that ended in the period, each with a setback of every kind
      When the agent of a task of "shop" lists the setbacks and opens the reference of one of "blog"
      Then every result is of "shop" and the total counts only those
      And the opening is refused with the code "not_found"

    Scenario: The orchestrator lists every project or the one it names
      Given tasks of the projects "shop" and "blog" that ended in the period, each with a setback
      When the orchestrator lists the setbacks, and lists them again in the project "shop"
      Then the first list has those of both projects and the second only those of "shop"

    Scenario: A list of setbacks counts as one search
      Given no use yet
      When an agent lists setbacks that fill 3 pages and follows them all
      Then the agents have 1 search, 1 with results

    Scenario: Listing reads only the tasks of the period
      Given an invented history of 2,500 ended tasks of which 20 ended in the period
      When the setbacks of the period are listed
      Then the cards and validations of exactly 20 tasks are read
