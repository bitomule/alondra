@spec:edit-notice.notice-memory
@bazel
Feature: Making a notice takes little memory
  Agents change files all the time, and each change may read the specs to say which rules the file
  has. Many of those readings happen at once, so each one has to be small.

  Scenario: The notice of a file of a large project allocates at most 80 MB at once
    Given a project with 3,000 rules whose ledger holds 40 MB in 4,500 files, in the clone and in "origin"
    When an agent changes a file that one component covers
    Then the most the service holds allocated while it makes the notice is at most 80 MB (83,886,080 bytes) above what it held before
