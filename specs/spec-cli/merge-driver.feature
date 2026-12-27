@spec:spec-cli.merge-driver
@decision:spec-engine/ledger-entries-keep-recent-fingerprints
Feature: git joins ledger entries without stopping
  "alondra spec merge-ledger" is a git merge driver. git calls it with the files of the common
  version, our version, their version and the path; it writes the joined entry over our version
  so the merge goes on. A repository declares it for its ledger in ".gitattributes" and each clone
  registers it once in its git configuration with "alondra spec register-merge-driver", which
  refuses a program that cannot run it. It only helps merges that run git on this machine:
  a merge done by the code host does not run it.

  @id:driver-writes-the-joined-entry @unit
  Scenario: The driver writes the joined entry over our version
    Given three files: a common version, ours holding inputs = ["sha256:<B>"] and theirs holding inputs = ["sha256:<C>"]
    When "alondra spec merge-ledger <common> <ours> <theirs> specs/ledger/billing/suites/unit.toml" runs
    Then it ends with 0 and our file holds inputs = ["sha256:<B>", "sha256:<C>"] and a line break

  @id:driver-leaves-an-unreadable-side @unit
  Scenario: The driver refuses a side it cannot read and leaves our version as it was
    Given ours holding inputs = ["sha256:<B>"] and theirs that is not valid TOML
    When the driver runs on them
    Then it ends with 1, prints "invalid_ledger" with the path, and our file holds its original bytes

  @id:same-from-both-commands @unit
  Scenario: Both commands join the same way
    Given the same three files
    When "alondra-spec merge-ledger" and "alondra spec merge-ledger" each run on a copy of them
    Then both end with 0 and leave the same bytes in our file

  @id:git-merge-does-not-stop-on-the-ledger @unit
  Scenario: Two branches that each recorded the same suite merge without a conflict
    Given a repository whose ".gitattributes" holds "specs/ledger/** merge=alondra-ledger" and whose git configuration registers that driver
    And the branches "one" and "two" each recorded "specs/ledger/billing/suites/unit.toml" at a different fingerprint and changed nothing else in common
    When "two" is merged into "one" with git
    Then the merge ends without a conflict and the entry holds the fingerprints of both branches

  @id:register-writes-the-program-it-was-given @unit
  Scenario: Registering writes the program it was given into the clone's git configuration
    Given a git repository and a program that answers "spec merge-ledger"
    When "alondra spec register-merge-driver <program>" runs in it
    Then it ends with 0 and "merge.alondra-ledger.driver" holds "<program> spec merge-ledger %O %A %B %P"

  @id:register-refuses-a-program-that-does-not-exist @unit
  Scenario: Registering refuses a program that does not exist
    Given a git repository whose configuration registers a working driver
    When "alondra spec register-merge-driver /nonexistent/alondra" runs in it
    Then it ends with 1, prints "invalid_driver" with "/nonexistent/alondra" and the driver in the configuration is unchanged

  @id:register-refuses-a-program-without-merge-ledger @unit
  Scenario: Registering refuses a program that cannot join ledger entries
    Given a git repository and an executable file that does not know "spec merge-ledger"
    When "alondra spec register-merge-driver <file>" runs in it
    Then it ends with 1, prints "invalid_driver" with the file and the configuration holds no driver

  @id:doctor-warns-of-a-driver-that-does-not-exist @unit
  Scenario: alondra doctor warns when the registered driver's program does not exist
    Given a clone whose configuration registers "/nonexistent/alondra spec merge-ledger %O %A %B %P"
    When "alondra doctor" runs inside it
    Then its "ledger-driver" check is a warning that names "/nonexistent/alondra" and the repair "make ledger-merge-driver"
    And in a clone with no driver registered, or one whose program exists, the check does not appear
