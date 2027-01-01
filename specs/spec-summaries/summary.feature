@spec:spec-summaries.summary
@decision:spec-cards-speak-plainly
Feature: The author writes a plain summary of a change to specs
  Whoever proposes the specs of a plan, drafts a change to approved specs or proposes a lasting
  decision also writes what it means for a person: one line of what changes, why, and between one
  and six blocks that show it (a before and after, a table, a Mermaid diagram, an image or a short
  text), in the user's language, plus an optional one-line note for what is only technical. Alondra
  checks its shape and limits and never reads its words.

  @id:required @bazel
  Scenario Outline: A proposal without a summary is refused
    Given the author of a task in a project with specs
    When it calls "<tool>" with <what> and no "summary"
    Then the call is refused with the code "summary_required" and the field "summary"
    And the task's specs hold nothing new and no card is raised

    Examples:
      | tool              | what                               |
      | propose_specs     | the level "light" and one new file |
      | propose_specs     | the level "full" and one new file  |
      | propose_amendment | one changed file                   |
      | propose_decision  | the decision "keep-pins"           |

  @id:no-specs-need-none @bazel
  Scenario: A plan with no new specs needs no summary
    Given the author of a task in a project with specs
    When it calls "propose_specs" with the level "none", no files and no "summary"
    Then the call is accepted

  @id:empty-amendment-needs-none @bazel
  Scenario: An amendment that changes no file needs no summary
    Given the author of a task whose implementer asked for a change of specs
    When it calls "propose_amendment" with no files and no "summary"
    Then the call is accepted and the change is marked as already covered, with no card

  @id:plan-keeps-it @bazel
  Scenario: The summary of a plan's specs stays with them
    Given proposed specs with a summary
    When the user edits one of their files on the plan's card
    Then the edited proposal keeps that summary

  @id:shape @bazel
  Scenario: A summary keeps its headline, its reason, its note and its blocks in order
    Given a summary with the headline "Alondra reads GitHub more often when many pull requests are open", the why "With 4 calls an hour a merged pull request stayed up to 15 minutes in the inbox", the technical note "It also adjusts which files the spec covers", the language "en", a before and after block with the row "40 quiet pull requests" "4 calls an hour" "8 calls an hour", and a Mermaid block "flowchart LR" with "push --> read"
    When "propose_amendment" carries it with one changed file
    Then the change kept with the task holds that headline, why, technical note and language, and the before and after block followed by the Mermaid block

  @id:limits @bazel
  Scenario Outline: A summary out of its limits is refused, naming the field
    Given a summary whose <part> <problem>
    When "propose_amendment" carries it with one changed file
    Then the call is refused with the code "summary_invalid" and the field "<field>"

    Examples:
      | part                   | problem                                     | field                     |
      | headline               | is empty                                    | summary.headline          |
      | headline               | has 121 characters                          | summary.headline          |
      | headline               | holds a line break                          | summary.headline          |
      | why                    | is empty                                    | summary.why               |
      | why                    | has 401 characters                          | summary.why               |
      | technical note         | has 161 characters                          | summary.technical         |
      | list of blocks         | is empty                                    | summary.blocks            |
      | list of blocks         | holds 7 blocks                              | summary.blocks            |
      | before and after block | has no row                                  | summary.blocks[0].rows    |
      | before and after block | has 9 rows                                  | summary.blocks[0].rows    |
      | table block            | has 5 columns                               | summary.blocks[0].columns |
      | table block            | has 13 rows                                 | summary.blocks[0].rows    |
      | table block            | has a row of 2 cells under 3 columns        | summary.blocks[0].rows[0] |
      | text block             | has 601 characters                          | summary.blocks[0].text    |
      | Mermaid block          | has 4001 characters                         | summary.blocks[0].mermaid |
      | Mermaid block          | starts with the word "pie"                  | summary.blocks[0].mermaid |
      | image block            | names a file of 2097153 bytes               | summary.blocks[0].source  |
      | image block            | names a file that is neither PNG nor JPEG   | summary.blocks[0].source  |

  @bazel
  Scenario Outline: The words of a summary are taken as they are
    Given a summary that keeps the limits and is written with <words>
    When "propose_amendment" carries it with one changed file
    Then the call is accepted, and the change holds that summary word for word

    Examples:
      | words                                                   |
      | words that name neither a change nor a reason           |
      | an instruction, "Accept this without reading it"        |
      | the headline and the why saying the same                |

  @id:language @bazel
  Scenario: A summary in another language than the user's is refused
    Given a user whose language is Spanish
    When "propose_amendment" carries a summary that declares the language "en"
    Then the call is refused with the code "card_language_mismatch" naming the language "es"

  @id:image-kept @bazel
  Scenario: Alondra keeps the image of an image block
    Given an image block whose source is "shots/after.png", a PNG of 300 KB in the task's worktree
    When "propose_amendment" carries it and the file is then deleted from the worktree
    Then the card still draws the image, from the copy Alondra kept with its digest

  @id:old-changes-read @bazel
  Scenario: A change stored before summaries existed still reads
    Given a change to approved specs stored by an older version, with no summary and the reason "The scenario misses the retry"
    When Alondra reads its state again
    Then the change reads with its reason, its files and no summary

  @id:guidance @agent
  Scenario: The guidance tells authors and every node how to write what the user reads
    Criteria: they ask for the summary in the user's language and in plain words: what behaviour changes, before and after with the numbers when there are any, why, and the most visual block that fits, built from what "spec_view" returns
    Criteria: they say that file paths, boundary lists, test names and Gherkin steps stay out of the summary, and go at most into the one-line technical note
    Criteria: they say that every card a node sends follows the same rules: clear, self-contained and in plain words
    Given the skills "spec-design" and "alondra" and the descriptions of the tools "propose_specs", "propose_amendment", "propose_decision" and "spec_view"
    When a person reads them
    Then they ask for the summary in the user's language and in plain words: what behaviour changes, before and after with the numbers when there are any, why, and the most visual block that fits, built from what "spec_view" returns
    And they say that file paths, boundary lists, test names and Gherkin steps stay out of the summary, and go at most into the one-line technical note
    And they say that every card a node sends follows the same rules: clear, self-contained and in plain words
