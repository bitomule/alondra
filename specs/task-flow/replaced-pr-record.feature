@spec:pr-records.replaced-pr-record
Feature: A pull request registered again replaces its unreadable record
  Alondra may be unable to tell which pull request an address names, because its branch moved to
  a new head and a read found another one there; the task's record of that address cannot then be
  checked. Once the task registers the pull request at that address again, the new record stands
  for it: the unreadable one leaves the task's pull requests, so no delivery carries it or waits
  for it, and nothing is changed on GitHub. The same happens by itself, however the second record
  came to exist, as soon as the task holds a record of that address that GitHub confirmed. An
  unreadable record that GitHub once identified as a different pull request stays, and so does
  one whose pull request is closed or merged. A confirmed record that reached the address from
  another one, after its repository was renamed into it, is another pull request: the record that
  was there stays.

  @id:old-record-leaves-the-task @unit
  Scenario: Registering the same address again retires the unreadable record
    Given task "t" registered pull request 42 of "ana/lumo" at head "h1"
    And a read at that address named another pull request, so its record cannot be checked
    When the task registers pull request 42 of "ana/lumo" at head "h2"
    Then a new record "github.com/ana/lumo#42~2" is created at head "h2"
    And the first record is no longer one of the task's pull requests
    And the task's open pull requests are exactly "github.com/ana/lumo#42~2"
    And nothing is asked of GitHub

  @id:delivery-carries-only-the-new-record @unit
  Scenario: A delivery of the task's pull requests carries only the new record
    Given task "t" registered pull request 42 of "ana/lumo" again at head "h2" after its first record could not be checked
    When the task presents its pull requests as its final result
    Then the delivery targets exactly "github.com/ana/lumo#42~2"

  @id:confirmed-record-retires-the-unreadable-one @unit
  Scenario: A confirmed record Alondra added itself retires the unreadable one
    Given the record of pull request 42 of "ana/lumo" of task "t" at head "h1" cannot be checked
    And Alondra added the open pull request it found for the task as "github.com/ana/lumo#42~2" at head "h2"
    When a read at that address confirms "github.com/ana/lumo#42~2"
    Then the first record is no longer one of the task's pull requests
    And the task's open pull requests are exactly "github.com/ana/lumo#42~2"
    And the node of task "t" is told once to present its result again if the old record had refused it
    And nothing is asked of GitHub

  @id:stored-pair-is-retired-without-the-user @unit
  Scenario: A task already holding both records is repaired without anyone acting on it
    Given task "t" is stored with an unreadable record of pull request 42 of "ana/lumo" and a confirmed one "github.com/ana/lumo#42~2" at head "h2"
    When the task registers pull request 42 of "ana/lumo" at head "h2" again, which changes nothing of the confirmed record
    Then the unreadable record is no longer one of the task's pull requests
    And a final result of the task's pull requests targets exactly "github.com/ana/lumo#42~2"

  @id:presented-delivery-with-the-old-record-goes-back @unit
  Scenario: A delivery waiting for the user that carries the unreadable record goes back to the node
    Given task "t" is stored with both records and a final result waiting for the user that targets both
    When anything changes in Alondra
    Then that delivery leaves the user's queue and the task is in progress again
    And the node is told to present its result again
    And the next final result of the task's pull requests targets exactly "github.com/ana/lumo#42~2"

  @id:another-pull-requests-record-stays @unit
  Scenario: An unreadable record of a different or finished pull request stays
    Given task "t" has a confirmed record of pull request 42 of "ana/lumo"
    And an open record of that address that GitHub identified as another pull request and cannot be reached there
    And a merged record of that address that cannot be checked
    When anything changes in Alondra
    Then both stay among the task's pull requests

  @id:moved-in-record-retires-nothing @unit
  Scenario: A record that moved into the address from another one retires nothing
    Given task "t" registered pull request 42 of "ana/lumo" and pull request 42 of "ana/site", neither read yet
    When a read finds that "ana/site" is now "ana/lumo"
    Then the record first registered at "ana/lumo" cannot be checked
    And both records stay among the task's pull requests
