@spec:clash-notice.clash
@decision:an-agent-reads-of-a-clash-with-its-own-change @bazel
Feature: What counts as a clash
  Two tasks clash in a file when joining their work on it would give a conflict right now, as git
  tells it: they changed the same lines or lines next to each other, or one deleted what the other
  changed. What a task changed is what its worktree holds against the commit where its branch left
  its base, committed or not. A file both changed in parts git can join is not a clash. Files a
  program writes are left out, because nobody resolves them by hand.

  Background:
    Given tasks "t1" and "t2" of the same repository, each in its own worktree on a branch that left "main" at the same commit
    And "src/refunds.rs" has 200 lines in that commit

  Scenario Outline: The same line changed in two tasks is a clash, committed or not
    Given "t1" changed line 50 of "src/refunds.rs" and <first>
    And "t2" changed line 50 of "src/refunds.rs" to something else and <second>
    When the agent of "t2" runs a shell command
    Then it gets a notice that names "t1" and "src/refunds.rs"

    Examples:
      | first             | second            |
      | committed it      | committed it      |
      | committed it      | did not commit it |
      | did not commit it | committed it      |
      | did not commit it | did not commit it |

  Scenario Outline: Changes git can join are no clash
    Given "t1" changed line 50 of "src/refunds.rs"
    When the agent of "t2" <change>
    Then the outcome of the call is the same as without the notice

    Examples:
      | change                                                   |
      | changes line 120 of "src/refunds.rs"                     |
      | makes the same change to line 50 of "src/refunds.rs"     |

  Scenario Outline: A file git cannot join whole is a clash
    Given "t1" <first>
    When the agent of "t2" <second>
    Then it gets a notice that names "t1" and <file>

    Examples:
      | first                                           | second                                            | file                 |
      | deleted "src/refunds.rs"                        | changes line 50 of "src/refunds.rs"               | "src/refunds.rs"     |
      | changed line 50 of "src/refunds.rs"             | deletes "src/refunds.rs" with a shell command     | "src/refunds.rs"     |
      | added "src/limits.rs"                           | adds "src/limits.rs" with other lines             | "src/limits.rs"      |
      | replaced the image "docs/flow.png" with another | replaces "docs/flow.png" with a third one         | "docs/flow.png"      |

  Scenario: What came from main is not laid on the other task
    Given "main" has a newer commit that changes line 50 of "src/refunds.rs"
    And "t1" rebased its branch on it and changed line 120 of "src/refunds.rs"
    When the agent of "t2", whose branch does not have that commit, changes line 50 of "src/refunds.rs"
    Then the outcome of the call is the same as without the notice

  Scenario Outline: Files a program writes are left out
    Given "t1" changed line 1 of <file>
    When the agent of "t2" changes line 1 of <file> to something else
    Then the outcome of the call is the same as without the notice

    Examples:
      | file                                                                                      |
      | "Cargo.lock", and every other lockfile Alondra knows by its name                          |
      | a file under "ledger" in the specs folder, where the validation records are               |
      | a file "ignore" names in the "[specs]" table of "alondra.toml"                            |
      | a file ".gitattributes" marks with "alondra-derived" or "linguist-generated"              |

  Scenario: A project without specs has the notice too
    Given a repository without "alondra.toml" where "t1" changed line 50 of "src/refunds.rs"
    When the agent of "t2" changes line 50 of "src/refunds.rs" to something else
    Then it gets a notice that names "t1" and "src/refunds.rs"
