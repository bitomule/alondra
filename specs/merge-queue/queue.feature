@spec:merge-queue.queue
@decision:alondra-merges-through-its-own-queue
@decision:branch-update/a-pull-request-is-brought-up-to-date-only-to-merge
Feature: Accepted pull requests enter the default branch through Alondra's queue
  Once the user accepts a pull request, Alondra brings it up to date with the default branch
  before merging it, also when it is only behind and nothing conflicts, so the commit that enters
  the default branch is the one its ledger certifies. The only exception is a pull request it
  cannot bring up to date: one stacked on another or targeting a branch other than the default
  one, or one whose task worktree is missing, dirty or at another commit, or whose update or push
  failed. That one is merged at the head the node pushed when nothing conflicts, and goes back to
  the node when something does. Two pull requests overlap when a
  component one of them changes is the same as, or depends on, a component the other changes.
  Pull requests that do not overlap are merged without waiting for each other; those that
  overlap enter one after the other in the order the user accepted them, so the one that goes
  second is brought up to date with the first already in. GitHub is asked to merge each pull
  request only at the exact head Alondra checked.

  Background:
    Given the repository's "alondra.toml" has "format = 2"
    And its default branch is "main"
    And it has the components "billing", "shipping" and "invoices", where "invoices" depends on "billing"

  @id:behind-is-brought-up-to-date-before-merging @unit
  Scenario: An accepted pull request that is only behind is brought up to date before it is merged
    Given task "t1" delivered pull request 7, which changes only files of "billing", and the user accepted it
    And "main" gained a commit that changes only files of "shipping" after the branch of pull request 7 was made
    When Alondra looks at pull request 7 to merge it
    Then the branch of pull request 7 is at a new head that holds the head of "main"
    And pull request 7 is merged at that new head
    And no suite ran, the node got no message and the user got no card

  @id:up-to-date-is-merged-as-is @unit
  Scenario: An accepted pull request that already holds the head of the default branch is merged at its head
    Given task "t1" delivered pull request 7 whose branch holds the head of "main", and the user accepted it
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is merged at the head the node pushed
    And no branch update is recorded for it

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
    And a suite of "billing" expired when pull request 7 was brought up to date and its run has not ended
    When Alondra looks at the accepted pull requests to merge them
    Then pull request 8 is brought up to date and merged while that suite of pull request 7 still runs

  @id:same-component-in-acceptance-order @unit
  Scenario: Pull requests that change the same component enter in the order the user accepted them
    Given the user accepted pull request 8 and then pull request 7, and both change files of "billing"
    When Alondra looks at the accepted pull requests to merge them
    Then pull request 8 is merged first
    And only after that pull request 7 is brought up to date with the "main" that holds pull request 8
    And pull request 7 is merged at the head whose ledger holds the current fingerprint of every suite of "billing"

  @id:dependent-component-in-acceptance-order @unit
  Scenario: A pull request that changes a component depending on another's waits for it
    Given the user accepted pull request 7, which changes only "billing", and then pull request 8, which changes only "invoices"
    When Alondra looks at the accepted pull requests to merge them
    Then pull request 7 is merged first
    And only after that pull request 8 is brought up to date with the "main" that holds pull request 7

  @id:order-survives-a-restart @unit
  Scenario: The order of acceptance survives a restart of the daemon
    Given the user accepted pull request 8 and then pull request 7, both changing files of "billing"
    And the daemon stopped before either was merged
    When the daemon starts and looks at the accepted pull requests
    Then pull request 8 is merged before pull request 7
