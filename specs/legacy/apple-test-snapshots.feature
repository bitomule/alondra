@spec:legacy.apple-test-snapshots
@decision:apple-test-snapshots-have-one-variant
Feature: Apple test snapshots keep one variant
  The reference images of the Apple snapshot tests (iPhone, Mac and Mermaid) are recorded in one
  variant only: English, light appearance, default text size. One snapshot covers a component and
  one covers each full view. No test records a dark, Spanish or larger-text reference, so every
  checkout carries a tenth of the images it carried before. The captures a pull request shows the
  user as evidence (light and dark, each changed language) are something else: they are made for
  the pull request description, never stored as test references, and this rule does not touch them.

  @id:only-light-references
  Scenario: Every reference image is the English light one
    Given the reference images tracked under "apple/Testing/Snapshots/Tests/__Snapshots__", "apple/Testing/MacSnapshots/Tests/__Snapshots__" and "apple/Mermaid/Snapshots/__Snapshots__"
    When the check of snapshot variants reads them
    Then every file name ends in ".light.png"
    And the check passes

  @id:other-variant-refused
  Scenario Outline: A reference in another variant fails the check
    Given a tracked reference image "apple/Testing/Snapshots/Tests/__Snapshots__/CardTests/test_card.<variant>.png"
    When the check of snapshot variants reads it
    Then the check fails and names "apple/Testing/Snapshots/Tests/__Snapshots__/CardTests/test_card.<variant>.png"
    And it says that test snapshots are recorded only in English, light, at the default text size

    Examples:
      | variant  |
      | dark     |
      | light_es |
      | dark_es  |
      | ax3      |
      | 1        |

  @id:pr-evidence-unchanged @judged
  Scenario: Pull request captures still show light, dark and every changed language
    Given "CONTRIBUTING.md" and ".github/pull_request_template.md"
    When their rules on captures are read
    Then a change to what the user sees still shows its captures in the pull request description in light and dark and in every changed language
    And they say those captures are not test references and are not committed under the snapshot folders
