@spec:spec-cli.migrate
@decision:probata-is-the-spec-engine @bazel
Feature: The specs of Alondra's engine become a Probata project
  "alondra spec migrate" rewrites the specs of Alondra's own engine, in the working tree, as a
  project Probata reads. The ".feature" files stay Gherkin and keep their ids: each scenario gets
  the tag of what runs the suite whose tests mark it, a judged scenario gets a judgment tag with
  its criteria, a reserved scenario leaves, and a scenario Probata would read differently (two
  actions, no action, a check before its action, a doc string, "[[" or a placeholder that is not a
  column) is rewritten and reported. The text of a doc string stays, one step per line; when a
  line cannot be kept exactly, nothing is migrated and the scenario is named. Each "boundary.toml"
  becomes the TOML of its component, each decision an ADR of the component that cites it most, each
  test mark names the new rule, and each file one component claims gets an
  "implements:" line. A judgment carries to Probata's ledger only when it is valid, met and looked
  at what the new judgment looks at. It starts only from specs with nothing left to validate, unless
  it converts a branch, writes no commit, and leaves a report of where everything went.

  Background:
    Given a checkout with the components "billing", "shop" and "legacy", where "legacy" owns the rest and its suite runs "bazelisk test //..."
    And "billing" owns "crates/billing/**", reads "crates/money/**" and has a public surface
    And "shop" reads "crates/money/**" and "crates/catalog/**" and depends on "billing"
    And the decision "hold-payments" is cited by two specs of "billing" and by the spec of "shop"

  @id:reads-in-probata
  Scenario: The migrated specs read in Probata without errors
    When the checkout is migrated
    Then Probata reads the migrated specs with no error

  @id:two-actions-two-rules
  Scenario: A scenario with two actions becomes two rules its test cites
    Given the scenario "twice" refunds an order, checks it, then refunds it again and checks the refusal
    When the checkout is migrated
    Then "twice" becomes the rules "twice" and "twice-2", and "twice-2" starts from the steps of "twice" as context
    And the test that marked "twice" cites both rules
    And the report lists the split

  @id:reserved-leaves
  Scenario: A reserved scenario leaves the spec and is reported
    Given the scenario "hidden-case" is tagged "@reserved"
    When the checkout is migrated
    Then the spec has no rule "hidden-case"
    And the report lists "billing.refunds/hidden-case" among the reserved scenarios removed

  @id:judged-method
  Scenario: A judged scenario takes a judgment tag with its criteria
    Given the scenario "looks-right" is tagged "@judged" and its Then step is "its receipt names the order and the amount"
    When the checkout is migrated
    Then "looks-right" is tagged "@agent" with the line "Criteria: its receipt names the order and the amount"
    And "specs/probata.toml" says nothing of judgments, which need no declaration

  @id:decision-to-most-cited
  Scenario: A decision goes to the component that cites it most and the others depend on it
    When the checkout is migrated
    Then "specs/billing/adr/hold-payments.md" holds the decision with its title and the component "billing", and "docs/decisions/hold-payments.md" is gone
    And the spec of "shop" cites "@decision:billing/hold-payments" and "shop" depends on "billing"

  @id:uncited-decision-follows-successor
  Scenario: A decision nobody cites goes with the decision that supersedes it
    Given the decision "pay-on-order", cited by no spec, is superseded by "hold-payments"
    When the checkout is migrated
    Then "specs/billing/adr/pay-on-order.md" holds its title and its text with the component "billing"
    And the ADR of "hold-payments" says it supersedes "pay-on-order"

  @id:decision-without-component
  Scenario: A decision with no component to go to stays where it was and is reported
    Given no component owns the rest and the decision "use-cents" is cited by no spec and superseded by none
    When the checkout is migrated
    Then "docs/decisions/use-cents.md" is still there and no ADR is written for it
    And the report lists "use-cents" with why it was left

  @id:decision-named-like-a-rule
  Scenario: A decision named like a rule of its component is renamed
    Given the decision "cart" is cited only by the spec "shop.cart"
    When the checkout is migrated
    Then its ADR is "specs/shop/adr/cart-decision.md" and the spec cites "@decision:cart-decision"
    And the report says "cart" was renamed "cart-decision"

  @id:marks-name-rule-and-method
  Scenario: Test marks name the rule alone
    Given the test "crates/shop/tests/cart.rs" carries "// spec: shop.cart/pay" and belongs to the suite "unit" of "shop"
    When the checkout is migrated
    Then it carries "// spec: shop/cart/pay"

  Scenario: Each scenario takes the tag of what runs its tests
    Given the scenario "pay" is marked by a test of the suite "unit" of "shop", which runs "//crates/shop:shop_test"
    And the scenario "runs-every-test" is marked by a test of the suite "all-tests" of "legacy", which runs "//..."
    When the checkout is migrated
    Then the runner tag of "pay" is "@bazel" alone and the one of "runs-every-test" is "@all-tests" alone

  @id:implements-lines
  Scenario: Each file one component claims says so and a shared file stays with the rest
    When the checkout is migrated
    Then "crates/billing/src/lib.rs" starts with "// implements: billing" and "crates/billing/BUILD.bazel" with "# implements: billing"
    And "crates/money/src/lib.rs", read by "billing" and "shop" and owned by none, carries no "implements:" line and is reported as shared
    And "crates/billing/receipt.png", which takes no comment, is reported without a mark

  @id:settings-and-ledger
  Scenario: The settings turn Probata on and the ledger and the boundaries leave
    When the checkout is migrated
    Then "alondra.toml" has "engine = 'probata'" under "[specs]" and no "[decisions]" table
    And no file is left under "specs/ledger/"
    And the "boundary.toml" of "shop" and of "legacy" are gone, their components' TOML being "specs/shop/cart.toml" and "specs/legacy/all-tests.toml", and "specs/billing/boundary.toml" is the TOML of "billing" beside its "boundary.feature"

  @id:given-as-action
  Scenario: A scenario without an action takes its last Given as the action
    Given the scenario "no-action" has the steps "Given a paid order", "And the order was refunded" and "Then the order is closed"
    When the checkout is migrated
    Then the rule "no-action" reads "Given a paid order", "When the order was refunded" and "Then the order is closed"
    And the report lists the edit "its last Given is the action: And the order was refunded"

  @id:check-first-own-rule
  Scenario: A check before the action is a rule of its own
    Given the scenario "check-first" has a Then before its When
    When the checkout is migrated
    Then the check before the action is the rule "check-first" and the rest the rule "check-first-2"

  @id:unread-text-rewritten
  Scenario: What Probata does not read is rewritten and reported
    Given the outline "ledger-text" names "adequate" in double square brackets and a placeholder "<A>" that is not a column of its examples
    When the checkout is migrated
    Then each double bracket is written with a space between its two brackets and "<A>" reads "{A}"
    And the report lists the line it rewrote

  @id:doc-string-kept
  Scenario: The text of a doc string stays as one step per line
    Given the step "Then the receipt is" of the scenario "printed" has a doc string whose lines are "Refund: 30 EUR", an empty line and "  Paid: 50 EUR", indented 2 more than the first
    When the checkout is migrated
    Then the steps after "Then the receipt is" read "And line 1 is `Refund: 30 EUR`", "And line 2 is empty" and "And line 3 is `  Paid: 50 EUR`", in that order
    And the report lists the doc string of "billing.oddities/printed" as written in 3 steps

  @id:judged-doc-string-in-criteria
  Scenario: The criteria of a judged scenario hold the text of its doc string
    Given the scenario "looks-right" is tagged "@judged" and its Then step has a doc string of the line "Refund: 30 EUR"
    When the checkout is migrated
    Then its criteria are the text of its Then step and "line 1 is `Refund: 30 EUR`"

  @id:doc-string-not-convertible
  Scenario Outline: A doc string that cannot be kept exactly stops the migration
    Given a checkout where <where>
    When "<command>" runs in it
    Then it ends with 1 and prints the file, the line and "<name>" with why its doc string cannot be converted
    And every file of the checkout keeps its bytes

    Examples:
      | where                                                                                      | command                        | name                     |
      | the doc string of the scenario "printed" holds a name in double square brackets            | alondra spec migrate --branch  | billing.oddities/printed |
      | the doc string of the scenario "printed" holds a name in double square brackets            | alondra spec migrate --dry-run | billing.oddities/printed |
      | the doc string of the outline "printed" holds "<A>", which is not a column of its examples | alondra spec migrate --branch  | billing.oddities/printed |
      | the Background of "billing.oddities" has a step with a doc string                          | alondra spec migrate --branch  | billing.oddities         |

  @id:valid-capture-judgment-carries
  Scenario: Only a valid met judgment of a capture keeps its verdict
    Given the capture scenario "printed-receipt" was judged met on its current capture, "emailed-receipt" was never judged and "looks-right" was judged met by an agent
    When the judgments to carry are computed
    Then only "printed-receipt" carries, to "billing/shots/printed-receipt" as a judgment of a "capture"
    And "emailed-receipt" is left as "never judged" and "looks-right" because Probata's judgment also reads the code

  @id:changed-capture-not-carried
  Scenario: A judgment whose capture changed since is not carried
    Given the capture scenario "printed-receipt" was judged met and its capture changed after
    When the judgments to carry are computed
    Then nothing carries and "printed-receipt" is left as stale

  @id:dry-run
  Scenario: A dry run reports the migration and writes nothing
    When "alondra spec migrate --dry-run" runs in the checkout
    Then it ends with 0 and prints what Probata found in the migrated specs
    And every file of the checkout keeps its bytes

  @id:waits-for-clean-specs
  Scenario: The migration waits for specs with nothing left to validate
    Given the checkout has validations left
    When "alondra spec migrate" runs in it
    Then it ends with 1 and "alondra.toml" keeps its bytes

  @id:branch
  Scenario: A branch with validations left is converted and they stay pending
    Given the checkout has validations left
    When "alondra spec migrate --branch" runs in it
    Then it ends with 0 and prints how many validations were pending
    And "alondra.toml" turns Probata on and the ledger files are gone

  @id:writes-no-commit
  Scenario Outline: The migration leaves its changes without a commit
    Given the checkout is a git repository with everything committed at "c1" and <left>
    When "<command>" runs in it
    Then it ends with 0 and the current branch is still at "c1"
    And git lists "alondra.toml" as changed and not committed

    Examples:
      | left                    | command                       |
      | nothing left to validate | alondra spec migrate          |
      | validations left        | alondra spec migrate --branch |

  @id:suite-targets
  Scenario: Each marked test runs the targets its suite ran
    Given the suite "unit" of "shop" runs "//crates/shop:shop_test" and claims "crates/shop/tests/*.rs"
    When the checkout is migrated
    Then "[runner.bazel]" in "specs/probata.toml" has the row "crates/shop/tests/cart.rs" to "//crates/shop:shop_test"
    And it has the longest time limit of those suites, and "[runner.all-tests]" the 240 minutes of the suite of "legacy"
    And no row names a test of the suite that runs every test

  @id:suite-targets-not-carried
  Scenario: A target pattern or a test flag of a suite is reported
    Given the suite "unit" of "shop" runs "//crates/shop/..." with "--test_arg=cart"
    When the checkout is migrated
    Then the report lists the suite "shop/unit" with "//crates/shop/..." as a pattern and "--test_arg=cart" as a flag it could not carry

  @id:installs-extensions
  Scenario: The migration installs the extensions its tests use and keeps the project's own
    Given the checkout has its own "extensions/all-tests/extension.json" and no "extensions/bazel"
    When the checkout is migrated
    Then it writes the extension "extensions/bazel" with "probata-bazel" executable
    And "extensions/all-tests/extension.json" keeps its bytes and the report lists only "extensions/bazel" as installed
