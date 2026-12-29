@spec:delivered-prs.other-repository-prs
@decision:a-task-delivers-every-pull-request-it-opens
Feature: A task delivers the pull requests it opens in other repositories
  A task may need a change in another repository to finish its own work, and opens a pull
  request there. The task that opened it owns it and delivers it, whether it goes in stages or
  not: there is never an open pull request that its owner cannot deliver. Alondra reads the
  commit of a pull request of another repository in the task's worktree of that repository.
  If that commit turns specs on, everything Probata lists as not validated there must be
  validated, tests, judgments and compositions, as in the task's own repository; if it does not,
  nothing more is asked. The specs the task approved are of its own
  repository: they are compared only with its worktrees of that repository, and the spec files of
  another repository are that repository's own. A pull request of another repository closed
  without merging is no longer read: its worktree stays the task's, read by no check, until the
  task closes and removes it with the others. Ownership of a pull request still moves
  between live tasks only through a continuation.

  The node names its worktree of that repository when it registers the pull request, wherever the
  node made it: Alondra takes it as the task's only when git lists it as a worktree (never the
  main checkout of its repository), it pushes to the pull request's repository, it has the pull
  request's branch checked out, and no other task holds it. From then on it is the task's like
  any other: the delivery reads the commit there and closing the task removes it.

  Background:
    Given task "t1" of repository "owner/app" goes in stages and has approved specs
    And "t1" has a worktree of "owner/app" and a worktree of "owner/lib"
    And "t1" registered pull request "owner/app#5" and pull request "owner/lib#2"

  @id:blocked-train-is-delivered @unit
  Scenario: The pull request another task cannot take is delivered by the task that owns it
    Given task "t2" of repository "owner/lib" titled "Review the parser stack"
    And registering "owner/lib#2" for "t2" is refused with "pr_owned_by_other_task"
    And the commit of "owner/lib#2" has no "alondra.toml" that turns specs on
    When "t1" presents its final result with the targets "owner/app#5" and "owner/lib#2"
    Then the result is accepted
    And the user has one card for "owner/app#5" and one card for "owner/lib#2"

  @id:refusal-names-the-owner @unit
  Scenario: Registering a pull request a live task owns names that task
    Given task "t1" is titled "Replace specs with Probata"
    When task "t2" registers "owner/lib#2"
    Then it is refused with "pr_owned_by_other_task" and a message naming the task "Replace specs with Probata" as the one that delivers it
    And "owner/lib#2" still belongs to "t1"

  @id:other-repository-with-specs-passes @unit
  Scenario: A pull request of another repository with specs is delivered when its suites passed
    Given the commit of "owner/lib#2" has an "alondra.toml" that turns specs on
    And its ledger holds a pass of the suite "lib/unit" at the fingerprint of that commit
    When "t1" presents its final result with the targets "owner/app#5" and "owner/lib#2"
    Then the result is accepted

  @id:other-repository-with-specs-not-passed @unit
  Scenario: A pull request of another repository whose suites did not pass is refused
    Given the commit of "owner/lib#2" has an "alondra.toml" that turns specs on
    And its ledger holds no pass of the suite "lib/unit" at the fingerprint of that commit
    When "t1" presents its final result with the targets "owner/app#5" and "owner/lib#2"
    Then the result is refused with "suites_not_passed" naming "owner/lib#2" and the suite "lib/unit"
    And no card is created

  @id:other-repository-with-specs-judgment-owed @unit
  Scenario: A pull request of another repository with a judgment not recorded is refused
    Given the commit of "owner/lib#2" has an "alondra.toml" that turns specs on
    And its ledger holds no verdict of the judgment "lib/looks-right" at the fingerprint of that commit
    When "t1" presents its final result with the targets "owner/app#5" and "owner/lib#2"
    Then the result is refused with "validation_pending" naming "owner/lib#2" and the judgment "lib/looks-right"
    And no card is created

  @id:no-worktree-of-that-repository @unit
  Scenario: A pull request of a repository the task has no worktree of is refused with the way out
    Given "t1" has no worktree of "owner/lib" any more
    When "t1" presents its final result with the targets "owner/app#5" and "owner/lib#2"
    Then the result is refused with "pr_repository_unreadable" naming "owner/lib#2" and saying the task needs a worktree of "owner/lib"
    And the refusal says to register "owner/lib#2" again with the path of that worktree in "worktree"
    And no card is created

  @id:worktree-named-at-registration @unit
  Scenario: A worktree of the other repository the node made itself is taken when it registers the pull request
    Given "t1" has no worktree of "owner/lib" recorded
    And the node of "t1" made a worktree of "owner/lib" on the branch "parse-config" outside any worktree Alondra recorded
    When "t1" registers "owner/lib#2" from the branch "parse-config" with that worktree's path in "worktree"
    Then "owner/lib#2" belongs to "t1"
    And that worktree is recorded as a worktree of "t1"

  @id:worktree-named-at-registration-2 @unit
  Scenario: A worktree of the other repository the node made itself is taken when it registers the pull request (2)
    Given "t1" has no worktree of "owner/lib" recorded
    And the node of "t1" made a worktree of "owner/lib" on the branch "parse-config" outside any worktree Alondra recorded
    And "t1" registers "owner/lib#2" from the branch "parse-config" with that worktree's path in "worktree"
    And "owner/lib#2" belongs to "t1"
    And that worktree is recorded as a worktree of "t1"
    When "t1" presents its final result with the target "owner/lib#2"
    Then the result is accepted
    And the user has one card for "owner/lib#2"

  @id:named-worktree-refused @unit
  Scenario Outline: A worktree that is not the pull request's is refused and nothing changes
    Given "t1" has no worktree of "owner/lib" recorded
    And the path given in "worktree" is <what>
    When "t1" registers "owner/lib#2" from the branch "parse-config" with that path in "worktree"
    Then it is refused with "pr_worktree_refused" and a message saying <why>
    And "owner/lib#2" stays as it was and no worktree of "owner/lib" is recorded for "t1"

    Examples:
      | what                                                   | why                                                   |
      | a worktree of "owner/other"                            | it pushes to "owner/other", not to "owner/lib"        |
      | a worktree of "owner/lib" on the branch "main"         | it has "main" checked out, not "parse-config"         |
      | the main checkout of "owner/lib"                       | it is the main checkout of its repository             |
      | a worktree of "owner/lib" that task "t2" holds         | task "t2" holds it                                    |
      | a folder git does not list as a worktree               | git does not list it as a worktree                    |
      | a worktree of "owner/lib" given without a branch       | the branch of the pull request is needed to check it  |

  @id:own-repository-unchanged @unit
  Scenario: The pull request of the task's own repository is read as before
    Given the commit of "owner/lib#2" has no "alondra.toml" that turns specs on
    And the commit of "owner/app#5" holds no pass of a suite its specs list
    When "t1" presents its final result with the targets "owner/app#5" and "owner/lib#2"
    Then the result is refused with "suites_not_passed" naming "owner/app#5"

  @id:approved-specs-only-in-own-repository @unit
  Scenario: The approved specs are compared only with the worktrees of the task's own repository
    Given the approved specs of "t1" add the line "crates/billing/src/refunds.rs" to "specs/billing/boundary.toml" of "owner/app"
    And the worktree of "owner/app" holds that file exactly as approved
    And the worktree of "owner/lib" holds no "specs/billing/boundary.toml" and holds "specs/parser/grammar.feature" changed from the base branch of "owner/lib"
    And the commit of "owner/lib#2" has no "alondra.toml" that turns specs on
    When "t1" presents its final result with the targets "owner/app#5" and "owner/lib#2"
    Then the result is accepted
    And the user has one card for "owner/app#5" and one card for "owner/lib#2"

  @id:closed-pull-request-worktree-not-read @unit
  Scenario: The worktree of a pull request of another repository closed without merging is not read
    Given "owner/lib#2" was closed without merging
    And the worktree of "owner/lib" holds "specs/parser/grammar.feature" changed from the base branch of "owner/lib"
    And the commit the worktree of "owner/lib" is at turns specs on and holds no pass of a suite its specs list
    When "t1" presents its final result with the target "owner/app#5"
    Then the result is accepted
    And the worktree of "owner/lib" is still recorded as a worktree of "t1"
