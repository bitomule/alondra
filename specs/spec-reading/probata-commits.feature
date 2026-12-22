@spec:spec-reading.probata-commits
Feature: The service reads a commit of a Probata project in the task's own worktree
  Probata validates a folder, never a git revision, and keeps its ledger in the git ref
  "refs/probata/ledger", outside every branch. The service reads a commit of a task in the worktree
  the task already has, with the same files and the same ledger as "alondra spec run", and makes no
  other copy of the project. It reads only when the worktree is at that commit with nothing left to
  commit, so what it reads is the commit; otherwise it says what differs and reads nothing. Before
  the reading ends it brings the ledger "origin" holds, unless the clone already has it, and Probata
  joins it with the one of the clone. Reading never starts a runner, never changes a file of the
  worktree and never moves a branch or the ledger.

  Background:
    Given a repository whose "alondra.toml" has "engine = 'probata'" in "[specs]"
    And "specs/probata.toml" declares the method "unit" and its runner
    And "specs/billing/billing.feature" is the component "billing" with the scenario "Refund what is left" tagged "@unit"
    And "tests/refund_test.rs" carries "// spec: billing/refund-what-is-left [unit]"

  @id:same-fingerprint-as-the-command @unit
  Scenario: The service and the command give a check the same fingerprint
    Given a clean worktree at commit "c2" where "alondra spec run" recorded "billing/refund-what-is-left [unit]"
    When the service reads "c2"
    Then the check is valid
    And the fingerprint it gives that check is the one "billing/methods/refund-what-is-left/unit.json" holds in "refs/probata/ledger"

  @id:only-the-commit-of-the-worktree @unit
  Scenario Outline: A worktree that is not exactly at the commit is not read
    Given commit "c2" whose check "billing/refund-what-is-left [unit]" holds a pass in the ledger
    And <difference>
    When the service reads "c2"
    Then the reading lists no check and names "<named>"

    Examples:
      | difference                                                            | named                |
      | the worktree has "tests/refund_test.rs" changed and not committed     | tests/refund_test.rs |
      | the worktree has the new file "src/extra.rs" that git does not ignore | src/extra.rs         |
      | the worktree is at commit "c3"                                        | c3                   |

  @id:changed-while-it-is-read @unit
  Scenario: A worktree that changes while it is read is not taken
    Given a clean worktree at commit "c2"
    And "tests/refund_test.rs" changes after the service listed the checks and before the reading ends
    When the service reads "c2"
    Then the reading lists no check and names "tests/refund_test.rs"

  @id:no-other-copy @unit
  Scenario: Reading writes no copy of the project
    Given a clean worktree at commit "c2"
    When the service reads "c2"
    Then the repository has the worktrees it had
    And Alondra's home and the worktree hold the files they held

  @id:what-the-branch-changed @unit
  Scenario Outline: The reading tells the checks of the branch from those of its base
    Given the base of "c2" also has "billing/refund-what-is-left [unit]" with a pass
    And the branch <change>
    When the service reads "c2" compared with its base
    Then the check "billing/refund-what-is-left [unit]" <counts> as one of the branch

    Examples:
      | change                                                       | counts         |
      | changes "tests/refund_test.rs"                               | counts         |
      | changes the "Then" of the scenario "Refund what is left"     | counts         |
      | changes the runner of "unit" in "specs/probata.toml"         | counts         |
      | adds only the scenario "Refund twice" to the same feature    | does not count |
      | changes only "README.md", which no check reads               | does not count |

  @id:says-what-origin-lacks @unit
  Scenario: The reading tells what origin's ledger does not hold yet
    Given the clone's ledger holds a pass of "billing/refund-what-is-left [unit]" at its current fingerprint and the ledger of "origin" holds none
    When the service reads that commit
    Then the check is valid
    And the reading lists "billing/refund-what-is-left [unit]" as not shared

  @id:the-two-ledgers-are-joined @unit
  Scenario: A failure recorded in another clone wins over a pass of this one
    Given the clone's ledger holds "met" for "billing/refund-what-is-left [unit]" and the ledger of "origin" holds "unmet" for it at the same fingerprint
    When the service reads that commit
    Then the state of the check is "unmet"

  @id:reading-only-reads @unit
  Scenario: Reading starts no runner and moves no reference
    Given a runner of "unit" that writes "ran.txt" in the folder it runs in, and a check of "unit" that is pending
    When the service reads that commit
    Then the check is listed as pending and "ran.txt" exists nowhere
    And "refs/probata/ledger" of the clone and of "origin" are at the commits they were at

  @id:each-reading-sees-the-ledger-of-now @unit
  Scenario: A result recorded after a reading is seen by the next one
    Given the service read "c2" when "billing/refund-what-is-left [unit]" had no record
    And "alondra spec run" then recorded a pass of it
    When the service reads "c2" again
    Then the check is valid
