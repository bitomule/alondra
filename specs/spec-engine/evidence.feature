@spec:spec-engine.evidence
@decision:evidence-reads-from-the-component-folder-or-the-root
Feature: An evidence pattern names files from the component's folder or from the root
  The pattern of "@evidence:" names the committed captures a judged scenario looks at.
  A path matches it when the pattern matches the path from the root of the repository, or
  when the path lies in the folder of the scenario's component and the pattern matches the
  rest of the path after that folder. Captures kept next to their spec are written as
  "captures/*.png", and patterns written from the root keep working as they are.

  @id:matches-inside-the-component-folder
  Scenario: A pattern written from the folder of the component
    Given the component "billing" whose feature files lie in "specs/billing"
    And a scenario of it tagged "@judged:capture @evidence:captures/*.png"
    And the committed files "specs/billing/captures/sheet.png" and "specs/billing/captures/empty.png"
    When the project is read
    Then it reads with no problem
    And the scenario's evidence is "specs/billing/captures/empty.png" and "specs/billing/captures/sheet.png"

  @id:matches-from-the-root
  Scenario: A pattern written from the root keeps its meaning
    Given a scenario of the component "billing" tagged "@judged:capture @evidence:apple/Snapshots/sheet*.png"
    And the committed file "apple/Snapshots/sheet-dark.png"
    When the project is read
    Then the scenario's evidence is "apple/Snapshots/sheet-dark.png"

  @id:both-places-are-one-list
  Scenario: Files matched from both places form one list
    Given a scenario of the component "billing" tagged "@judged:capture @evidence:captures/*.png"
    And the committed files "captures/root.png" and "specs/billing/captures/sheet.png"
    When the project is read
    Then the scenario's evidence is "captures/root.png" and "specs/billing/captures/sheet.png", each listed once and in that order

  @id:other-component-folder-does-not-match
  Scenario: The folder of another component is not read
    Given a scenario of the component "billing" tagged "@judged:capture @evidence:captures/*.png"
    And the committed file "specs/ledger/captures/sheet.png"
    When the project is read
    Then the scenario's evidence is empty
    And "specs/ledger/captures/sheet.png" is reported as "uncited_part" when no tag nor pattern of "ledger" cites it

  @id:captures-next-to-the-spec-are-cited
  Scenario: Captures kept next to their spec are not uncited parts
    Given the component "billing" with the committed file "specs/billing/captures/sheet.png"
    And a scenario of it tagged "@judged:capture @evidence:captures/*.png"
    When the project is read
    Then no problem "uncited_part" is reported for "specs/billing/captures/sheet.png"

  @id:fingerprint-follows-the-folder-capture
  Scenario: Replacing a capture kept next to its spec asks for the judgment again
    Given a scenario of the component "billing" tagged "@judged:capture @evidence:captures/*.png"
    And the committed file "specs/billing/captures/sheet.png"
    When the bytes of "specs/billing/captures/sheet.png" change
    Then the judgment fingerprint of that scenario changes
    And the judgment fingerprint of a scenario of "billing" with no "@evidence:" pattern stays the same
