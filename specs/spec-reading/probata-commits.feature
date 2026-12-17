@spec:spec-reading.probata-commits
@decision:probata-is-the-spec-engine
@decision:probata-results-count-once-shared
Feature: The service reads a commit of a Probata project from a folder of its own
  Probata validates a folder, never a git revision, and keeps its ledger in the git ref
  "refs/probata/ledger", outside every branch. To read a commit of a task, the service writes that
  commit's files to a temporary folder of Alondra's, puts beside them the ledger of the clone joined
  with the one "origin" holds, has the Probata library list its checks there, and removes the
  folder. Reading never starts a runner, never changes a reference of the repository and never looks
  at the files of the agent's worktree.

  Background:
    Given a repository whose "alondra.toml" has "engine = 'probata'" in "[specs]"
    And "specs/probata.toml" declares the method "unit" and its runner
    And "specs/billing/billing.feature" is the component "billing" with the scenario "Refund what is left" tagged "@unit"
    And "tests/refund_test.rs" carries "// spec: billing/refund-what-is-left [unit]"

  @id:reads-the-commit-not-the-worktree
  Scenario: The commit is read, whatever the worktree holds
    Given commit "c2" whose check "billing/refund-what-is-left [unit]" holds a pass in the ledger
    And the worktree has "tests/refund_test.rs" changed and not committed
    When the service reads "c2"
    Then the check "billing/refund-what-is-left [unit]" is valid
    And the changed file is still changed and not committed in the worktree

  @id:same-fingerprint-as-the-command
  Scenario: The service and the command give a check the same fingerprint
    Given a clean checkout of commit "c2" where "alondra spec run" recorded "billing/refund-what-is-left [unit]"
    When the service reads "c2"
    Then the fingerprint it gives that check is the one "billing/methods/refund-what-is-left/unit.json" holds in "refs/probata/ledger"

  @id:says-what-origin-lacks
  Scenario: The reading tells what origin's ledger does not hold yet
    Given the clone's ledger holds a pass of "billing/refund-what-is-left [unit]" at its current fingerprint and the ledger of "origin" holds none
    When the service reads that commit
    Then the check is valid
    And the reading lists "billing/refund-what-is-left [unit]" as not shared

  @id:the-two-ledgers-are-joined
  Scenario: A failure recorded in another clone wins over a pass of this one
    Given the clone's ledger holds "met" for "billing/refund-what-is-left [unit]" and the ledger of "origin" holds "unmet" for it at the same fingerprint
    When the service reads that commit
    Then the state of the check is "unmet"

  @id:reading-only-reads
  Scenario: Reading starts no runner and moves no reference
    Given a runner of "unit" that writes "ran.txt" in the folder it runs in, and a check of "unit" that is pending
    When the service reads that commit
    Then the check is listed as pending and "ran.txt" exists nowhere
    And "refs/probata/ledger" of the clone and of "origin" are at the commits they were at

  @id:the-folder-goes-away
  Scenario Outline: The temporary folder is removed however the reading ends
    Given a commit whose specs <specs>
    When the service reads it
    Then the reading <result>
    And Alondra's folder for these readings holds nothing

    Examples:
      | specs                                                            | result                                                          |
      | Probata reads                                                    | lists its checks                                                |
      | hold a scenario with a "When" and no "Then" in "billing.feature" | names "specs/billing/billing.feature" and the line of the error |

  @id:a-folder-left-behind-is-removed
  Scenario: A folder left by a service that stopped in the middle is removed
    Given Alondra's folder for these readings holds one of a reading that never ended
    When the service starts
    Then that folder is gone

  @id:a-home-inside-a-repository
  Scenario: An Alondra home inside another git repository changes nothing
    Given Alondra's home is inside a git repository whose "refs/probata/ledger" holds other results
    When the service reads a commit of the project
    Then every state comes from the project's ledger
    And the references of the repository around Alondra's home are as they were
