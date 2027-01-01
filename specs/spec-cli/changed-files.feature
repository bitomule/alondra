@spec:spec-cli.changed-files
@decision:spec-engine/every-changed-file-has-a-spec @bazel
Feature: Validating a Probata project lists the changed files no spec covers
  In a project with specs nothing changes without a spec, and the command that says whether work is
  validated gives the same answer as Alondra's delivery. "alondra spec validate" compares the files
  as they are now with the commit where they leave a base, and lists each changed file no spec
  covers as one more thing left. A file is covered when a comment in it names a component or a rule,
  when a check reads it, when a runner is it or names it in its "inputs" or "selectors", when "global"
  in "probata.toml" names it, when a component exempts it, when "ignore" in "alondra.toml" matches it, or
  when it is a file of the specs, decisions or reference. Specs are added little by little: a file
  without a spec that nobody changes is never listed. The base is the commit "--base" names, and
  without it the default branch of "origin".

  Background:
    Given a git checkout whose "alondra.toml" has "engine = 'probata'" in "[specs]" and ignore = ["Cargo.lock"]
    And "specs/billing/billing.feature" is the component "billing", every check of it is validated, the run of every test is green at the content each scenario validates, and "specs/billing/billing.toml" exempts "fixtures/order.json"
    And the base commit "b1" holds "tools/old.py", which no spec covers

  @id:uncovered-is-listed
  Scenario: A changed file no spec covers is left to validate
    Given the branch adds "tools/report.py" with no comment that names a component or a rule
    When "alondra spec validate --json --base b1" runs there
    Then it ends with 1 with "status" "pending"
    And its only item has kind "file", subject "tools/report.py" and state "uncovered"

  @id:text-says-how-to-go-on
  Scenario: The text output says how to cover the file
    Given the branch adds "tools/report.py" with no comment that names a component or a rule
    When "alondra spec validate --base b1" runs there
    Then it ends with 1 and prints a line with "uncovered", "file" and "tools/report.py"
    And it says to name in the file what it implements with "implements: <component>" or what it tests with "spec: <component>/<rule>"

  @id:covered-files-pass
  Scenario Outline: A changed file the project answers for is not listed
    Given the branch <change>
    When "alondra spec validate --json --base b1" runs there
    Then no item of the report has kind "file"

    Examples:
      | change                                                          |
      | adds "src/tax.rs" with the comment "// implements: billing"     |
      | adds "src/round.rs" with the comment "// implements: billing/full", a rule of "billing" |
      | adds "tests/full.rs" with the comment "// spec: billing/full", a rule of "billing" |
      | changes "fixtures/rates.json", which names nothing and the "selectors" of the runner that verifies "billing" name |
      | changes "specs/billing/billing.toml"                            |
      | adds the decision "specs/billing/adr/round-up.md"               |
      | changes "docs/reference/billing.md", in the reference folder "alondra.toml" turns on |
      | changes "fixtures/order.json", which "billing" exempts          |
      | changes "Cargo.lock", which "ignore" matches                    |
      | changes "alondra.toml"                                          |
      | removes "tools/old.py"                                          |

  @id:only-what-changes
  Scenario: A file without a spec that the branch does not change is not listed
    Given the branch changes only "src/tax.rs", which has the comment "// implements: billing"
    When "alondra spec validate --json --base b1" runs there
    Then no item of the report names "tools/old.py"

  @id:touching-asks-for-its-spec
  Scenario: Changing a file that had no spec asks for one
    Given the branch changes one line of "tools/old.py"
    When "alondra spec validate --json --base b1" runs there
    Then it ends with 1 and lists "tools/old.py" with state "uncovered"

  @id:work-not-committed-counts
  Scenario: Work in no commit counts
    Given "tools/report.py" is a new file git does not ignore and no commit holds it
    When "alondra spec validate --json --base b1" runs there
    Then it ends with 1 and lists "tools/report.py" with state "uncovered"

  @id:base-moved-on
  Scenario: What the base gained after the branch left it is not the branch's
    Given the base branch gained commit "b2", which changes "tools/old.py", after the branch left it at "b1"
    And the branch changes nothing
    When "alondra spec validate --json --base b2" runs in the branch
    Then no item of the report has kind "file"

  @id:default-base
  Scenario: Without a base it compares with the default branch of origin
    Given "origin/main" is at "b1" and the branch adds "tools/report.py", which no spec covers
    When "alondra spec validate --json" runs there
    Then it ends with 1 and lists "tools/report.py" with state "uncovered"

  @id:nothing-to-compare-with
  Scenario: A checkout with nothing to compare with says so
    Given a checkout with no remote and no "--base"
    When "alondra spec validate" runs there
    Then it ends with 0 and says that changed files were not compared with any base
    And with "--json" the report has "base" null

  @id:unknown-base
  Scenario: A base git cannot find is an error
    When "alondra spec validate --json --base 0000000000000000000000000000000000000009" runs there
    Then it ends with 2 with a problem "unreadable_base" naming that commit

  @id:same-answer-as-the-delivery
  Scenario: The command and the delivery name the same files
    Given a clean worktree whose branch changes "tools/old.py", "tools/report.py", "src/tax.rs" with the comment "// implements: billing" and "Cargo.lock"
    When "alondra spec validate --json --base b1" runs there and Alondra reads that commit for a delivery compared with "b1"
    Then both name exactly "tools/old.py" and "tools/report.py" as uncovered
