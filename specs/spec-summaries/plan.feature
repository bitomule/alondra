@spec:spec-summaries.plan
@decision:what-the-user-decides-opens-with-a-summary
Feature: A plan opens with what changes, why and a block that shows it
  A plan starts, before the first point of its checklist, with a paragraph that says what changes, a
  paragraph that says why and at least one block that shows it: a table, a Mermaid diagram of a kind
  every client draws, an image or a further short paragraph. Headings may stand between them. A plan
  without that opening goes back to its agent and no card is created, as one without a checklist
  does. Alondra checks the structure and never reads the words. When the plan goes with proposed
  specs, the summary of the specs opens it, so the plan needs no opening of its own.

  @id:refused @unit
  Scenario Outline: A plan without its opening goes back to its agent
    Given a task whose agent proposed no specs
    When it presents a plan that <plan>, followed by a checklist with two points
    Then the plan is denied, no card is created and the agent is told to open with what changes, why and at least one block

    Examples:
      | plan                                                                                  |
      | has nothing before the checklist                                                      |
      | has only headings before the checklist                                                |
      | has one paragraph and a table                                                         |
      | has two paragraphs and no block                                                       |
      | starts with a table and then has two paragraphs                                       |
      | has two paragraphs and a block of code in "rust"                                      |
      | has two paragraphs and a Mermaid diagram that starts with the word "pie"              |
      | has two paragraphs and a bulleted list                                                |
      | has a first paragraph of 401 characters, a second paragraph and a table               |

  @id:block-after-the-checklist @unit
  Scenario: A block after the first point does not open the plan
    Given a task whose agent proposed no specs
    When it presents a plan with two paragraphs, a checklist and then a table
    Then the plan is denied and no card is created

  @id:accepted @unit
  Scenario Outline: A plan with its opening reaches the user
    Given a task whose agent proposed no specs
    When it presents a plan with a paragraph of 400 characters, a second paragraph of 400 characters and <block>, followed by a checklist
    Then the plan's card is created with the plan word for word

    Examples:
      | block                                                        |
      | a table                                                      |
      | a Mermaid diagram that starts with "flowchart LR"            |
      | an image                                                     |
      | a third paragraph                                            |
      | a table, each of the three under a heading of its own        |

  @id:words-not-read @unit
  Scenario Outline: The words of the opening are never read
    Given a task whose agent proposed no specs
    When it presents a plan whose opening has two paragraphs and a table written with <words>
    Then the plan's card is created

    Examples:
      | words                                              |
      | words that name neither a change nor a reason      |
      | Spanish                                            |
      | English                                            |

  @id:both-missing @unit
  Scenario: A plan with neither opening nor checklist hears both at once
    Given a task whose agent proposed no specs
    When it presents a plan that holds one paragraph
    Then the plan is denied once, and what the agent is told names the opening and the checklist

  @id:specs-open-it @unit
  Scenario: The summary of the proposed specs opens the plan
    Given a task whose agent proposed specs with a summary
    When it presents a plan that starts with its checklist
    Then the plan's card is created

  @id:specs-without-summary @unit
  Scenario Outline: Specs with no summary leave the opening to the plan
    Given a task whose <specs>
    When its agent presents a plan that starts with its checklist
    Then the plan is denied and the agent is told to open it

    Examples:
      | specs                                                          |
      | agent proposed specs with the level "none" and no file         |
      | proposed specs were stored by an older version with no summary |

  @id:stored-before @unit
  Scenario: A plan that waited before this rule is read and approved as it was
    Given a plan card stored by an older version, whose plan starts with its checklist
    When Alondra reads its state again and the user approves it
    Then its card showed the plan as it was, and the task goes on with that plan approved
