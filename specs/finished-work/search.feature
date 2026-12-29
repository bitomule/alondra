@spec:finished-work.search @bazel
Feature: The orchestrator and the agents search finished work by its words
  Before Alondra creates a task or asks the user, it can look for work that is already done or
  already decided. The search reads closed requests and tasks that are done or cancelled, archived
  ones included: what was asked, what was delivered and what was answered. It finds words, never
  meanings: "simulador" does not find "simulator". It does not read the code of a project, the
  conversations of the agents or the files attached to a card.

  Rule: What is searched
    When: finished work is searched
    Then: the results come from closed requests and ended tasks, and from nothing still open

    Scenario Outline: Each part of finished work is found by its own words
      Given a done task of a closed request where the word "marmot" is only in <place>
      When "marmot" is searched
      Then there is exactly 1 result, of kind "<kind>"

      Examples:
        | place                                             | kind     |
        | the text of the request                           | request  |
        | the answer the request was closed with            | request  |
        | the title of the task                             | task     |
        | the reason the task was cancelled with            | task     |
        | the title of its final result                     | delivery |
        | the body of its final result                      | delivery |
        | the plan its final result proposes                | delivery |
        | the title of a question that was answered         | decision |
        | the content of a question that was answered       | decision |
        | an option of a question that was answered         | decision |
        | what the user wrote as the answer                 | decision |
        | the changes the user asked for on a delivery      | decision |

    Scenario Outline: What is not finished work is not found
      Given the word "marmot" is only in <place>
      When "marmot" is searched
      Then there are 0 results

      Examples:
        | place                                                      |
        | a request that is still open                               |
        | the title of a task that is running                        |
        | a question answered in a task that is running              |
        | a notice of a done task that asks for nothing              |
        | a question of a done task that nobody answered             |
        | a delivery its agent withdrew                              |
        | the command of a permission the user gave in a done task   |
        | a card Alondra itself opened to recover a task             |
        | a message sent only to keep the agents running             |

    Scenario: A reopened task leaves the results until it ends again
      Given a done task whose title holds "marmot", found by a search
      When the task is reopened and "marmot" is searched, and searched again once the task is done
      Then the first search has 0 results and the second has 1

  Rule: How words match
    When: words are searched
    Then: a result holds all of them, whatever their case, accents and order

    Scenario Outline: Case and accents make no difference
      Given a done task titled "<title>"
      When "<words>" is searched
      Then the task is found

      Examples:
        | title                      | words          |
        | Revisión de la conexión    | revision       |
        | Revision of the connection | REVISIÓN       |
        | Año nuevo                  | ano            |
        | Borrar el worktree         | worktree BORRAR |

    Scenario: A word finds the words that start with it
      Given the done tasks "Clean worktrees", "Clean the worktree" and "Clean the tree"
      When "worktree" is searched
      Then the results are exactly "Clean worktrees" and "Clean the worktree"

    Scenario: Every word has to be in the same request, title, delivery or decision
      Given a done task with a delivery that holds "ledger" and "conflict" and another delivery that holds only "ledger"
      When "conflict ledger" is searched
      Then there is exactly 1 result, the first delivery

    Scenario Outline: Signs are never read as search commands
      Given a done task titled "Fix task-close NOT retried (#1259)"
      When "<words>" is searched
      Then the task is found

      Examples:
        | words            |
        | task-close       |
        | #1259            |
        | "task-close"     |
        | NOT retried      |
        | retried*         |
        | (retried         |

    Scenario Outline: A search without a usable text is refused
      When a search is sent with <text>
      Then it is refused with the code "invalid_input" and the message "<message>"

      Examples:
        | text                    | message                                      |
        | no letter or digit      | Write at least one word to search            |
        | more than 200 characters | Search with at most 200 characters           |

  Rule: What a result says
    When: a result is listed
    Then: it says where it comes from, when it was, how it ended and who answered

    Scenario: A result carries its source
      Given the done task "Shorten the retry wait" of the closed request "Retries are slow", whose pull request "acme/shop#41" merged
      And its final result, delivered on 2026-11-28 at 10:00 UTC, holds "backoff"
      When "backoff" is searched
      Then the result has the kind "delivery", the id and title of the task, the id and title of the request and the project
      And its date is "2026-11-28T10:00:00Z", it ended as "done" and its pull request is "acme/shop#41", "merged"
      And its reference opens that delivery

    Scenario Outline: A result says how its work ended
      Given <work> whose title holds "marmot"
      When "marmot" is searched
      Then the result says it ended as "<ended>"

      Examples:
        | work                                                       | ended     |
        | a done task                                                | done      |
        | a cancelled task                                           | cancelled |
        | a closed request that was answered or whose tasks ended    | closed    |
        | a request that was withdrawn                               | withdrawn |
        | a request closed because an open task already carried it   | folded    |

    Scenario Outline: The date of a result is when it happened
      Given a result of kind "<kind>"
      When it is listed
      Then its date is <date>

      Examples:
        | kind     | date                                                                   |
        | task     | when the task ended                                                    |
        | delivery | when it was delivered                                                  |
        | decision | when it was answered                                                   |
        | request  | when its last task ended, or when it was asked if it never had a task  |

    Scenario Outline: A decision says who made it
      Given a done task with a question that <who> answered with "Keep both"
      When "Keep both" is searched
      Then the result has the answer "Keep both." and says it was answered by "<by>"

      Examples:
        | who                              | by           |
        | the user                         | user         |
        | the orchestrator                 | orchestrator |
        | another agent                    | agent        |
        | Alondra itself                   | alondra      |

    Scenario: The fragment shows the words where they were found
      Given a done task whose final result has 20,000 characters and holds "marmot" once, in the middle
      When "marmot" is searched
      Then the fragment of the result holds "marmot" and has at most 300 characters

  Rule: Which results come first
    When: there are several results
    Then: those with the words in their title come first, and the newest first among equals

    Scenario: Titles first, then the newest
      Given a delivery of 2026-11-30 and one of 2026-11-20 that hold "marmot" only in their body
      And the tasks ended on 2026-11-10 and 2026-11-25 with "marmot" in their title
      When "marmot" is searched
      Then the results are those of 2026-11-25, 2026-11-10, 2026-11-30 and 2026-11-20

    Scenario Outline: Results come in pages
      Given 25 done tasks whose titles hold "marmot"
      When "marmot" is searched with <limit>
      Then <listed> results are listed, the total is 25 and following every next page lists each task once

      Examples:
        | limit         | listed |
        | no limit      | 10     |
        | a limit of 20 | 20     |

    Scenario: A limit over 20 is refused
      When a search is sent with a limit of 21
      Then it is refused with the code "invalid_input" and the message "Ask for 1 to 20 results"
