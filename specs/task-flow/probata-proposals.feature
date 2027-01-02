@spec:spec-proposals.probata-proposals
@decision:spec-cli/probata-is-the-spec-engine @bazel
Feature: Specs of a Probata project are proposed and approved with the plan
  The specs of a Probata project change only with the user's approval, as in any project with specs.
  Alondra reads a proposal with Probata over the task's commit: the ".feature" files, "probata.toml",
  the ".toml" beside a feature and the decisions in "adr". Its specs show each new file whole and each
  changed one by its changed lines, and the user asks for changes instead of editing it there.

  A project may stop keeping specs in a folder, as when it moves its decisions to "adr", while a task
  still holds an approved file there. That task may retire the file: propose it without text, which
  removes it once the user approves. Any other change outside the folders of specs stays refused.

  Settings the user approved that keep no folder of decisions any more already say that its files
  are no longer decisions: a delivery that holds those settings may delete them with no further
  approval. Without that approval, or to change their text, the folder stays guarded.

  A lasting decision is a file of the "adr" folder of its component, beside its specs. The decision it
  replaces keeps its text: the new one names it, and Probata reads from that which one is in force.

  A task may propose another change after its first pull request merged. What the user approved
  before and "main" already has is read as "main" has it now, with whatever others added since. What
  is approved and not merged yet is read as that change over the file the commit has, never as the
  whole file it was when the user approved it.

  Background:
    Given a task in a Probata project whose commit has "specs/probata.toml" with the runner "unit"

  @id:a-proposal-probata-reads
  Scenario Outline: A proposal Probata reads is kept for the user
    When its agent calls "<tool>" with "specs/billing/billing.feature", whose scenario "Refund what is left" is tagged "@unit" and has no "@id"
    Then the call is accepted and the task holds that file exactly

    Examples:
      | tool              |
      | propose_specs     |
      | propose_amendment |

  @id:a-proposal-with-errors
  Scenario: A proposal with errors is refused with every one of them
    When its agent proposes "specs/billing/billing.feature" with a scenario that has a "When" and no "Then", and another with a data table under its "Then"
    Then it is refused naming "specs/billing/billing.feature" and the line Probata reports for each of the two errors
    And the task holds no proposal

  @id:read-over-the-commit
  Scenario: A proposal is read together with what the commit has
    Given the commit also has "specs/shipping/shipping.feature"
    When its agent proposes "specs/shipping/shipping.toml" with "depends = ['billing']" together with "specs/billing/billing.feature"
    Then the call is accepted
    And the same "specs/shipping/shipping.toml" alone is refused naming "billing", which is not a component

  @id:approved-and-merged-is-read-from-main
  Scenario Outline: An approved file already merged is read as "main" has it now
    Given the user approved "specs/probata.toml" with the runner "screen" and the task's pull request with it merged
    And "main" then <later change> and the task's commit is up to date with it
    When its agent proposes only "specs/billing/billing.feature"
    Then Probata reads "specs/probata.toml" exactly as the commit has it
    And the call is accepted

    Examples:
      | later change                                         |
      | added the runner "speed" right after "screen"        |
      | replaced the runner "screen" with the runner "speed" |

  @id:approved-and-not-merged-is-still-applied
  Scenario: An approved file not merged yet is applied over what "main" added
    Given the user approved "specs/probata.toml" with the runner "screen", which no commit has yet
    And the task's commit has the runner "speed", which "main" added to the start of that file since
    When its agent proposes only "specs/billing/billing.feature"
    Then Probata reads "specs/probata.toml" with the runners "unit", "screen" and "speed"
    And the call is accepted

  @id:the-card-shows-the-text
  Scenario: The specs of the plan show what each file changes
    Given an accepted proposal of "specs/billing/billing.feature", which is new, and "specs/probata.toml", which adds one runner
    When the user opens the specs from the card of the plan
    Then they show the whole text of the new file, and of "specs/probata.toml" the lines it adds with up to three lines around them
    And the card offers to approve the plan and to request changes, and no button to edit a spec

  @id:approved-files-are-delivered-as-approved
  Scenario: The approved files are the ones delivered
    Given the user approved the plan with "specs/billing/billing.feature"
    When Alondra writes the file in the worktree and the agent delivers it with one more scenario
    Then the delivery is refused with "specs_differ" naming "specs/billing/billing.feature"

  @id:an-approved-file-outside-the-folders-is-retired
  Scenario: An approved file the project no longer keeps as a spec is retired
    Given the task's approved specs hold "docs/decisions/keep-refunds.md", a folder its settings no longer name
    And its agent called "propose_amendment" with that file and no text, which put the change on a card for the user
    When the user approves that change
    Then the approved specs remove "docs/decisions/keep-refunds.md"
    And a delivery without that file is accepted

  @id:a-refused-retirement-changes-nothing
  Scenario: The user keeps the approved file
    Given the task's approved specs hold "docs/decisions/keep-refunds.md", a folder its settings no longer name
    And its agent called "propose_amendment" with that file and no text, which put the change on a card for the user
    When the user rejects that change
    Then the approved specs still hold the text of "docs/decisions/keep-refunds.md"
    And a delivery without that file is refused with "specs_differ" naming it

  @id:outside-the-folders-only-an-approved-file-is-retired
  Scenario: A file the task never approved outside the folders of specs is refused
    Given the task's approved specs hold "docs/decisions/keep-refunds.md", a folder its settings no longer name
    When its agent calls "propose_amendment" with "docs/decisions/other.md" and no text
    Then the call is refused with "specs_unreadable" naming "docs/decisions/other.md"
    And no card is created

  @id:outside-the-folders-an-approved-file-takes-no-text
  Scenario: An approved file outside the folders of specs takes no new text
    Given the task's approved specs hold "docs/decisions/keep-refunds.md", a folder its settings no longer name
    When its agent calls "propose_amendment" with that file and a new text
    Then the call is refused with "specs_unreadable" naming "docs/decisions/keep-refunds.md"
    And the refusal says that the file can only be retired, by sending it without text

  @id:a-decision-is-an-adr
  Scenario: An accepted decision is written as a decision record of its component
    Given the commit has "specs/billing/billing.feature"
    When its agent calls "propose_decision" with the id "billing/refund-what-is-left" and the user accepts it
    Then Alondra writes "specs/billing/adr/refund-what-is-left.md" with its title, its component "billing" and its four sections, and Probata reads it without errors
    And a rejected one writes no file

  @id:a-decision-names-its-component
  Scenario Outline: A decision that cannot be a record of the project is refused
    Given the commit has "specs/billing/billing.feature"
    When its agent calls "propose_decision" with <decision>
    Then the call is refused with "invalid_input" naming the field "<field>", and no card is sent

    Examples:
      | decision                                                                              | field               |
      | the id "refund-what-is-left", without a component                                     | decision.id         |
      | the id "parking/refund-what-is-left", whose component does not exist                  | decision.id         |
      | the id "billing/refund-everything", when the commit already has that decision         | decision.id         |
      | two decisions in "supersedes"                                                         | decision.supersedes |

  @id:a-superseded-decision-keeps-its-text
  Scenario: A decision that replaces another leaves the old one as it was
    Given the commit has "specs/billing/adr/refund-everything.md"
    When a decision that supersedes "billing/refund-everything" is accepted
    Then the new file names "refund-everything" as the one it supersedes, and the bytes of the old file are the same

  Scenario: Approved settings that retire the folder of decisions let its files be deleted
    Given "main" keeps its decisions in "docs/decisions", which holds "docs/decisions/keep-refunds.md"
    And the user approved the plan with an "alondra.toml" that keeps no folder of decisions
    When the agent delivers a commit with that "alondra.toml" and without "docs/decisions/keep-refunds.md"
    Then the delivery is accepted

  Scenario Outline: A decision is not deleted or changed without an approval that covers it
    Given "main" keeps its decisions in "docs/decisions", which holds "docs/decisions/keep-refunds.md"
    And the user approved <approved>
    When the agent delivers a commit that <commit>
    Then the delivery is refused with "specs_differ" naming "docs/decisions/keep-refunds.md"

    Examples:
      | approved                                                           | commit                                                                                                  |
      | no change of "alondra.toml"                                        | holds an "alondra.toml" with no folder of decisions and deletes "docs/decisions/keep-refunds.md"        |
      | the plan with an "alondra.toml" that keeps no folder of decisions  | holds the "alondra.toml" of "main" and deletes "docs/decisions/keep-refunds.md"                         |
      | the plan with an "alondra.toml" that keeps no folder of decisions  | holds that "alondra.toml" and changes the text of "docs/decisions/keep-refunds.md"                      |
