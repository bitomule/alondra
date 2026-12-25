@spec:branch-update.derived-files
@decision:derived-files-take-the-base-version
@decision:branch-update-joins-the-ledger
Feature: A branch whose only conflicts are derived files is brought up to date with its base
  Some files are records a tool derives from the rest of the repository, such as the spec
  ledger: each entry holds the fingerprints of what it checked, so an entry that no longer holds
  is found again by reading it. When a task's branch and its base both change such a file,
  Alondra resolves it instead of asking anyone to. In a project whose "alondra.toml" has
  "format = 2", a ledger entry both sides changed becomes the join of the two versions, the
  task's newest fingerprint first, so neither side loses what it validated; an entry the engine
  cannot read on either side takes the base's version. In a project of "format = 1" an entry
  holds one fingerprint and cannot be joined, so a ledger entry in conflict takes the base's
  version, as before. Every other derived file takes the base's version. A derived file that the
  task's own commits deleted stays deleted, one the base deleted ends deleted, and validation
  lists again only the entries that no longer hold. Derived files are the project's spec ledger
  and every path that the base's ".gitattributes" marks with the attribute "alondra-derived".
  The base's declaration counts, never the task branch's own. Any conflict in another file leaves
  the branch, its remote and its worktree exactly as they were.

  Background:
    Given a repository whose remote branch "main" and task branch "task" both changed since they forked
    And the task's worktree is clean and at the head the remote holds for "task"

  @id:merge-joins-the-ledger @unit
  Scenario: With the merge setting the branch gets one merge commit holding the joined ledger entry
    Given the setting to update a branch with its base is "merge"
    And the repository's "alondra.toml" has "format = 2"
    And at the fork "specs/ledger/billing/suites/unit.toml" holds inputs = ["sha256:<F>"]
    And "main" recorded it as inputs = ["sha256:<M>", "sha256:<F>"] and "task" as inputs = ["sha256:<T>", "sha256:<F>"]
    And "task" changed "crates/billing/src/lib.rs", which "main" did not change
    When Alondra brings "task" up to date with "main"
    Then the remote "task" is at a new commit whose parents are the old head of "task" and the head of "main"
    And in that commit "specs/ledger/billing/suites/unit.toml" holds inputs = ["sha256:<T>", "sha256:<M>", "sha256:<F>"] and a line break
    And in that commit "crates/billing/src/lib.rs" holds the text it had on "task"
    And the task's worktree is clean and at that commit

  @id:format-1-takes-the-base-version @unit
  Scenario: In a project of format 1 a ledger entry both sides changed takes the base's version
    Given the setting to update a branch with its base is "merge"
    And the repository's "alondra.toml" has "format = 1"
    And at the fork "specs/ledger/billing/suites/unit.toml" holds inputs = "sha256:<F>"
    And "main" recorded it as inputs = "sha256:<M>" and "task" as inputs = "sha256:<T>"
    And "task" changed "crates/billing/src/lib.rs", which "main" did not change
    When Alondra brings "task" up to date with "main"
    Then the remote "task" is at a new commit whose parents are the old head of "task" and the head of "main"
    And in that commit "specs/ledger/billing/suites/unit.toml" holds the text it has on "main"
    And in that commit "crates/billing/src/lib.rs" holds the text it had on "task"
    And the task's worktree is clean and at that commit

  @id:merge-takes-the-base-version @unit
  Scenario: With the merge setting a derived file outside the ledger takes the base's version
    Given the setting to update a branch with its base is "merge"
    And the ".gitattributes" of "main" holds the line ".checks/records/** alondra-derived"
    And "main" and "task" each changed ".checks/records/build" in a different way
    And "task" changed "crates/billing/src/lib.rs", which "main" did not change
    When Alondra brings "task" up to date with "main"
    Then the remote "task" is at a new commit whose parents are the old head of "task" and the head of "main"
    And in that commit ".checks/records/build" holds the text it has on "main"
    And in that commit "crates/billing/src/lib.rs" holds the text it had on "task"
    And the task's worktree is clean and at that commit

  @id:rebase-replays-the-task-commits @unit
  Scenario: With the rebase setting the task's commits are replayed on the base with the joined ledger entries
    Given the setting to update a branch with its base is "rebase"
    And the repository's "alondra.toml" has "format = 2"
    And "task" has the commit "Refund part of an order", which changed "crates/billing/src/lib.rs" and recorded "specs/ledger/billing/suites/unit.toml" as inputs = ["sha256:<T>", "sha256:<F>"]
    And after it the commit "Record the refund validation", which changed only "specs/ledger/billing/scenarios/billing.partial/part.toml"
    And "main" recorded "specs/ledger/billing/suites/unit.toml" as inputs = ["sha256:<M>", "sha256:<F>"] and changed the scenario entry in a different way
    When Alondra brings "task" up to date with "main"
    Then the remote "task" is at the head of "main" followed by the commits "Refund part of an order" and "Record the refund validation", each with its original author
    And in the new head "specs/ledger/billing/suites/unit.toml" holds inputs = ["sha256:<T>", "sha256:<M>", "sha256:<F>"] and a line break
    And in the new head the scenario entry holds the records of both versions, each once
    And in the new head "crates/billing/src/lib.rs" holds the text it had on "task"
    And the task's worktree is clean and at the new head

  @id:entries-git-merged-are-joined @unit
  Scenario: A ledger entry git could merge line by line is still joined by the engine
    Given the setting to update a branch with its base is "merge"
    And the repository's "alondra.toml" has "format = 2"
    And at the fork "specs/ledger/billing/scenarios/billing.partial/part.toml" holds no record
    And "main" added an "[ [adequate] ]" record at "sha256:<A>" met to it and "task" added a "[ [judged] ]" record at "sha256:<J>" met with its evidence
    When Alondra brings "task" up to date with "main"
    Then in the new head of "task" the entry holds the "[ [adequate] ]" record "sha256:<A>" and the "[ [judged] ]" record "sha256:<J>" with its evidence, each once
    And the entry holds the bytes the engine writes for that join

  @id:additions-on-both-sides-join @unit
  Scenario: A ledger entry added on both sides is joined
    Given the setting to update a branch with its base is "merge"
    And the repository's "alondra.toml" has "format = 2"
    And "main" added "specs/ledger/reference/billing.toml" holding a record at "sha256:<M>" and "task" added it holding a record at "sha256:<T>"
    When Alondra brings "task" up to date with "main"
    Then in the new head of "task" "specs/ledger/reference/billing.toml" holds the records "sha256:<T>" then "sha256:<M>"

  @id:unreadable-entry-takes-the-base-version @unit
  Scenario: A ledger entry the engine cannot read on one side takes the base's version
    Given the setting to update a branch with its base is "merge"
    And "main" recorded "specs/ledger/billing/suites/unit.toml" as inputs = ["sha256:<M>"]
    And "task" changed that entry into text that is not valid TOML
    When Alondra brings "task" up to date with "main"
    Then the remote "task" is at a new commit whose parents are the old head of "task" and the head of "main"
    And in that commit "specs/ledger/billing/suites/unit.toml" holds the text it has on "main"

  @id:rebase-after-merged-base-takes-a-merge-commit @unit
  Scenario: With the rebase setting a branch that already merged its base is brought up to date with a merge commit
    Given the setting to update a branch with its base is "rebase"
    And the repository's "alondra.toml" has "format = 2"
    And at the fork "specs/ledger/billing/suites/unit.toml" holds inputs = ["sha256:<F>"]
    And "task" changed "crates/billing/src/lib.rs" and then merged an earlier "main" that changed the same lines, settling that conflict by hand in the merge commit
    And after it "task" has a commit that recorded "specs/ledger/billing/suites/unit.toml" as inputs = ["sha256:<T>", "sha256:<F>"]
    And "main" moved on and recorded "specs/ledger/billing/suites/unit.toml" as inputs = ["sha256:<M>", "sha256:<F>"]
    When Alondra brings "task" up to date with "main"
    Then the remote "task" is at a new commit that has the head of "main" as an ancestor
    And in that commit "specs/ledger/billing/suites/unit.toml" holds inputs = ["sha256:<T>", "sha256:<M>", "sha256:<F>"] and a line break
    And in that commit "crates/billing/src/lib.rs" holds the text settled by hand in the merge commit

  @id:deletions-and-additions-end-as-the-base @unit
  Scenario: A ledger entry deleted by the base, or a derived file outside the ledger added on both sides, ends as the base has it
    Given the setting to update a branch with its base is "merge"
    And the ".gitattributes" of "main" holds the line ".checks/records/** alondra-derived"
    And "main" deleted "specs/ledger/billing/scenarios/billing.partial/part.toml", which "task" changed
    And "main" and "task" both added ".checks/records/lint" with different text
    When Alondra brings "task" up to date with "main"
    Then the new head of "task" has no file "specs/ledger/billing/scenarios/billing.partial/part.toml"
    And in the new head ".checks/records/lint" holds the text it has on "main"

  @id:task-deletions-stay-deleted @unit
  Scenario: With the merge setting a ledger entry the task's own commits deleted stays deleted
    Given the setting to update a branch with its base is "merge"
    And the repository's "alondra.toml" has "format = 2"
    And "task" has a commit that deleted "specs/ledger/billing/suites/unit.toml"
    And "main" changed "specs/ledger/billing/suites/unit.toml" after the fork
    And at the fork "specs/ledger/billing/scenarios/billing.partial/part.toml" holds an "[ [adequate] ]" record at "sha256:<F>" met
    And "main" added an "[ [adequate] ]" record at "sha256:<M>" met to it and "task" one at "sha256:<T>" met
    When Alondra brings "task" up to date with "main"
    Then the new head of "task" has no file "specs/ledger/billing/suites/unit.toml"
    And in the new head the scenario entry holds the "[ [adequate] ]" records "sha256:<T>", "sha256:<M>" and "sha256:<F>", in that order

  @id:task-deletions-stay-deleted-on-rebase @unit
  Scenario: With the rebase setting a ledger entry a replayed commit deleted stays deleted
    Given the setting to update a branch with its base is "rebase"
    And "task" has a commit that deleted "specs/ledger/billing/suites/unit.toml"
    And "main" changed "specs/ledger/billing/suites/unit.toml" after the fork
    When Alondra brings "task" up to date with "main"
    Then the new head of "task" has no file "specs/ledger/billing/suites/unit.toml"

  @id:declared-in-gitattributes @unit
  Scenario: A path the base marks as derived in its .gitattributes is taken from the base too
    Given the ".gitattributes" of "main" holds the line ".checks/records/** alondra-derived"
    And "main" and "task" each changed ".checks/records/build" in a different way
    When Alondra brings "task" up to date with "main"
    Then in the new head of "task" ".checks/records/build" holds the text it has on "main"

  @id:branch-cannot-declare-itself @unit
  Scenario: A declaration made only on the task branch does not count
    Given the ".gitattributes" of "task" holds the line "crates/** alondra-derived" and that of "main" does not
    And "main" and "task" each changed "crates/billing/src/lib.rs" in a different way
    When Alondra tries to bring "task" up to date with "main"
    Then the files reported as conflicting are exactly "crates/billing/src/lib.rs"
    And the remote "task", the local branch and the worktree stay at the old head of "task"

  @id:real-conflict-changes-nothing @unit
  Scenario: A conflict outside derived files leaves the branch as it was
    Given "main" and "task" each changed "specs/ledger/billing/suites/unit.toml" in a different way
    And "main" and "task" each changed "crates/billing/src/lib.rs" in a different way
    When Alondra tries to bring "task" up to date with "main"
    Then the files reported as conflicting are exactly "crates/billing/src/lib.rs"
    And the remote "task", the local branch and the worktree stay at the old head of "task"
    And the worktree holds no file that git reports as unmerged

  @id:dirty-worktree-changes-nothing @unit
  Scenario: A worktree with uncommitted changes is left alone
    Given "main" and "task" each changed "specs/ledger/billing/suites/unit.toml" in a different way
    And the task's worktree has an uncommitted change to "README.md"
    When Alondra tries to bring "task" up to date with "main"
    Then the reason given is "the worktree has uncommitted changes"
    And the remote "task" stays at its old head and "README.md" keeps the uncommitted change

  @id:worktree-elsewhere-changes-nothing @unit
  Scenario: A worktree at another commit than the pull request's head is left alone
    Given "main" and "task" each changed "specs/ledger/billing/suites/unit.toml" in a different way
    And the task's worktree holds a commit the remote "task" does not have
    When Alondra tries to bring "task" up to date with "main"
    Then the reason given is "the worktree is not at the pull request's head"
    And the remote "task" and the worktree stay where they were

  @id:moved-branch-is-never-overwritten @unit
  Scenario: A remote branch that moved meanwhile is never overwritten
    Given "main" and "task" each changed "specs/ledger/billing/suites/unit.toml" in a different way
    And Alondra built the update of "task"
    And another commit was pushed to the remote "task" before Alondra pushed the update
    When Alondra pushes the update
    Then the reason given is "the branch moved on the remote"
    And the remote "task" keeps the commit pushed meanwhile
    And the task's worktree stays at the old head of "task"
