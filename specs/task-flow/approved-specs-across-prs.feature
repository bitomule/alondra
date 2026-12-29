@spec:approved-specs.approved-specs-across-prs
@decision:an-approved-spec-change-is-compared-by-its-lines
Feature: An approved spec file is asked only of the pull request that carries it
  A task may split its work into several pull requests of its repository, or merge one and go on
  with another. Each approved spec file has to reach the base branch through one of them, not
  through all. So a commit may hold an approved file in two ways: with the approved change, as
  "task-flow.approved-reference-sections" compares it, or exactly as its own base has it, which
  means that pull request does not touch it. Anything else is a change nobody approved and is
  refused, naming the pull request that holds it.

  A file every delivered commit holds as its base is asked for only while its approval is still
  owed. It is not owed when a pull request of the task already merged it, when another pull
  request of the task carries it, open or closed, or when the approved change no longer applies
  over the base branch, because the approval was left without the lines it changed. It is owed,
  and the delivery is refused naming the file, when no pull request of the task carries it and it
  still applies. A task whose pull requests all ended, at least one of them merged, delivers a
  result without a pull request, and nothing approved is owed by the commit its worktree is at.

  Background:
    Given a task of repository "owner/app" whose approved specs add the line "crates/billing/src/refunds.rs" to "specs/billing/boundary.toml"

  @id:only-one-needs-the-file @unit
  Scenario: Two pull requests and only one carries the approved file
    Given the open pull request "owner/app#5" holds "specs/billing/boundary.toml" with the approved line
    And the open pull request "owner/app#6" holds that file as "main" has it
    When the task presents both pull requests as its final result
    Then the result is not refused with "specs_differ"

  @id:no-pull-request-carries-it @unit
  Scenario: No pull request carries an approved file that can still be applied
    Given the open pull requests "owner/app#5" and "owner/app#6" hold "specs/billing/boundary.toml" as "main" has it
    And the approved line still applies over the file "main" has
    And no other pull request of the task holds the approved line
    When the task presents both pull requests as its final result
    Then the result is refused with "specs_differ"
    And the refusal names "specs/billing/boundary.toml" and says that no pull request of the task carries it

  @id:merged-then-changed-on-main @unit
  Scenario: The approved file merged with an earlier pull request and main changed it afterwards
    Given the merged pull request "owner/app#5" held "specs/billing/boundary.toml" with the approved line
    And "main" has since changed that line to "crates/billing/src/refunds/mod.rs"
    And the open pull request "owner/app#6" holds that file as "main" has it
    When the task presents "owner/app#6" as its final result
    Then the result is not refused with "specs_differ"

  @id:result-without-pull-request @unit
  Scenario: A result without a pull request after the task's pull request merged
    Given the merged pull request "owner/app#5" is the only pull request of the task
    And the task's worktree is at the commit "main" is at, which holds "specs/billing/boundary.toml" without the approved line
    When the task presents a text as its final result
    Then the result is not refused with "specs_differ"

  @id:approval-without-object @unit
  Scenario: Main removed the lines the approved change was made to
    Given no pull request of the task merged
    And "main" has since removed the whole owns list of "specs/billing/boundary.toml"
    And the open pull request "owner/app#6" holds that file as "main" has it
    When the task presents "owner/app#6" as its final result
    Then the result is not refused with "specs_differ"

  @id:refusal-names-the-pull-request @unit
  Scenario: The refusal names the pull request whose file nobody approved
    Given the open pull request "owner/app#5" holds "specs/billing/boundary.toml" with the approved line
    And the open pull request "owner/app#6" holds that file with the line "crates/billing/src/credits.rs", which neither "main" nor the approved specs have
    When the task presents both pull requests as its final result
    Then the result is refused with "specs_differ"
    And the refusal names "specs/billing/boundary.toml" and "owner/app#6"
    And the refusal does not name "owner/app#5"
