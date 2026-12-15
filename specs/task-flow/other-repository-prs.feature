@spec:task-flow.other-repository-prs
@decision:a-task-delivers-every-pull-request-it-opens
Feature: A task delivers the pull requests it opens in other repositories
  A task may need a change in another repository to finish its own work, and opens a pull
  request there. The task that opened it owns it and delivers it, whether it goes in stages or
  not: there is never an open pull request that its owner cannot deliver. Alondra reads the
  commit of a pull request of another repository in the task's worktree of that repository.
  If that commit turns specs on, its suites must pass there, as they must in the task's own
  repository; if it does not, nothing more is asked. Ownership of a pull request still moves
  between live tasks only through a continuation.

  Background:
    Given task "t1" of repository "owner/app" goes in stages and has approved specs
    And "t1" has a worktree of "owner/app" and a worktree of "owner/lib"
    And "t1" registered pull request "owner/app#5" and pull request "owner/lib#2"

  @id:blocked-train-is-delivered
  Scenario: The pull request another task cannot take is delivered by the task that owns it
    Given task "t2" of repository "owner/lib" titled "Review the parser stack"
    And registering "owner/lib#2" for "t2" is refused with "pr_owned_by_other_task"
    And the commit of "owner/lib#2" has no "alondra.toml" that turns specs on
    When "t1" presents its final result with the targets "owner/app#5" and "owner/lib#2"
    Then the result is accepted
    And the user has one card for "owner/app#5" and one card for "owner/lib#2"

  @id:refusal-names-the-owner
  Scenario: Registering a pull request a live task owns names that task
    Given task "t1" is titled "Replace specs with Probata"
    When task "t2" registers "owner/lib#2"
    Then it is refused with "pr_owned_by_other_task" and a message naming the task "Replace specs with Probata" as the one that delivers it
    And "owner/lib#2" still belongs to "t1"

  @id:other-repository-with-specs-passes
  Scenario: A pull request of another repository with specs is delivered when its suites passed
    Given the commit of "owner/lib#2" has an "alondra.toml" that turns specs on
    And its ledger holds a pass of the suite "lib/unit" at the fingerprint of that commit
    When "t1" presents its final result with the targets "owner/app#5" and "owner/lib#2"
    Then the result is accepted

  @id:other-repository-with-specs-not-passed
  Scenario: A pull request of another repository whose suites did not pass is refused
    Given the commit of "owner/lib#2" has an "alondra.toml" that turns specs on
    And its ledger holds no pass of the suite "lib/unit" at the fingerprint of that commit
    When "t1" presents its final result with the targets "owner/app#5" and "owner/lib#2"
    Then the result is refused with "suites_not_passed" naming "owner/lib#2" and the suite "lib/unit"
    And no card is created

  @id:no-worktree-of-that-repository
  Scenario: A pull request of a repository the task has no worktree of is refused with the way out
    Given "t1" has no worktree of "owner/lib" any more
    When "t1" presents its final result with the targets "owner/app#5" and "owner/lib#2"
    Then the result is refused with "pr_repository_unreadable" naming "owner/lib#2" and saying the task needs a worktree of "owner/lib"
    And no card is created

  @id:own-repository-unchanged
  Scenario: The pull request of the task's own repository is read as before
    Given the commit of "owner/lib#2" has no "alondra.toml" that turns specs on
    And the commit of "owner/app#5" holds no pass of a suite its specs list
    When "t1" presents its final result with the targets "owner/app#5" and "owner/lib#2"
    Then the result is refused with "suites_not_passed" naming "owner/app#5"
