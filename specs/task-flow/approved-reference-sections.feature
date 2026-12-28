@spec:approved-specs.approved-reference-sections
@decision:an-approved-spec-change-is-compared-by-its-lines
Feature: An approved spec file is compared by the change the task makes to it
  A task that approves a change to a spec file approves that change, not the rest of the file
  as it stood that day. Alondra keeps what each approved file held before the proposal and, at
  delivery, merges it the way git merges text with what the user approved and with what the
  base branch holds now. A clean merge gives the only text a delivery that carries the change may
  hold: the base branch's file with the task's approved change over it, and that is accepted
  without a new approval, however many times the task brings the base branch in. The base branch
  already holding the approved change, or already lacking what the task removed, is a clean merge
  too. A clash, the base branch having changed the approved lines to something else, is refused
  and asks the user again with a change of specs. A delivered file that differs both from the
  merge's result and from the file its base has holds a change nobody approved and is refused;
  one exactly as its base has it does not carry the change, and
  "task-flow.approved-specs-across-prs" says when it is asked for. The rule is the same for every
  kind of spec file: feature files, boundaries, decisions, settings and reference pages, and for
  every commit the delivery reads: the worktree's and the commit of each pull request it carries.

  @id:other-lines-from-main @unit
  Scenario: The base branch changed other lines of an approved boundary
    Given a task whose approved specs add the line "crates/billing/src/refunds.rs" to the owns list of "specs/billing/boundary.toml"
    And the base branch has since added the line "docs/billing.md" to the inputs list of that file
    When the task's final delivery holds that file as the base branch has it with "crates/billing/src/refunds.rs" added as approved
    Then the delivery is not refused with "specs_differ"
    And no change of specs is asked of the user

  @id:bringing-main-in-twice @unit
  Scenario: Bringing the base branch in twice asks for no new approval
    Given a task whose approved specs add the line "crates/billing/src/refunds.rs" to the owns list of "specs/billing/boundary.toml"
    And the task brought in the base branch after it added the line "docs/billing.md" to the inputs list of that file
    And its delivery was not refused with "specs_differ"
    And the base branch has since added the line "docs/invoices.md" to the inputs list of that file
    When the task brings the base branch in again and its final delivery holds that file as the base branch has it with "crates/billing/src/refunds.rs" added as approved
    Then the delivery is not refused with "specs_differ"
    And no change of specs is asked of the user

  @id:approved-change-already-on-main @unit
  Scenario: The base branch already holds the approved change to a boundary
    Given a task whose approved specs add the line "crates/billing/src/refunds.rs" to the owns list of "specs/billing/boundary.toml"
    And the base branch has since come to hold that file exactly as approved
    When the task's final delivery holds that file as approved
    Then the delivery is not refused with "specs_differ"

  @id:same-lines-changed-on-main @unit
  Scenario: The base branch changed the boundary lines the task approved
    Given a task whose approved specs change the line "crates/billing/src/refunds.rs" of "specs/billing/boundary.toml" to "crates/billing/src/refunds/mod.rs"
    And the base branch has since changed that line to "crates/billing/src/refund.rs"
    When the task's final delivery holds that file with the line as approved
    Then the delivery is refused with "specs_differ"
    And the refusal names "specs/billing/boundary.toml" and that line
    And the refusal says the base branch changed those lines since they were approved and that a change of specs approves them again

  @id:unapproved-change-by-the-task @unit
  Scenario: The task changed lines of an approved boundary that nobody approved
    Given a task whose approved specs add the line "crates/billing/src/refunds.rs" to the owns list of "specs/billing/boundary.toml"
    When the task's final delivery also holds the line "crates/billing/src/credits.rs" in that list
    Then the delivery is refused with "specs_differ"
    And the refusal names "specs/billing/boundary.toml" and the line "crates/billing/src/credits.rs"

  @id:removed-file-changed-on-main @unit
  Scenario: The base branch changed a spec file the task removes
    Given a task whose approved specs remove "specs/billing/credits.feature"
    And the base branch has since changed that file
    When the task's final delivery does not hold that file
    Then the delivery is refused with "specs_differ"
    And the refusal names "specs/billing/credits.feature"

  @id:removed-file-already-gone-on-main @unit
  Scenario: The base branch already removed a spec file the task removes
    Given a task whose approved specs remove "specs/billing/credits.feature"
    And the base branch has since removed that file too
    When the task's final delivery does not hold that file
    Then the delivery is not refused with "specs_differ"

  @id:other-section-from-main @unit
  Scenario: The base branch changed another section of an approved reference page
    Given a task whose approved specs change the section "billing.refunds-overview" of "docs/reference/billing.md"
    And the base branch has since changed the section "billing.invoices" and the page title of that page
    When the task's final delivery holds that page as the base branch has it with "billing.refunds-overview" as approved
    Then the delivery is not refused with "specs_differ"

  @id:approved-section-not-as-approved @unit
  Scenario: A section the task changed differs from what was approved
    Given a task whose approved specs change the section "billing.refunds-overview" of "docs/reference/billing.md"
    When the task's final delivery holds "billing.refunds-overview" with one more line than approved
    Then the delivery is refused with "specs_differ"
    And the refusal names "docs/reference/billing.md" and that line

  @id:unapproved-change-elsewhere-on-the-page @unit
  Scenario: The task changed a section of the approved page that it did not propose
    Given a task whose approved specs change the section "billing.refunds-overview" of "docs/reference/billing.md"
    When the task's final delivery also holds the section "billing.invoices" unlike the base branch
    Then the delivery is refused with "specs_differ"
    And the refusal names "docs/reference/billing.md" and the lines of "billing.invoices" that differ

  @id:removed-and-added-sections @unit
  Scenario: Sections the task removed or added are held as approved
    Given a task whose approved specs remove the section "billing.credits" and add the section "billing.disputes" to "docs/reference/billing.md"
    And the base branch has since changed the section "billing.invoices" of that page
    When the task's final delivery holds that page as the base branch has it without "billing.credits" and with "billing.disputes" where it was approved
    Then the delivery is not refused with "specs_differ"

  @id:same-section-already-as-approved-on-main @unit
  Scenario: The base branch already holds the section the task approved, exactly as approved
    Given a task whose approved specs change the section "billing.refunds-overview" of "docs/reference/billing.md"
    And the base branch has since come to hold "billing.refunds-overview" exactly as approved
    When the task's final delivery holds "billing.refunds-overview" as approved
    Then the delivery is not refused with "specs_differ"

  @id:removed-section-already-gone-on-main @unit
  Scenario: The base branch no longer holds a section the task removed
    Given a task whose approved specs remove the section "billing.credits" of "docs/reference/billing.md"
    And the base branch has since stopped holding "billing.credits" too
    When the task's final delivery holds that page as the base branch has it
    Then the delivery is not refused with "specs_differ"

  @id:same-section-changed-on-main @unit
  Scenario: The base branch changed the section the task approved
    Given a task whose approved specs change the section "billing.refunds-overview" of "docs/reference/billing.md"
    And the base branch has since changed "billing.refunds-overview" to text other than what was approved
    When the task's final delivery holds "billing.refunds-overview" as approved
    Then the delivery is refused with "specs_differ"
    And the refusal names "docs/reference/billing.md" and the lines of "billing.refunds-overview" that clash
    And the refusal says the base branch changed those lines since they were approved and that a change of specs approves them again

  @id:pull-request-merged-main-cleanly @unit
  Scenario: The pull request's commit brought the base branch in with a clean merge
    Given a task whose approved specs add the line "crates/billing/src/refunds.rs" to the owns list of "specs/billing/boundary.toml"
    And the base branch has since added the line "docs/billing.md" to the inputs list of that file
    And the task merged the base branch into the branch of its pull request without conflicts and changed nothing else in that file
    When the task presents that pull request as its final result
    Then the result is not refused with "specs_differ"
    And no change of specs is asked of the user

  @id:pull-request-edited-after-merge @unit
  Scenario: The pull request's commit edits an approved file after a clean merge
    Given a task whose approved specs add the line "crates/billing/src/refunds.rs" to the owns list of "specs/billing/boundary.toml"
    And the base branch has since added the line "docs/billing.md" to the inputs list of that file
    And the task merged the base branch into the branch of its pull request without conflicts
    And a later commit of that branch adds the line "crates/billing/src/credits.rs" to that file
    When the task presents that pull request as its final result
    Then the result is refused with "specs_differ"
    And the refusal names "specs/billing/boundary.toml"
