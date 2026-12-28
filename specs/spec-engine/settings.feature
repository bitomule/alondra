@spec:spec-engine-settings.settings
@decision:settings-in-one-committed-file
@decision:spec-cli/probata-is-the-spec-engine
Feature: A project turns specs on in one committed file
  `alondra.toml` at the root of the repository is the only source of the
  settings. A project without it works as before; a file that cannot be read
  is a problem, never "off".

  @id:absent-file-turns-everything-off @unit
  Scenario: A project without the file
    Given a project with no "alondra.toml"
    When the settings are read
    Then specs, decisions and reference are all disabled

  @id:defaults-apply @unit
  Scenario: A file that only enables specs
    Given an "alondra.toml" with "format = 1" and "[specs] enabled = true"
    When the settings are read
    Then specs are enabled and committed, in "specs"
    And decisions are disabled, in "docs/decisions"
    And reference is disabled, in "docs/reference"

  @id:reads-every-setting @unit
  Scenario: A file that sets everything
    Given an "alondra.toml" that sets specs to "product/specs" not committed, decisions to "adr" and reference to "handbook", all enabled
    When the settings are read
    Then every value is the one written in the file

  @id:unknown-key-is-a-problem @unit
  Scenario: A key the engine does not know
    Given an "alondra.toml" whose "[specs]" table has "enable = true"
    When the settings are read
    Then reading fails with "invalid_settings" naming "alondra.toml" and the line of that key

  @id:broken-toml-is-a-problem @unit
  Scenario: A file that is not valid TOML
    Given an "alondra.toml" with an unclosed table header
    When the settings are read
    Then reading fails with "invalid_settings" naming "alondra.toml"

  @id:folder-outside-repository-is-a-problem @unit
  Scenario Outline: A folder that leaves the repository
    Given an "alondra.toml" whose <table> folder is "<folder>"
    When the settings are read
    Then reading fails with "path_outside_repository" naming "alondra.toml" and the line of that "dir"

    Examples:
      | table     | folder      |
      | specs     | ../specs    |
      | specs     | /etc/specs  |
      | specs     | specs/../.. |
      | decisions | ../adr      |

  @id:oversized-settings-are-a-problem @unit
  Scenario: Settings beyond the size limit
    Given an "alondra.toml" of 65536 bytes, and another of 65537 bytes
    When the settings are read
    Then the first reads and the second fails with "too_large" naming "alondra.toml"

  @id:unsupported-format-is-a-problem @unit
  Scenario: A format number newer than the engine
    Given an "alondra.toml" with "format = 3"
    When the settings are read
    Then reading fails with "unsupported_format" naming "alondra.toml"

  @id:format-2-is-read @unit
  Scenario: A file of format 2
    Given an "alondra.toml" with "format = 2" and "[specs] enabled = true"
    When the settings are read
    Then they read with format 2 and specs enabled

  @id:disabled-project-loads-empty @unit
  Scenario: A disabled project has nothing to validate
    Given a project with feature files and no "alondra.toml"
    When the project is loaded and reported
    Then the report is "clean" and lists nothing

  @id:markers-without-specs-when-not-committed @unit
  Scenario: Specs kept outside the repository leave their markers behind
    Given a project whose settings say specs are not committed, with a component whose suite is recorded and no feature file
    And a test of that suite that carries a marker
    When the project is loaded and reported
    Then the marker is read and it is not a problem
    And the report is "clean"

  @id:engine-defaults-to-alondra @unit
  Scenario: A file that does not name an engine
    Given an "alondra.toml" with "format = 1" and "[specs] enabled = true"
    When the settings are read
    Then the engine of the specs is "alondra"

  @id:engine-is-read @unit
  Scenario Outline: A file that names the engine
    Given an "alondra.toml" with "format = 1" and a "[specs]" table with "enabled = true" and "engine = '<engine>'"
    When the settings are read
    Then the engine of the specs is "<engine>"

    Examples:
      | engine  |
      | alondra |
      | probata |

  @id:unknown-engine-is-a-problem @unit
  Scenario: An engine the settings do not know
    Given an "alondra.toml" whose "[specs]" table has "engine = 'cucumber'"
    When the settings are read
    Then reading fails with "invalid_settings" naming "alondra.toml" and the line of that key
