@spec:spec-cli.same-commands
Feature: alondra-spec and alondra spec are the same commands
  "alondra-spec" is the "alondra spec" commands alone, for a continuous integration run that needs
  nothing else of Alondra. Both run the same code, so for the same repository they print the same
  report and end with the same exit code.

  @id:validate-gives-the-same-report @unit
  Scenario Outline: The same report and exit code from both commands
    Given a repository with specs where <state>
    When "alondra-spec validate" and "alondra spec validate" run in it
    Then both print the same report, byte for byte
    And both end with <code>

    Examples:
      | state                                                            | code |
      | every suite and judgment is recorded as valid                    | 0    |
      | the suite "billing/unit" is not recorded                         | 1    |
      | "specs/billing/boundary.toml" has a key the engine does not know | 2    |

  @unit
  Scenario Outline: Neither program records a judgment
    Given a repository with specs and a judgment left to validate
    When "<program> record billing.refunds/full --kind adequate --verdict met" runs in it
    Then it ends with 2 saying that the command "record" is unknown
    And the ledger is as it was

    Examples:
      | program      |
      | alondra spec |
      | alondra-spec |
