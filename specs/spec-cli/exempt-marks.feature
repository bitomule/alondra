@spec:spec-cli.exempt-marks
@decision:probata-is-the-spec-engine @bazel
Feature: An exempt file says nothing
  Probata reads no mark in a file a component exempts, for any component: the rule the mark names
  loses the file and its tests, and a change to the file reopens none of its checks. So in a Probata
  project the spec commands that read the specs refuse an exempt file that carries an
  "implements:" or a "spec:" mark, with one problem per file and exempting component that names all
  three. The file leaves "exempt" or loses the mark.

  Background:
    Given a git checkout whose "alondra.toml" has "format = 1" and a "[specs]" table with "enabled = true" and "engine = 'probata'"
    And "specs/probata.toml" declares the runner "unit"
    And "specs/billing/billing.feature" is the component "billing" with the scenario "Refund what is left" tagged "@unit"
    And "specs/shipping/shipping.feature" is the component "shipping"

  @id:refused-with-file-component-and-rule
  Scenario Outline: An exempt file that carries a mark is refused
    Given the component "<component>" exempts "<file>", which carries "<mark>"
    When "alondra spec validate --json" runs there
    Then it ends with 2 with "status" "unreadable"
    And its problems hold the code "exempt_mark" for "<file>" with the message "<file> is exempt in the component `<component>`, so its marks count for no component: billing/refund-what-is-left. Take it out of `exempt` or remove the mark"

    Examples:
      | component | file                  | mark                                             |
      | billing   | src/billing/legacy.rs | // implements: billing/refund-what-is-left       |
      | shipping  | src/billing/legacy.rs | // implements: billing/refund-what-is-left       |
      | billing   | tests/legacy_test.rs  | // spec: billing/refund-what-is-left      |

  Scenario: A file gives one problem for each component that exempts it
    Given the components "billing" and "shipping" both exempt "src/billing/legacy.rs"
    And that file carries "// implements: billing/refund-what-is-left" and "// implements: shipping/label-carries-address"
    When "alondra spec validate --json" runs there
    Then it ends with 2 and its problems are exactly two, both "exempt_mark" for "src/billing/legacy.rs"
    And one names the component "billing" and the other "shipping", and each names "billing/refund-what-is-left, shipping/label-carries-address"

  @id:run-and-record-refuse-too
  Scenario Outline: What writes the ledger refuses it too
    Given the component "shipping" exempts "src/billing/legacy.rs", which carries "// implements: billing/refund-what-is-left"
    When <writer> there
    Then it answers with the problem "exempt_mark" for "src/billing/legacy.rs"
    And nothing is recorded in "refs/probata/ledger"

    Examples:
      | writer                                                               |
      | "alondra spec run billing" runs                                      |
      | record_validation writes a judgment of "billing/refund-what-is-left" |

  @id:exempt-file-without-marks
  Scenario: An exempt file that carries no mark is left as it was
    Given the component "billing" exempts "docs/billing.md", which carries no mark
    When "alondra spec validate --json" runs there
    Then it ends with 1 and lists the check of "billing/refund-what-is-left" as "missing"
    And its report holds no problem "exempt_mark"
