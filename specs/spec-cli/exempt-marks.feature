@spec:spec-cli.exempt-marks
@decision:probata-is-the-spec-engine
Feature: An exempt file says nothing
  Probata reads no mark in a file a component exempts, for any component: the rule the mark names
  loses the file and its tests, and a change to the file reopens none of its checks. So in a Probata
  project the spec commands that read the specs refuse an exempt file that carries an
  "implements:" or a "spec:" mark, with one problem per file and exempting component that names all
  three. The file leaves "exempt" or loses the mark.

  Background:
    Given a git checkout whose "alondra.toml" has "format = 1" and a "[specs]" table with "enabled = true" and "engine = 'probata'"
    And "specs/probata.toml" declares the method "unit" and its runner
    And "specs/billing/billing.feature" is the component "billing" with the scenario "Refund what is left" tagged "@unit"
    And "specs/shipping/shipping.feature" is the component "shipping"

  @id:refused-with-file-component-and-rule @unit
  Scenario Outline: An exempt file that carries a mark is refused
    Given the component "<component>" exempts "<file>", which carries "<mark>"
    When "alondra spec validate --json" runs there
    Then it ends with 2 with "status" "unreadable"
    And its problems hold the code "exempt_mark" for "<file>" with the message "<file> is exempt in the component `<component>`, so its marks count for no component: billing/refund-what-is-left. Take it out of `exempt` or remove the mark"

    Examples:
      | component | file                  | mark                                             |
      | billing   | src/billing/legacy.rs | // implements: billing/refund-what-is-left       |
      | shipping  | src/billing/legacy.rs | // implements: billing/refund-what-is-left       |
      | billing   | tests/legacy_test.rs  | // spec: billing/refund-what-is-left [unit]      |

  @id:run-and-record-refuse-too @unit
  Scenario Outline: A command that writes the ledger refuses it too
    Given the component "shipping" exempts "src/billing/legacy.rs", which carries "// implements: billing/refund-what-is-left"
    When "alondra spec <command>" runs there
    Then it ends with 2 with the problem "exempt_mark" for "src/billing/legacy.rs"
    And nothing is recorded in "refs/probata/ledger"

    Examples:
      | command                                                                                                  |
      | run billing                                                                                              |
      | record billing/refund-what-is-left --kind adequate --verdict met --reasoning 'Read' --nearest-wrong 'None' |

  @id:exempt-file-without-marks @unit
  Scenario: An exempt file that carries no mark is left as it was
    Given the component "billing" exempts "docs/billing.md", which carries no mark
    When "alondra spec validate --json" runs there
    Then it ends with 1 and lists the check of "billing/refund-what-is-left" as "missing"
    And its report holds no problem "exempt_mark"
