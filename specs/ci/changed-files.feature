@spec:ci.changed-files
@decision:spec-engine/every-changed-file-has-a-spec
Feature: The pull request check and a release ask for a spec in every changed file
  Alondra's delivery, the job "CI" and a release apply one rule through one command: every changed
  file is covered by a spec. The check of a pull request compares it with the commit of main it
  merges into. A release compares its commit with the previous release, so what reached main by any
  other way is seen too. The rule starts to count for releases at the commit that brought it: what
  main held before is not asked for until somebody changes it.

  @id:pull-request-compares-with-main @unit
  Scenario: The check compares a pull request with the main it merges into
    Given the steps of the job "CI"
    When they are read in order
    Then the checkout has "fetch-depth" 2, which brings the merge commit and its parents
    And the last step runs the built "alondra-spec" with the arguments "validate --base HEAD^1"

  @id:release-refuses-uncovered @unit
  Scenario: A release job refuses a changed file without a spec
    Given "alondra-spec validate" compared with the previous release lists the file "tools/report.py" as "uncovered"
    When "deploy/brew/ci-release.py 0.4.0" runs in GitHub Actions
    Then it exits 1 with "These changed files have no spec: tools/report.py" before building anything

  @id:local-release-refuses-uncovered @unit
  Scenario: A release prepared on the Mac refuses it too
    Given "alondra-spec validate" compared with the previous release lists the file "tools/report.py" as "uncovered"
    When "deploy/brew/release.sh 0.4.0 --prepare" runs
    Then it exits 1 with "These changed files have no spec: tools/report.py" before building what it ships

  @id:release-base @unit
  Scenario Outline: What a release compares with
    Given the last release tag before the commit is "alondra-v0.3.105" and the rule reached main <when>
    When a release asks what changed
    Then it compares with <base>

    Examples:
      | when             | base                             |
      | after that tag   | the commit that brought the rule |
      | before that tag  | the tag "alondra-v0.3.105"       |
