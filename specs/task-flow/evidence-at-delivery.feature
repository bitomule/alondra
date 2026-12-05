@spec:task-flow.evidence-at-delivery
@decision:approved-evidence-is-not-a-spec-change
Feature: Captures named by an approved evidence pattern do not hold back the delivery
  A final delivery is refused with "specs_differ" when the branch changes a file under the
  specs folder without the user's approval. Captures that a judged scenario names with
  "@evidence:" are the evidence of its judgment, not a spec: an image that an approved
  pattern matches may be added, replaced or removed without the user approving it again.
  Only images are exempt (".png", ".jpg" and ".jpeg"), only through a pattern the user
  approved, and never a feature file, a boundary, the settings, a decision, a reference page
  or an image a spec cites as a mockup or a diagram. A pattern is approved when the feature
  file that declares it is held by the branch as the user approved it for the task, or as the
  base branch holds it. A pattern matches from the component's folder or from the root, as
  "spec-engine.evidence" says.

  @id:matching-capture-is-exempt
  Scenario: A capture an approved pattern matches is delivered
    Given a task whose approved spec "specs/billing/refunds.feature" has a scenario tagged "@judged:capture @evidence:captures/*.png"
    And its branch adds "specs/billing/captures/sheet.png" and "specs/billing/captures/empty.png"
    When its agent presents its final result
    Then the result is not refused with "specs_differ"

  @id:root-pattern-is-exempt
  Scenario: A pattern written from the root exempts the same captures
    Given a task whose approved spec "specs/billing/refunds.feature" has a scenario tagged "@judged:capture @evidence:specs/billing/captures/*.png"
    And its branch adds "specs/billing/captures/sheet.png"
    When its agent presents its final result
    Then the result is not refused with "specs_differ"

  @id:base-pattern-is-exempt
  Scenario: A pattern the base branch already holds exempts its captures
    Given the base branch holds "specs/billing/refunds.feature" with a scenario tagged "@judged:capture @evidence:captures/*.png"
    And a task whose branch leaves that file as the base holds it and replaces the bytes of "specs/billing/captures/sheet.png"
    When its agent presents its final result
    Then the result is not refused with "specs_differ"

  @id:unmatched-image-is-refused
  Scenario: An image no evidence pattern matches is still refused
    Given a task whose approved spec "specs/billing/refunds.feature" has a scenario tagged "@judged:capture @evidence:captures/*.png"
    And its branch adds "specs/billing/notes/sketch.png"
    When its agent presents its final result
    Then the result is refused with "specs_differ" naming "specs/billing/notes/sketch.png"

  @id:unapproved-pattern-exempts-nothing
  Scenario: A pattern the user did not approve exempts nothing
    Given the base branch holds "specs/billing/refunds.feature" with no "@evidence:" pattern
    And a task without approved specs whose branch adds "@evidence:captures/*.png" to a scenario of that file and adds "specs/billing/captures/sheet.png"
    When its agent presents its final result
    Then the result is refused with "specs_differ" naming "specs/billing/refunds.feature" and "specs/billing/captures/sheet.png"

  @id:spec-files-never-exempt
  Scenario Outline: A spec file a pattern reaches is still refused
    Given a task whose approved spec "specs/billing/refunds.feature" has a scenario tagged "@judged:capture @evidence:<pattern>"
    And its branch changes "<path>" without the user's approval
    When its agent presents its final result
    Then the result is refused with "specs_differ" naming "<path>"

    Examples:
      | pattern     | path                                    |
      | **          | specs/billing/other.feature             |
      | **          | specs/billing/boundary.toml             |
      | captures/** | specs/billing/captures/notes.feature    |
      | *           | alondra.toml                            |
      | **          | docs/decisions/keep-ledger.md           |

  @id:mockup-never-exempt
  Scenario: An image a spec cites as a mockup is still refused
    Given a task whose approved spec "specs/billing/refunds.feature" has a scenario tagged "@judged:capture @evidence:captures/*.png"
    And a scenario of it tagged "@mockup:captures/sheet.png"
    And its branch replaces the bytes of "specs/billing/captures/sheet.png" without the user's approval
    When its agent presents its final result
    Then the result is refused with "specs_differ" naming "specs/billing/captures/sheet.png"

  @id:approved-image-keeps-its-bytes
  Scenario: An image the user approved for the task is compared as approved
    Given a task whose approved specs hold "specs/billing/captures/sheet.png" with some bytes
    And "specs/billing/refunds.feature" has a scenario tagged "@judged:capture @evidence:captures/*.png"
    And its branch holds other bytes in "specs/billing/captures/sheet.png"
    When its agent presents its final result
    Then the result is refused with "specs_differ" naming "specs/billing/captures/sheet.png"
