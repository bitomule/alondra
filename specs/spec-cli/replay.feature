@spec:spec-cli.replay @bazel
Feature: The spec commands measure what each change re-opens
  "alondra spec replay <from>..<to>" reads each commit of a range on the line of first parents from
  git, without checking it out, and compares its specs with its parent's: it prints, for each commit
  that re-opens something, how many validations it re-opened directly and collaterally, then the
  totals by kind and the collateral ones by what changed. "--merge <ours> <theirs>" compares the
  merge of two revisions with each side. "alondra spec validate --why" names, under each stale
  validation, the inputs that differ from the newest commit that holds a fingerprint its ledger
  entry recorded: HEAD, then the commits that last changed that entry. None of them writes a file.

  @id:replay-counts-each-commit
  Scenario: A replay counts the direct and collateral re-opens of each commit
    Given commit "c1" that changes "crates/billing/src/lib.rs" and commit "c2" that changes the test of "billing.refunds/full"
    When "alondra spec replay c0..c2" runs
    Then it prints "c1  direct 0, collateral 3" and "c2  direct 3, collateral 1"
    And the totals "Re-opened: 7 (direct 3, collateral 4)", the passes of a scenario counted with the suite that holds its test
    And under them one line per kind: "suite" with "direct 1, collateral 1", "adequate" with "direct 1, collateral 0", "judged" with "direct 0, collateral 2", "reference" with "direct 0, collateral 0" and "passes" with "direct 1, collateral 1"
    And under "Collateral re-opens by what changed:" one line per kind of input with its count, the first "owned" with 3
    And with "--json" each re-open names the inputs that changed and the component they came through

  Scenario: A merge in the range counts once against its first parent
    Given a branch from "c0" whose commits "s1" and "s2" change "crates/billing/src/lib.rs"
    And on "main" the commit "c1", which changes the test file of "billing/unit", and then "m1", which merges that branch
    When "alondra spec replay c0..m1 --json" runs
    Then it lists "c1" with the parent "c0" and "m1" with the parent "c1", in that order, and neither "s1" nor "s2"
    And "m1" re-opens "billing/unit" for "crates/billing/src/lib.rs" alone

  @id:writes-no-file
  Scenario Outline: Measuring writes no file
    Given a checkout with the commits "c0" to "c2" and a stale suite
    When "<command>" runs
    Then every file of the checkout keeps its bytes and git lists no new file

    Examples:
      | command                           |
      | alondra spec replay c0..c2        |
      | alondra spec replay --merge c1 c2 |
      | alondra spec validate --why       |

  @id:replay-a-merge
  Scenario: A replayed merge lists what neither side's validations cover
    Given ours changes "crates/billing/src/lib.rs" and theirs changes the test file of "billing/unit"
    When "alondra spec replay --merge ours theirs --json" runs
    Then "billing/unit" is re-opened against both sides, direct against ours and collateral against theirs
    And it counts as a collateral re-open no side covers

  @id:why-names-the-change
  Scenario: validate --why names the input that made a validation stale
    Given the suite "billing/unit" recorded at commit "c7" and "crates/billing/src/lib.rs" changed since
    When "alondra spec validate --why" runs
    Then under "stale suite billing/unit" it prints "why, since c7:" and "changed owned crates/billing/src/lib.rs (through billing)"
    And with "--json" the report gains "why" with the baseline commit and the changes

  @id:why-without-a-recorded-state
  Scenario: validate --why says so when no commit holds the recorded fingerprint
    Given a stale suite whose recorded fingerprint no commit searched gives
    When "alondra spec validate --why" runs
    Then under it it prints "why: no commit searched holds a fingerprint the ledger recorded"
