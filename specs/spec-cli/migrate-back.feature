@spec:spec-cli.migrate-back
@decision:probata-is-the-spec-engine @bazel
Feature: Going back to Alondra's engine after a migration
  "alondra spec migrate --back <commit>" undoes the migration that commit made, in the working
  tree. It migrates the parent of that commit again to know what
  the migration wrote: a file nobody changed since gets its bytes from before the migration, and a
  file the migration created leaves. A spec changed since gets its unchanged scenarios back as they
  were, and what changed after the migration is converted to the old form: runner tags out,
  judgment tags as "@judged", decisions named without their component, test marks in the old form and "implements:" lines out.
  An ADR goes back among the decisions with its name before the migration and the text it has now.
  What it converted is listed.

  Background:
    Given a checkout with the components "billing", "shop" and "legacy" migrated to Probata

  @id:unchanged-bytes-back
  Scenario: Going back from an unchanged migration gives every file its bytes again
    Given nothing changed since the migration
    When the migration is undone
    Then every file of the checkout has the bytes it had before the migration and no file is left over

  @id:later-rule-old-form
  Scenario: A rule written after the migration goes back to the old form
    Given the rule "late" tagged "@bazel" was added to "specs/billing/refunds.feature" after the migration, with a test marked "// spec: billing/refunds/late"
    When the migration is undone
    Then "specs/billing/refunds.feature" is its text before the migration followed by the scenario "late" tagged only "@id:late"
    And the test is marked "// spec: billing.refunds/late"
    And the report lists "late" as converted

  @id:later-judged-rule-old-form
  Scenario: A judged rule written after the migration goes back to the old form
    Given the rule "neat" tagged "@agent", with a "Criteria:" line, was added to "specs/billing/refunds.feature" after the migration
    When the migration is undone
    Then the scenario "neat" is tagged "@id:neat" and "@judged", with no "@agent" tag and no "Criteria:" line
    And the report lists "neat" as converted

  @id:later-decision-back
  Scenario: A decision written after the migration goes back among the decisions
    Given the ADR "specs/shop/adr/pay-once.md" was written after the migration
    When the migration is undone
    Then "docs/decisions/pay-once.md" holds it with the status accepted and the date of today, and the ADR is gone

  @id:marks-back
  Scenario: Marks go back to the old form and implements lines leave
    Given a file carries "// implements: billing" and "// spec: billing/refunds/twice" and "// spec: billing/refunds/twice-2"
    When its marks are taken back
    Then it carries "// spec: billing.refunds/twice" and no "implements:" line

  @id:renamed-decision-back
  Scenario: A renamed decision goes back with its name and its later text
    Given the decision "cart" was migrated as "specs/shop/adr/cart-decision.md"
    And after the migration a rule was added to the spec of "shop" and a paragraph to that ADR
    When the migration is undone
    Then the spec of "shop" cites "@decision:cart" again
    And "docs/decisions/cart.md" has its whole header from before the migration, with its date, and ends with the new paragraph
    And no file "cart-decision.md" is left
