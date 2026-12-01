@spec:task-flow.replaced-pr-record
Feature: A pull request registered again replaces its unreadable record
  Alondra may be unable to tell which pull request an address names, because its branch moved to
  a new head and a read found another one there; the task's record of that address cannot then be
  checked. Once the task registers the pull request at that address again, the new record stands
  for it: the unreadable one leaves the task's pull requests, so no delivery carries it or waits
  for it, and nothing is changed on GitHub.

  @id:old-record-leaves-the-task
  Scenario: Registering the same address again retires the unreadable record
    Given task "t" registered pull request 42 of "ana/lumo" at head "h1"
    And a read at that address named another pull request, so its record cannot be checked
    When the task registers pull request 42 of "ana/lumo" at head "h2"
    Then a new record "github.com/ana/lumo#42~2" is created at head "h2"
    And the first record is no longer one of the task's pull requests
    And the task's open pull requests are exactly "github.com/ana/lumo#42~2"
    And nothing is asked of GitHub

  @id:delivery-carries-only-the-new-record
  Scenario: A delivery of the task's pull requests carries only the new record
    Given task "t" registered pull request 42 of "ana/lumo" again at head "h2" after its first record could not be checked
    When the task presents its pull requests as its final result
    Then the delivery targets exactly "github.com/ana/lumo#42~2"
