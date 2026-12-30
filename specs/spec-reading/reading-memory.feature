@spec:spec-reading.reading-memory
@decision:readings-of-specs-are-made-smaller @bazel
Feature: Reading a commit takes little memory
  Reading the specs of a commit used to hold the whole ledger of validations several times over to
  look at a few of its files. The service now holds only what the answer needs, so the readings of
  several tasks fit in it at once.

  Scenario: Reading a commit of a large project allocates at most 80 MB at once
    Given a project with 3,000 rules whose ledger holds 40 MB in 4,500 files, in the clone and in "origin"
    When the service reads its commit
    Then the most it holds allocated during the reading is at most 80 MB (83,886,080 bytes) above what it held before
