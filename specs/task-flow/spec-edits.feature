@spec:task-flow.spec-edits
@decision:an-edit-of-the-specs-waits-in-alondra-until-it-is-applied @bazel
Feature: Alondra keeps the user's edit of a task's specs until it is applied or discarded
  The user edits the specs of a task that is under way. What they write is one edit per task: the
  whole new text of each file they changed, kept by Alondra apart from the proposed and the approved
  specs until they apply it or discard it. Applying reads it again with Probata, and that reading is
  the one that counts. While the plan waits, the edit changes the proposal. Once the plan is
  approved, it counts as a change of specs the user approved, and the agent of the task gets it to
  adjust the code. While the task goes on an edit is never lost without saying so: while one waits,
  the plan is not approved, and taking a delivery as good asks first. The end of the task is the
  exception: when it is cancelled, or its last pull request is merged on GitHub, the edit goes with
  it and no notice says so.

  An edit is refused when a file it changes is no longer as it was when the user started: nothing is
  applied and the text stays. A change of any other file does not matter.

  Background:
    Given a task of a Probata project whose specs hold "specs/billing/refunds.feature", with the scenario "Refund in full", and "specs/billing/receipts.feature"

  @id:kept
  Scenario Outline: A saved edit is kept with the task
    Given <specs>
    When the user saves an edit in which "Refund in full" says "the customer receives 30 EUR and a receipt"
    Then the task holds one edit with "specs/billing/refunds.feature", its whole new text, who saved it and when
    And it still holds it after the daemon starts again
    And <specs> are byte for byte what they were

    Examples:
      | specs                                             |
      | the proposed specs of a plan that waits           |
      | the approved specs of a task its agent works on   |

  @id:older-state-reads
  Scenario: A state written before edits existed reads with none
    Given that task was stored by a version without edits
    When the daemon starts from it
    Then the task holds no edit and its plan can be approved as before

  @id:only-what-changed
  Scenario: An edit holds only the files that differ
    Given an edit of "specs/billing/refunds.feature" and "specs/billing/receipts.feature"
    When the user saves "specs/billing/receipts.feature" with the text the task's specs already have
    Then the edit holds only "specs/billing/refunds.feature"
    And saving that one too with the text the specs already have leaves the task with no edit

  @id:only-the-user
  Scenario Outline: Only the user edits
    Given an edit that changes "specs/billing/refunds.feature"
    When <who> sends the command to <act> the edit
    Then it is refused with "forbidden" and the edit stays as it was

    Examples:
      | who                   | act     |
      | the agent of the task | save    |
      | the orchestrator      | apply   |
      | the agent of the task | discard |

  @id:two-terminals
  Scenario: Two terminals save the same edit
    Given two terminals that opened the edit at the same version
    When the first saves "specs/billing/refunds.feature" and then the second saves it with another text
    Then the second is refused with "stale_edit" and the message "This edit changed in another terminal"
    And the task holds the text of the first

  @id:discarded
  Scenario: A discarded edit is gone
    Given an edit of two files
    When the user discards it
    Then the task holds no edit, and its proposed and approved specs are byte for byte what they were

  @id:limits
  Scenario Outline: An edit has limits
    Given <held>
    When the user saves <what>
    Then it is refused with <message> and the edit stays as it was

    Examples:
      | held                | what                                                         | message                                            |
      | an edit of 64 files | one more file                                                | "An edit changes at most 64 files"                 |
      | no edit             | "specs/billing/refunds.feature" with a text of 131,073 bytes | "A file edited here holds at most 128 KiB"         |
      | no edit             | "src/billing.rs"                                             | "Only the files Probata reads as specs are edited" |

  @id:applied-to-a-waiting-plan
  Scenario: Applying while the plan waits changes the proposal
    Given a plan that waits for approval and an edit that changes "Refund in full"
    When the user applies the edit
    Then the proposed specs hold the text of the edit, marked as edited by the user, and the task holds no edit
    And the same plan card still waits, and approving it approves those specs

  @id:applied-to-approved-specs
  Scenario Outline: Applying once the plan is approved is a change the user approved
    Given the plan is approved and the task is <moment>, with an edit that changes "Refund in full", renames "Receipt by email" to "Receipt by post" and adds "Refund twice"
    When the user applies the edit
    Then the approved specs hold the text of the edit, kept in the history of the task as a change made and approved by the user, and no card asks to approve it
    And Alondra writes the files in the worktree as it does with any approved change, and <who> is told once, naming the scenario changed, the one renamed with its reference before and now, and the one added, that the user edited the specs and that the code, its tests and their marks must follow

    Examples:
      | moment                                        | who                                  |
      | being built                                   | its agent, when it next rests        |
      | paused                                        | its agent, when the task goes on     |
      | approved with its implementer not started yet | the implementer, in its first packet |

  @id:goes-back
  Scenario Outline: Applying while the work is checked or delivered sends it back to the agent
    Given the plan is approved, an edit that changes "Refund in full", and <moment>
    When the user applies the edit
    Then <withdrawn>, the approved specs hold the edit, and the task is again with the agent that implements it
    And the work is delivered again only once every check the edit left out of date is valid on its new commit

    Examples:
      | moment                                                                             | withdrawn                                         |
      | a validator works on the task                                                      | the validation ends without a verdict             |
      | the question of how to go on after a validation that could not succeed waits       | that question is withdrawn                        |
      | the final delivery waits for the user                                              | the delivery is withdrawn                         |
      | the merge of "example/repo#7" is authorized and waits for its checks               | the delivery and that authorization are withdrawn |
      | "example/repo#7" of the delivery is merged and "example/repo#8" waits for the user | the delivery of "example/repo#8" is withdrawn     |

  @id:not-now
  Scenario Outline: An edit that cannot be applied now is kept
    Given an edit that changes "Refund in full" and a task <state>
    When the user applies the edit
    Then it is refused with <message>
    And the task holds the edit, and its proposed and approved specs are byte for byte what they were

    Examples:
      | state                                                                      | message                                                                    |
      | whose agent proposed a change of its approved specs that waits on its card | "Answer first the change of the specs the agent proposed"                  |
      | whose agent is drafting a change of its approved specs                     | "The agent is preparing a change of these specs: answer it first"          |
      | whose plan was answered with "Request changes" and has no new one yet      | "The agent is changing the plan: apply your edit when the new one arrives" |
      | with the merge of one of its pull requests under way                       | "A pull request of this task is being merged"                              |

  @id:applying-reads-again
  Scenario: Applying reads the edit again and refuses one with errors
    Given an edit in which "Refund in full" has a "When" and no "Then"
    When the user applies it
    Then it is refused naming "specs/billing/refunds.feature" and the line Probata reports
    And the task holds the edit, and its proposed and approved specs are byte for byte what they were

  @id:too-large-to-show
  Scenario Outline: An edit that would leave specs no screen can show is refused
    Given a task <state>, and an edit without errors after which the map of its specs takes more than 700 KB even shortened
    When the user applies the edit
    Then it is refused with "specs_too_large", with the size of the map and the limit of 700 KB
    And the task holds the edit, and its proposed and approved specs are byte for byte what they were

    Examples:
      | state                         |
      | whose plan waits for approval |
      | whose plan was approved       |

  @id:the-same-file-changed
  Scenario Outline: An edit is refused when a file it changes is not the one the user started from
    Given an edit of "specs/billing/refunds.feature" and nothing else
    When <change>, and then the user applies the edit
    Then <result>

    Examples:
      | change                                                                      | result                                                                                 |
      | the agent proposes a new plan with another "specs/billing/refunds.feature"  | it is refused with "stale_specs", naming that file, and the edit keeps the user's text |
      | the user approves a change of the agent to "specs/billing/refunds.feature"  | it is refused with "stale_specs", naming that file, and the edit keeps the user's text |
      | the task's branch gets another "specs/billing/refunds.feature" from "main"  | it is refused with "stale_specs", naming that file, and the edit keeps the user's text |
      | the task's branch gets another "specs/billing/receipts.feature" from "main" | it is applied, and "specs/billing/receipts.feature" stays as "main" has it             |

  @id:applied-once
  Scenario: Applying twice applies once
    Given an edit of a task its agent works on
    When two terminals apply it, and both arrive before either is answered
    Then the first applies it, the second is refused with "This edit was already applied or discarded", and the agent is told once

  @id:crossing-a-delivery
  Scenario Outline: An edit that crosses what the task does leaves one result
    Given an edit of a task whose agent works on it
    When <first> arrives and, right after it, <second>
    Then <result>

    Examples:
      | first                      | second                                  | result                                                                                       |
      | the user applying the edit | the final delivery of the commit before | the delivery is refused, because its spec files are not the approved ones                    |
      | the final delivery         | the user applying the edit              | the edit is applied and the delivery is withdrawn                                            |
      | the user applying the edit | Alondra starting the merge              | the edit is applied and the merge does not start                                             |
      | Alondra starting the merge | the user applying the edit              | the merge goes on, and the edit is refused with "A pull request of this task is being merged" |

  @id:plan-refused-with-an-edit
  Scenario: A plan is not approved while an edit waits
    Given a plan that waits for approval and an edit
    When the plan is approved, whichever client asks
    Then it is refused with "Your edit of the specs is not applied: apply it or discard it first", and the plan still waits
    And once the edit is applied, or discarded, the plan can be approved

  @id:delivery-refused-with-an-edit
  Scenario Outline: Taking a final delivery as good while an edit waits needs the choice to discard it
    Given a final delivery <delivery> that waits for the user, and an edit
    When the user <act> <how>
    Then <result>

    Examples:
      | delivery                               | act                     | how                          | result                                                                                               |
      | without pull requests                  | accepts it              | without saying to discard it | it is refused with "Your edit of the specs is not applied", and the edit and the delivery still wait |
      | with the pull request "example/repo#7" | merges "example/repo#7" | without saying to discard it | it is refused with "Your edit of the specs is not applied", and the edit and the delivery still wait |
      | without pull requests                  | accepts it              | saying to discard it         | the delivery is accepted, and in the same step the task holds no edit                                |
      | with the pull request "example/repo#7" | merges "example/repo#7" | saying to discard it         | the merge of "example/repo#7" is authorized, and in the same step the task holds no edit             |

  @id:auto-merge-waits
  Scenario: Alondra does not merge on its own while an edit waits
    Given a request with automatic merge whose final delivery with "example/repo#7" passed its checks, and an edit
    When Alondra looks at "example/repo#7" to merge it
    Then "example/repo#7" stays open and the edit still waits
    And once the user discards the edit, Alondra merges it without another step of the user

  @id:dropped-when-the-task-ends
  Scenario Outline: A task that ends drops its edit
    Given an edit
    When <end>
    Then the task holds no edit, and saving another is refused with "This task has ended: its specs can only be read"

    Examples:
      | end                                                              |
      | the task is cancelled                                            |
      | its only open pull request is merged on GitHub and the task ends |
