@spec:spec-proposals.specs-from-the-worktree
Feature: A change of specs of many files is proposed from the task's worktree
  An agent that changes many spec files names, for each one, the file of its worktree that holds the
  new text, instead of writing every text in the call. Alondra reads those files once, when the call
  arrives, and keeps their text: that text is what Probata reads, what the user approves and what is
  delivered, whatever happens to the worktree later. It reads only regular files inside the task's
  own worktree, and a file it cannot read refuses the whole call.

  Text sent in the call still works, and one call may mix both. A path sent alone still removes the
  file. A diagram is read like any other text, and a mockup is still read as an image.

  Background:
    Given a task in a Probata project whose worktree has "draft/billing.feature", a feature file Probata reads

  @id:read-from-the-worktree @bazel
  Scenario Outline: A text named by its source is read from the worktree
    When its agent calls "<tool>" with the path "specs/billing/billing.feature" and the source "draft/billing.feature"
    Then the call is accepted and the task holds for "specs/billing/billing.feature" the exact text of "draft/billing.feature"
    And "specs/billing/billing.feature" is still absent from the worktree

    Examples:
      | tool              |
      | propose_specs     |
      | propose_amendment |

  @id:same-path @bazel
  Scenario: The source may be the spec file itself
    Given the worktree holds a new text of "specs/billing/billing.feature" that is not committed
    When its agent proposes the path "specs/billing/billing.feature" with that same path as its source
    Then the task holds the new text, and the text of the commit as the one it had before

  @id:kept-when-proposed @bazel
  Scenario Outline: What the user approves is the text read when it was proposed
    Given an accepted proposal of "specs/billing/billing.feature" with the source "draft/billing.feature"
    When "draft/billing.feature" is <later> and the user approves the plan
    Then the approved text of "specs/billing/billing.feature" is the one read when it was proposed
    And Alondra writes that text in the worktree

    Examples:
      | later              |
      | given another text |
      | deleted            |

  @id:mixed-call @bazel
  Scenario: One call mixes sources, texts, removals and mockups
    When its agent proposes a file with a source, a file with its text, a path alone and a mockup with the source of its image
    Then the task holds the text read, the text sent, the removal and the copy of the image

  @bazel
  Scenario: A diagram named by its source is read as text
    Given the worktree holds the diagram "draft/refund-flow.mmd"
    When its agent proposes the path "specs/billing/refund-flow.mmd" with the source "draft/refund-flow.mmd"
    Then the call is accepted and the task holds for "specs/billing/refund-flow.mmd" the exact text of that diagram

  @id:unreadable-source @bazel
  Scenario Outline: A source Alondra cannot take refuses the whole call
    When its agent proposes 3 files and the source of the second is <source>
    Then the call is refused with "invalid_input" naming "files[1].source", and the message names that source
    And the task holds no proposal, and no file is taken as removed

    Examples:
      | source                                                 |
      | a path with no file                                    |
      | a folder                                               |
      | "../other/billing.feature"                             |
      | "/etc/hosts"                                           |
      | a symbolic link to a file inside the worktree          |
      | a symbolic link to a file outside the worktree         |
      | a file inside a folder that is a symbolic link         |
      | a text file of 262145 bytes                            |
      | a file for a ".feature" path whose bytes are not UTF-8 |

  @id:text-and-source @bazel
  Scenario: A file with both a text and a source is refused
    When its agent proposes a file with a text and a source
    Then the call is refused with "invalid_input" naming "files[0].source"

  @id:how-many @bazel
  Scenario Outline: A change holds up to 256 files and 2 MB of text
    When its agent proposes <files> files whose texts add up to <bytes> bytes
    Then the call is <answer>

    Examples:
      | files | bytes   | answer                                      |
      | 256   | 2097152 | accepted                                    |
      | 257   | 1000    | refused with "invalid_input" naming "files" |
      | 256   | 2097153 | refused with "invalid_input" naming "files" |

  @id:tools-say-it @bazel
  Scenario Outline: The tools say the limit the domain keeps
    When a node lists its tools
    Then "files" of "<tool>" takes at most 256 files, and its "source" says that it is a file of the worktree for a text as for a mockup

    Examples:
      | tool              |
      | propose_specs     |
      | propose_amendment |
      | spec_view         |

  @id:guide-says-it @agent
  Scenario: The guide tells the author when to send sources
    Criteria: the skill "spec-design" says to write a draft of many files in the scratch folder of the worktree and to send each one with its "source"
    Criteria: it says that the text is read once, when it is proposed, and that a path without text or source removes the file
    Given the skill "spec-design"
    When an author reads how to send its specs
    Then it learns how to send a change of many files without writing their texts in the call
