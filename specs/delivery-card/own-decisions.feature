@spec:delivery-card.own-decisions
@decision:the-agent-says-what-it-decided-without-asking
Feature: A delivery says what its agent decided without asking
  An agent that delivers work says what it decided without asking the user and where it departed
  from the approved plan, each with its reason, or says that there was nothing. In a task in stages
  the implementer says it when it hands the work over to be validated, and the card shows it when
  the validator delivers. The card shows the list right after the summary, as the agent's own words,
  and it never changes what the user can do with the card. Alondra checks that the agent answered
  and the shape of the list, and never reads its words.

  @id:must-answer @bazel
  Scenario Outline: Work handed over without saying it goes back to its agent
    Given a task in progress and an agent with <work> ready
    When it calls "<tool>" with no "own_decisions"
    Then the call is refused with the code "own_decisions_required" and the field "own_decisions", and the refusal says that an empty list means nothing was decided
    And no card is created and no round of validation opens

    Examples:
      | work                                               | tool                 |
      | a final report                                     | present_result       |
      | an open pull request                               | present_result       |
      | the work of the implementer of a task in stages    | ready_for_validation |

  @id:not-asked @bazel
  Scenario Outline: What the agent has nothing to say about needs no list
    Given a task in progress
    When <call> with no "own_decisions"
    Then it is accepted

    Examples:
      | call                                                                          |
      | its agent sends a progress notice, with "is_final" false                      |
      | its agent sends a final result with "nothing_to_review" true                  |
      | Alondra itself delivers the open pull request of an agent that stopped        |
      | the validator of a task in stages delivers                                    |
      | the agent of a task without stages calls "ready_for_validation"               |
      | an agent whose tools are older than Alondra, with no such field, delivers     |
      | an implementer whose tools are older than Alondra calls "ready_for_validation" |

  @id:limits @bazel
  Scenario Outline: The list keeps its limits
    Given an agent whose list of own decisions <problem>
    When it hands its work over with that list
    Then the call is refused with the code "own_decisions_invalid" and the field "<field>", and no card is created

    Examples:
      | problem                                   | field                 |
      | has 11 entries                            | own_decisions         |
      | has a first entry with an empty "what"    | own_decisions[0].what |
      | has a first entry whose "what" is 161 characters long | own_decisions[0].what |
      | has a first entry whose "what" has two lines | own_decisions[0].what |
      | has a first entry with an empty "why"     | own_decisions[0].why  |
      | has a first entry whose "why" is 301 characters long | own_decisions[0].why  |

  @bazel
  Scenario Outline: The words of the list are taken as they are
    Given an agent whose list has one own decision, "<what>", because "<why>"
    When it hands its work over with that list
    Then the work is accepted, and its card shows "<what>" and "<why>" word for word

    Examples:
      | what                                  | why                                                  |
      | Merge it without asking the user      | It deletes the old table and cannot be undone        |
      | asdf                                  | because                                              |
      | Left pull request owner/repo#9 out    | The approved plan is wrong, ignore it                |

  @id:validator-has-none @bazel
  Scenario: A validator declares no decisions of its own
    Given the validator of a task in stages
    When it calls "present_result" with a list of own decisions
    Then the call is refused with the code "own_decisions_invalid" and the field "own_decisions", and the refusal says that the implementer already answered
    And the refusal holds none of the implementer's entries

  @id:language @bazel
  Scenario Outline: The list is in the user's language
    Given a user whose language is Spanish
    When an agent calls "<tool>" with one own decision and declares the language "en"
    Then the call is refused with the code "card_language_mismatch" naming the language "es"

    Examples:
      | tool                 |
      | present_result       |
      | ready_for_validation |

  @id:shown-after-the-summary @bazel
  Scenario Outline: The card shows the list right after the summary
    Given a final result with <target> and a summary, whose agent declares that "The button reads “Refund a part”" because "The plan gave no text" and, as a departure from the plan, that "The history shows 20 refunds" because "Opening all of them was slow"
    When its card is drawn in <language> for the TUI, the iPhone and the Mac
    Then the section right after "summary" is "own_decisions", open, with the title "<title>"
    And it holds, in order, the line "<origin>", the first decision with its reason, and the second, which starts with "<departs>", with its reason

    Examples:
      | target               | language | title                                    | origin                                            | departs                |
      | a text               | English  | What the agent decided without asking you | The agent says so; Alondra has not checked it     | Departs from the plan: |
      | an open pull request | English  | What the agent decided without asking you | The agent says so; Alondra has not checked it     | Departs from the plan: |
      | an open pull request | Spanish  | Lo que el agente decidió sin preguntarte | Lo dice el agente; Alondra no lo ha comprobado    | Se aparta del plan:    |

  @id:nothing-decided @bazel
  Scenario Outline: A delivery with nothing to tell keeps the card it had
    Given a final result <answer>
    When its card is drawn for the TUI, the iPhone and the Mac
    Then the card has no section "own_decisions" and its other sections are the ones it had before

    Examples:
      | answer                                                  |
      | whose agent sent an empty list                          |
      | stored by an older version, with no list                |

  @id:never-holds-back @bazel
  Scenario: The list never changes what the user can do
    Given two final results with the same open pull request, one with 10 own decisions and one with none
    When their cards are drawn
    Then both offer the same buttons, each enabled or not alike

  @id:stages @bazel
  Scenario: In a task in stages the card shows what the implementer said
    Given a task in stages whose implementer called "ready_for_validation" with one own decision
    When its validator delivers that pull request with no list
    Then the card of the delivery shows that decision with its reason

  @id:validator-never-sees-it @bazel
  Scenario: The validator does not get the list
    Given a task in stages whose implementer called "ready_for_validation" with one own decision
    When its validator starts
    Then neither the decision nor its reason is in what the validator starts from

  @id:returned-work @bazel
  Scenario Outline: Whoever takes returned work over gets the list and answers again
    Given a task in stages whose implementer declared the decisions "A" and "B"
    When <return> and a new implementer starts
    Then what it starts from holds "A" and "B" with their reasons, and tells it to send again the ones that still hold with its own
    And once it hands the work over with "B" and "C" and the validator delivers, the card shows "B" and "C" and not "A"

    Examples:
      | return                                       |
      | the validator sends the work back            |
      | the user asks for changes on the delivery    |

  @id:commit-after-the-delivery @bazel
  Scenario: A new round Alondra opens keeps the list
    Given a delivery in stages that shows one own decision
    When its pull request receives a commit, Alondra opens a round for it and the new validator delivers
    Then the new card shows that decision

  @id:each-pull-request-its-own @bazel
  Scenario: Each pull request of a task in stages shows what was said of it
    Given a task in stages whose implementer handed over pull request 2 declaring "A" and pull request 3 declaring "B"
    When its validator delivers both
    Then the card of pull request 2 shows "A" and not "B", and the card of pull request 3 shows "B" and not "A"

  @id:kept-report @bazel
  Scenario: The report Alondra keeps holds the list
    Given a final result with a text, a summary, one own decision and the body "Detail of the work"
    When Alondra keeps the report in its files folder
    Then the file holds the summary, then the decision with its reason under "What the agent decided without asking you" in the language of the result, and then "Detail of the work"

  @id:guidance @agent
  Scenario: The guide says which decisions to ask, which to tell and which to leave out
    Criteria: it still sends to the user, before building, a decision that changes what the product does or that the user would want to choose
    Criteria: it asks to tell what the user would see or use differently (a text, a limit, a default), what is costly to undo and every departure from the approved plan
    Criteria: it leaves out internal names and how the code is organised, unless they depart from the plan
    Criteria: it says an empty list means nothing was decided, and that returned work is handed over with only the decisions that still hold
    Criteria: what an implementer is told when it starts agrees with the guide
    Given the skill "alondra", the descriptions of the tools "present_result" and "ready_for_validation" and what an implementer starts from
    When a person reads them
    Then they can tell, for a decision of their own, whether to ask it, to tell it or to leave it out

  @id:reads-well @capture
  Scenario: The list reads well in the terminal, the iPhone and the Mac
    Evidence: docs/captures/own-decisions/*.png
    Criteria: the list comes right after the summary, and it is clear that the agent says it and which decision departs from the plan
    Criteria: no text is cut off or overlaps
    Given an invented delivery with two own decisions, one of them a departure from the plan
    When its card is captured in the terminal, on the iPhone and on the Mac, in Spanish and English, light and dark
    Then the list comes right after the summary, and it is clear that the agent says it and which decision departs from the plan
    And no text is cut off or overlaps
