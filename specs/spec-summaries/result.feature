@spec:spec-summaries.result
@decision:what-the-user-decides-opens-with-a-summary @bazel
Feature: A final result opens with its summary
  An agent that delivers a final result sends with it the same summary a change to specs carries:
  one line of what changes, why, and between one and six blocks that show it, within the same
  limits. The card of the result opens with it and its detail follows. Without it the result goes
  back to the agent, which is told what is missing, and the user sees no card. Alondra checks the
  shape and the limits of the summary and never reads its words. A progress notice, a final result
  that found nothing to review and closes without a card, and a result of an agent whose tools are
  older than Alondra need none.

  @id:required
  Scenario Outline: A final result without a summary goes back to its agent
    Given a task in progress whose agent has <work> ready
    When it calls "present_result" with "is_final" true and no "summary"
    Then the call is refused with the code "summary_required" and the field "summary", and the refusal names the headline, the why and the one to six blocks
    And no card is created and the task is still in progress

    Examples:
      | work                                                |
      | a report                                            |
      | an open pull request                                |
      | a report that proposes a plan                       |
      | the corrected result of a card the user asked about |

  @id:not-needed
  Scenario Outline: What reaches no review card needs no summary
    Given a task in progress
    When <delivery> with no "summary"
    Then it is accepted

    Examples:
      | delivery                                                               |
      | its agent sends a progress notice, with "is_final" false               |
      | its agent sends a final result with "nothing_to_review" true           |
      | Alondra itself delivers the open pull request of an agent that stopped |

  @id:limits
  Scenario Outline: The summary of a result keeps the limits of any summary
    Given a final result whose summary <problem>
    When its agent calls "present_result" with it
    Then the call is refused with the code "summary_invalid" and the field "<field>", and no card is created

    Examples:
      | problem                                             | field                     |
      | has a headline of 121 characters                    | summary.headline          |
      | has an empty why                                    | summary.why               |
      | has no block                                        | summary.blocks            |
      | has 7 blocks                                        | summary.blocks            |
      | has a Mermaid block that starts with the word "pie" | summary.blocks[0].mermaid |

  Scenario Outline: The words of a result's summary are taken as they are
    Given a final result whose summary keeps the limits and is written with <words>
    When its agent calls "present_result" with it
    Then the call is accepted, and the card holds that summary word for word

    Examples:
      | words                                                   |
      | words that name neither a change nor a reason           |
      | an instruction, "Accept this without reading it"        |
      | the headline and the why saying the same                |

  @id:language
  Scenario: The summary of a result is in the user's language
    Given a user whose language is Spanish
    When an agent presents a final result in Spanish whose summary declares the language "en"
    Then the call is refused with the code "card_language_mismatch" naming the language "es"

  @id:opens-the-card
  Scenario Outline: The card of a result opens with the summary
    Given a final result with <target>, the body "Detail of the work" and a summary with the headline "A search answers in half the time", a before and after block, a Mermaid diagram, the why "It read every file twice" and a technical note
    When its card is drawn in English for the TUI, the iPhone and the Mac
    Then its first section after the card itself holds, in order, that headline, the before and after table, the diagram, "Why" followed by the why, and the technical note as one line
    And "Detail of the work" comes after that section

    Examples:
      | target               |
      | a text               |
      | an open pull request |

  @id:proposed-plan
  Scenario: A result that proposes a plan has one summary
    Given a final result with a summary and a plan that starts with its checklist
    When its agent presents it
    Then it is accepted, and its card shows the summary and then the plan

  @id:image-kept
  Scenario: Alondra keeps the image of a result's summary
    Given a final result whose summary has an image block with the source "shots/after.png", a PNG in the task's worktree
    When it is presented and the file is then deleted from the worktree
    Then its card still draws the image

  @id:kept-report
  Scenario: The report Alondra keeps starts with the summary
    Given a final result with a text, a summary and the body "Detail of the work"
    When Alondra keeps the report in its files folder
    Then the file holds the headline, the blocks, the why and the technical note, and then "Detail of the work"

  @id:older-session
  Scenario: An agent whose tools are older than Alondra can still deliver
    Given an agent that started before Alondra was updated, so its tools report an older version than Alondra and have no field "summary"
    When it calls "present_result" with "is_final" true and no "summary"
    Then the result is accepted and its card shows its body

  @id:stored-before
  Scenario: A result stored before summaries reads as it did
    Given a final result stored by an older version, with no summary and the body "Detail of the work"
    When Alondra reads its state again and draws its card
    Then the card has the same sections as before, with "Detail of the work", and the user can accept it
