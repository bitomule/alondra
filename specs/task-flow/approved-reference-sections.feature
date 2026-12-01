@spec:task-flow.approved-reference-sections
@decision:an-approved-reference-page-is-compared-by-section
Feature: An approved reference page is compared section by section
  A task that approves a section of a reference page approves that section, not the rest of
  the page as it stood that day. When the default branch changes other sections of the same
  page and the task rebases onto it, the delivery holds the page as the default branch has it
  now plus the task's approved sections, and that is accepted without a new approval. What
  the task changed (sections added, edited or removed) must be exactly as approved; every
  other part of the page (the other sections, the text before the first section, and their
  order) must be exactly as on the base branch. Anything else is a change nobody approved.
  If the base branch already holds a section the task changed exactly as approved (or no
  longer holds one the task removed), as after the task's first pull request with the page
  merges or the task below a stacked task merges, that is no clash and the delivery is
  accepted. If the default branch changed the very section the task approved to something
  other than what was approved, the approved text was written over a version that is gone,
  so the delivery is refused and the section needs an amendment the user approves.

  @id:other-section-from-main
  Scenario: The base branch changed another section of the approved page
    Given a task whose approved specs change the section "billing.refunds-overview" of "docs/reference/billing.md"
    And the base branch has since changed the section "billing.invoices" and the page title of that page
    When the task's final delivery holds that page as the base branch has it with "billing.refunds-overview" as approved
    Then the delivery is not refused with "specs_differ"

  @id:approved-section-not-as-approved
  Scenario: A section the task changed differs from what was approved
    Given a task whose approved specs change the section "billing.refunds-overview" of "docs/reference/billing.md"
    When the task's final delivery holds "billing.refunds-overview" with one more line than approved
    Then the delivery is refused with "specs_differ"
    And the refusal names "docs/reference/billing.md" and the section "billing.refunds-overview"

  @id:unapproved-change-elsewhere-on-the-page
  Scenario: The task changed a section of the approved page that it did not propose
    Given a task whose approved specs change the section "billing.refunds-overview" of "docs/reference/billing.md"
    When the task's final delivery also holds the section "billing.invoices" unlike the base branch
    Then the delivery is refused with "specs_differ"
    And the refusal names "docs/reference/billing.md" and the section "billing.invoices"

  @id:removed-and-added-sections
  Scenario: Sections the task removed or added are held as approved
    Given a task whose approved specs remove the section "billing.credits" and add the section "billing.disputes" to "docs/reference/billing.md"
    And the base branch has since changed the section "billing.invoices" of that page
    When the task's final delivery holds that page as the base branch has it without "billing.credits" and with "billing.disputes" where it was approved
    Then the delivery is not refused with "specs_differ"

  @id:same-section-already-as-approved-on-main
  Scenario: The base branch already holds the section the task approved, exactly as approved
    Given a task whose approved specs change the section "billing.refunds-overview" of "docs/reference/billing.md"
    And the base branch has since come to hold "billing.refunds-overview" exactly as approved
    When the task's final delivery holds "billing.refunds-overview" as approved
    Then the delivery is not refused with "specs_differ"

  @id:removed-section-already-gone-on-main
  Scenario: The base branch no longer holds a section the task removed
    Given a task whose approved specs remove the section "billing.credits" of "docs/reference/billing.md"
    And the base branch has since stopped holding "billing.credits" too
    When the task's final delivery holds that page as the base branch has it
    Then the delivery is not refused with "specs_differ"

  @id:same-section-changed-on-main
  Scenario: The base branch changed the section the task approved
    Given a task whose approved specs change the section "billing.refunds-overview" of "docs/reference/billing.md"
    And the base branch has since changed "billing.refunds-overview" to text other than what was approved
    When the task's final delivery holds "billing.refunds-overview" as approved
    Then the delivery is refused with "specs_differ"
    And the refusal names "docs/reference/billing.md" and the section "billing.refunds-overview"
    And the refusal says the base branch changed that section since it was approved and that a change of specs approves it again
