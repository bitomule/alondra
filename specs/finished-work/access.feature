@spec:finished-work.access
@decision:an-agent-searches-only-its-project @bazel
Feature: Who finds which finished work
  The orchestrator works for every project, so it searches them all. The agent of a task works for
  one project and finds only that one's work, whatever it asks for.

  Scenario: The orchestrator searches every project
    Given done tasks of the projects "shop" and "blog" whose titles hold "marmot"
    When the orchestrator searches "marmot"
    Then it finds both, each with its project

  Scenario: The orchestrator can keep to one project
    Given done tasks of the projects "shop" and "blog" whose titles hold "marmot"
    When the orchestrator searches "marmot" in the project "shop"
    Then it finds only the task of "shop"

  Scenario: An agent never finds the work of another project
    Given requests, tasks, deliveries and decisions of the projects "shop" and "blog" that hold "marmot"
    When the agent of a task of "shop" searches "marmot"
    Then every result is of "shop" and the total counts only those

  Scenario: An agent that names a project is refused
    Given a done task of the project "blog" whose title holds "marmot"
    When the agent of a task of "shop" searches "marmot" in the project "blog"
    Then it is refused with the code "forbidden" and the message "An agent searches only the project of its task"

  Scenario: Work of another project looks the same to an agent as work that does not exist
    Given the reference of a delivery of the project "blog"
    When the agent of a task of "shop" opens that reference and one that does not exist
    Then both are refused with the code "not_found" and the same message

  Scenario Outline: The project of a request
    Given a closed request <request> whose text holds "marmot"
    When the agent of a task of "shop" searches "marmot"
    Then there are <results> results

    Examples:
      | request                                                          | results |
      | sent to the project "shop"                                       | 1       |
      | sent to no project, whose tasks are all of "shop"                | 1       |
      | sent to no project, with a task of "shop" and another of "blog"  | 0       |
      | sent to no project and without tasks                             | 0       |

  Scenario: The agent of a task without a project searches nothing
    Given a done task without a project whose title holds "marmot"
    When the agent of another task without a project searches "marmot"
    Then it is refused with the code "no_project" and the message "Your task belongs to no project, so it has no finished work to search"

  Scenario: Only a current agent or the orchestrator can search
    When a search and an opening arrive without the credential of a current agent or of the orchestrator
    Then both are refused with the code "forbidden"
