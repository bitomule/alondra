@spec:ci.build-files @bazel
Feature: BUILD files take sources by folder
  A filegroup takes its sources with glob() or a package's ":files", never one file at a time. A new
  source file then joins the group it belongs to without editing a BUILD file. A list of loose files
  needs an edit for every file a change adds, and it falls behind when nobody makes that edit. A
  test or a rule can still name the few files it reads: a fixture, a license, one entry point.

  @id:sources-by-folder
  Scenario: A filegroup that names its sources one by one fails the check
    Given a filegroup whose "srcs" names two or more source files by path
    When the BUILD files of the checkout are checked
    Then the check fails naming the package, the filegroup and the files
    And a filegroup that takes its files with glob(), with ":files" or with other targets passes
