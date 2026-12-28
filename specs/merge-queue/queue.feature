@spec:merge-queue.queue
@decision:alondra-merges-through-its-own-queue
@decision:branch-update/a-pull-request-is-brought-up-to-date-only-to-merge
Feature: Accepted pull requests enter the default branch through Alondra's queue
  Once the user accepts a pull request, Alondra brings it up to date with the default branch
  before merging it, also when it is only behind and nothing conflicts, so the commit that enters
  the default branch is one whose every check holds a valid result. The only exception is a pull
  request it cannot bring up to date: one that targets a branch other than the default one and
  carries nothing that merged into it, or one whose task worktree is missing, dirty or at another
  commit, or whose update or push failed. That one is merged at the head the node pushed when
  nothing conflicts, and goes back to the node when something does. A worktree Alondra released
  while the task waited is not missing: when the pull request conflicts, Alondra makes it again on
  the branch it was on and brings the pull request up to date there; when nothing conflicts it
  stays released and the pull request is merged at the head the node pushed. The head Alondra's own
  update left is read only in the task's own worktree, never in another checkout of the repository:
  when what it lacks is already known from the delivery, nothing is read again, and otherwise a
  released worktree is made again to read it. One stacked on another
  waits for the one below to merge, as "task-flow.stacked-delivery" says, and is then replayed, as
  "branch-update.stacked-pr" says. Two pull requests overlap when a component one of them
  changes is the same as, or depends on, a component the other changes. Pull requests that do not
  overlap are merged without waiting for each other; those that overlap enter one after the other
  in the order the user accepted them, so the one that goes second is brought up to date with the
  first already in. A changed file belongs to the components its marks name, before or after the
  change; a file without marks belongs to the component of its specs folder or to those whose checks
  read it. A file nothing places makes its pull request overlap every other. GitHub is asked to
  merge each pull request only at the exact head Alondra checked. A project whose specs Alondra's
  own engine still reads is merged as before this queue.

  Background:
    Given a project whose "alondra.toml" has "engine = 'probata'" in "[specs]"
    And its default branch is "main"
    And it has the components "billing", "shipping" and "invoices", where "invoices" depends on "billing"

  @id:behind-is-brought-up-to-date-before-merging @unit
  Scenario: An accepted pull request that is only behind is brought up to date before it is merged
    Given task "t1" delivered pull request 7, which changes only files of "billing", and the user accepted it
    And "main" gained a commit that changes only files of "shipping" after the branch of pull request 7 was made
    And every check holds a valid result, shared with "origin", on the updated branch
    When Alondra looks at pull request 7 to merge it
    Then the branch of pull request 7 is at a new head that holds the head of "main"
    And pull request 7 is merged at that new head
    And no test ran, the node got no message and the user got no card

  @id:up-to-date-is-merged-as-is @unit
  Scenario: An accepted pull request that already holds the head of the default branch is merged at its head
    Given task "t1" delivered pull request 7 whose branch holds the head of "main", and the user accepted it
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is merged at the head the node pushed
    And no branch update is recorded for it

  @id:not-updatable-merges-as-pushed @unit
  Scenario Outline: An accepted pull request that cannot be brought up to date and conflicts with nothing is merged as the node pushed it
    Given task "t1" delivered pull request 7 at head "N", and the user accepted it
    And pull request 7 is behind "main" and GitHub reports no conflict between them
    And <obstacle>
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is merged at head "N"
    And its remote branch was at "N" until then and no update of it is left to finish
    And the task's worktree, when there is one, holds the same commit and the same uncommitted changes as before
    And the node got no message and the user got no card

    Examples:
      | obstacle                                                       |
      | the task's worktree has uncommitted changes                    |
      | the task's worktree is checked out at a commit other than "N"  |
      | the task has no worktree of its own                            |
      | Alondra released the task's worktree while the task waited     |
      | "origin" refuses the push of the updated branch                |

  @id:other-branch-merges-as-pushed @unit
  Scenario: An accepted pull request into another branch that conflicts with nothing is merged as the node pushed it
    Given task "t1" delivered pull request 7 at head "N", which targets the branch "release" and carries nothing of a pull request merged into "main", and the user accepted it
    And pull request 7 is behind "release" and GitHub reports no conflict between them
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is merged into "release" at head "N"
    And no branch update is recorded for it
    And the node got no message and the user got no card

  @id:released-worktree-is-made-again-for-a-conflict @unit
  Scenario: An accepted pull request that conflicts only in derived files is merged although its worktree was released
    Given task "t1" delivered pull request 7 at head "N", and Alondra released the task's worktree while the task waited
    And GitHub reports that pull request 7 conflicts with "main", and only derived files conflict
    And every check holds a valid result, shared with "origin", on the updated branch
    When the user accepts pull request 7 and Alondra looks at it to merge it
    Then Alondra makes the worktree again on the branch it was on and brings pull request 7 up to date there
    And pull request 7 is merged at its new head
    And the node got no message and the user got no card

  @id:not-updatable-with-conflict-goes-back @unit
  Scenario Outline: An accepted pull request that cannot be brought up to date and conflicts goes back to the node
    Given task "t1" delivered pull request 7 at head "N", which targets the branch "<base>", and the user accepted it
    And GitHub reports that pull request 7 conflicts with "<base>"
    And <obstacle>
    When Alondra looks at pull request 7 to merge it
    Then the node is told that pull request 7 conflicts with "<base>" and how to update the branch
    And pull request 7 stays open with its remote branch at head "N"
    And no update of its branch is left to finish

    Examples:
      | base    | obstacle                                                                                                |
      | main    | the task's worktree has uncommitted changes                                                             |
      | main    | the task's worktree is checked out at a commit other than "N"                                           |
      | main    | the task has no worktree and Alondra did not release it                                                 |
      | main    | Alondra released the task's worktree while the task waited, and a file that is not derived conflicts too |
      | main    | only derived files conflict and "origin" refuses the push of the updated branch                         |
      | release | pull request 7 carries nothing of a pull request merged into "main"                                     |

  @id:merged-only-at-the-head-it-checked @unit
  Scenario: GitHub is asked to merge only the head Alondra checked
    Given the user accepted pull request 7 and Alondra brought it up to date at head "H"
    And someone pushed another commit to the branch of pull request 7 after that
    When Alondra asks GitHub to merge pull request 7
    Then the merge request names head "H" as the only head it may merge
    And pull request 7 stays open

  @id:disjoint-merge-without-waiting @unit
  Scenario: Pull requests that do not overlap are merged without waiting for each other
    Given the user accepted pull request 7, which changes only "billing", and then pull request 8, which changes only "shipping"
    And a test of "billing" expired when pull request 7 was brought up to date and its run has not ended
    When Alondra looks at the accepted pull requests to merge them
    Then pull request 8 is brought up to date and merged while that test of pull request 7 still runs

  @id:same-component-in-acceptance-order @unit
  Scenario: Pull requests that change the same component enter in the order the user accepted them
    Given the user accepted pull request 8 and then pull request 7, and both change files of "billing"
    When Alondra looks at the accepted pull requests to merge them
    Then pull request 8 is merged first
    And only after that pull request 7 is brought up to date with the "main" that holds pull request 8
    And pull request 7 is merged at a head where every check of "billing" holds a valid result

  @id:dependent-component-in-acceptance-order @unit
  Scenario: A pull request that changes a component depending on another's waits for it
    Given the user accepted pull request 7, which changes only "billing", and then pull request 8, which changes only "invoices"
    When Alondra looks at the accepted pull requests to merge them
    Then pull request 7 is merged first
    And only after that pull request 8 is brought up to date with the "main" that holds pull request 7

  @id:component-of-a-changed-file @unit
  Scenario Outline: The component of a changed file comes from what the project says of it
    Given pull request 7 changes only <file>
    When Alondra reads what pull request 7 changes
    Then it changes <components>

    Examples:
      | file                                                                                | components                       |
      | "src/refund.rs", which carries "// implements: billing/refund-in-part"              | only "billing"                   |
      | "tests/label_test.rs", which carries "// spec: shipping/label-carries-address [unit]" | only "shipping"                |
      | "src/old.rs", which it deletes and which carried "// implements: billing"           | only "billing"                   |
      | "specs/invoices/totals.feature"                                                     | only "invoices"                  |
      | "fixtures/rates.json", without marks, which only the checks of "billing" read       | only "billing"                   |
      | "Cargo.lock", which "ignore" in "alondra.toml" names                                | no component                     |
      | "specs/probata.toml", which says how every check runs                               | what overlaps every pull request |
      | "tools/report.py", which nothing names or reads                                     | what overlaps every pull request |

  @id:order-survives-a-restart @unit
  Scenario: The order of acceptance survives a restart of the daemon
    Given the user accepted pull request 8 and then pull request 7, both changing files of "billing"
    And the daemon stopped before either was merged
    When the daemon starts and looks at the accepted pull requests
    Then pull request 8 is merged before pull request 7

  @id:other-engine-merges-as-before @unit
  Scenario: A project Alondra's own engine reads is merged as before the queue
    Given a project whose "alondra.toml" turns specs on without "engine"
    And the user accepted pull request 7, which is only behind "main" and conflicts with nothing
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is merged at the head the node pushed
    And no branch update is recorded for it and Alondra ran no suite

  @unit
  Scenario: A pull request delivered again with nothing left to validate is merged although its worktree was released
    Given Alondra brought pull request 7 up to date at head "H", it went back to the node, and the node delivered it again at "H" with every check valid and shared with "origin"
    And Alondra released the task's worktree while the task waited
    And the repository's main checkout is at a commit other than "H"
    When the user accepts pull request 7 and Alondra looks at it to merge it
    Then pull request 7 is merged at "H"
    And the task's worktree stays released
    And the node got no message about the merge

  @unit
  Scenario: A worktree released before the updated head was read is made again to read it
    Given Alondra brought the accepted pull request 7 up to date at head "H" and released the task's worktree before it read what "H" lacks
    And the repository's main checkout is at a commit other than "H"
    And every check holds a valid result, shared with "origin", at "H"
    When Alondra looks at pull request 7 to merge it
    Then the task's worktree exists again at the same path before anything of "H" is read
    And pull request 7 is merged at "H" and the node got no message about the merge

  @unit
  Scenario: An updated head with no worktree to read it in goes back to the node saying so
    Given Alondra brought the accepted pull request 7 up to date at head "H" and released the task's worktree before it read what "H" lacks
    And that worktree cannot be made again
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is not merged
    And the node is told that Alondra could not read what is left to validate at "H" because the task has no worktree
