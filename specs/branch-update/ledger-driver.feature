@spec:branch-update.ledger-driver
@decision:branch-update-joins-the-ledger
Feature: Alondra registers the ledger merge driver in a repository with specs
  A merge that git runs on this Mac joins ledger entries only when the repository's git
  configuration registers the ledger merge driver. When Alondra makes a worktree for a task in
  a repository whose "alondra.toml" turns specs on, it registers the installed "alondra" CLI as
  that driver if the configuration has none or names a program that no longer exists. A driver
  that works is left as it is, such as a development build registered with
  "make ledger-merge-driver". The configuration is the repository's, shared by all its worktrees.
  A registration that fails never stops the task: the worktree is made, the node starts, and the
  next worktree made in that repository tries again. A project whose specs Probata reads has no
  ledger files in its branches, so it needs no driver and none is registered.

  @id:registers-a-missing-driver @unit
  Scenario: A repository with specs and no driver gets the installed CLI registered
    Given a repository whose "alondra.toml" turns specs on and whose git configuration has no "merge.alondra-ledger.driver"
    And the installed CLI "/opt/alondra/bin/alondra" answers "spec merge-ledger"
    When Alondra makes the worktree of a task in that repository
    Then "merge.alondra-ledger.driver" holds "/opt/alondra/bin/alondra spec merge-ledger %O %A %B %P"
    And the worktree is made on the task's branch

  @id:replaces-a-driver-whose-program-is-gone @unit
  Scenario: A driver whose program no longer exists is replaced by the installed CLI
    Given a repository with specs whose configuration registers "/nonexistent/alondra spec merge-ledger %O %A %B %P"
    And the installed CLI "/opt/alondra/bin/alondra" answers "spec merge-ledger"
    When Alondra makes the worktree of a task in that repository
    Then "merge.alondra-ledger.driver" holds "/opt/alondra/bin/alondra spec merge-ledger %O %A %B %P"

  @id:keeps-a-working-driver @unit
  Scenario: A driver whose program exists is left as it is
    Given a repository with specs whose configuration registers "/work/alondra-dev spec merge-ledger %O %A %B %P" and that program exists
    When Alondra makes the worktree of a task in that repository
    Then "merge.alondra-ledger.driver" still holds "/work/alondra-dev spec merge-ledger %O %A %B %P"

  @id:no-specs-no-driver @unit
  Scenario: A repository without specs is not touched
    Given a repository with no "alondra.toml" and no driver in its git configuration
    When Alondra makes the worktree of a task in that repository
    Then its git configuration has no key under "merge.alondra-ledger"

  @id:probata-project-no-driver @unit
  Scenario: A repository whose specs Probata reads is not touched
    Given a repository whose "alondra.toml" has "engine = 'probata'" in "[specs]" and no driver in its git configuration
    And the installed CLI "/opt/alondra/bin/alondra" answers "spec merge-ledger"
    When Alondra makes the worktree of a task in that repository
    Then its git configuration has no key under "merge.alondra-ledger"
    And the worktree is made on the task's branch and Alondra logs no failed registration

  @id:failed-registration-does-not-stop-the-task @unit
  Scenario: A registration that fails leaves the task starting without the driver
    Given a repository with specs and no driver in its git configuration
    And the installed CLI does not answer "spec merge-ledger"
    When Alondra makes the worktree of a task in that repository
    Then the worktree is made on the task's branch and the node is started in it
    And the git configuration has no "merge.alondra-ledger.driver"
    And Alondra logs that the ledger merge driver was not registered, naming the CLI it tried

  @id:merge-in-the-new-worktree-joins @unit
  Scenario: A local merge in the prepared worktree joins the ledger without stopping
    Given a repository with specs whose "alondra.toml" has "format = 2" and whose ".gitattributes" holds "specs/ledger/** merge=alondra-ledger" and no driver in its configuration
    And Alondra made the worktree of a task in it
    And the branches "one" and "two" each recorded "specs/ledger/billing/suites/unit.toml" at a different fingerprint
    When "two" is merged into "one" with git in that worktree
    Then the merge ends without a conflict and the entry holds the fingerprints of both branches
