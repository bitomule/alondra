@spec:edit-notice.content
@decision:the-daemon-tells-an-agent-the-rules-once @bazel
Feature: What the notice says
  The first time an agent changes a part of a project whose specs Probata reads, Alondra shows it
  the rules of that part. A part is a component of the specs. The notice is a pointer, not the whole
  specs: the titles of the rules, the titles of the decisions they rest on, how many checks a change
  to the file re-opens, and how to ask for the detail. It is written in English, with the titles as
  the project wrote them, and never takes more than 4096 bytes, however many parts the change
  touches. The rules the file itself names, because it says it implements or tests them, go first.

  @id:small-part
  Scenario: A part that fits is listed whole
    Given a project whose component "refunds" has 3 rules that rest on 1 decision
    And "src/refunds.rs", which implements "refunds", is an input of the runner "unit", whose tests are a run apart, and is read by 1 "review" check
    When an agent changes "src/refunds.rs"
    Then the notice names the file and the component "refunds" with its 3 rules
    And it holds the title of each of the 3 rules and the title of the decision
    And it says that a change re-opens 2 checks: 1 unit, the run of that runner, and 1 review
    And it says to call "spec_rules" with the file or a rule for the detail

  @id:file-rules-first
  Scenario: The rules the file names go before the others
    Given a component with 10 rules in the order of its specs
    And a file that implements the component and names its 7th and 9th rules
    When an agent changes that file
    Then the notice lists the 7th and the 9th rule first, marked as named by the file, and then the other 8 in the order of the specs

  @id:large-part
  Scenario: A part that does not fit says how many rules are left out
    Given a component with 537 rules and 31 decisions whose titles take more than 34000 bytes
    And a file that implements the component and names 2 of its rules
    When an agent changes that file
    Then the notice takes at most 4096 bytes and holds every title it lists whole
    And it holds the 2 rules the file names, the number of checks a change re-opens and how to ask for the detail
    And the rules it lists and the number it says are left out add up to 537
    And the decisions it lists and the number it says are left out add up to 31
    And its decisions take at most 1024 bytes

  @id:several-parts
  Scenario: A file of several parts gets one notice
    Given a file that names 1 rule of "refunds" and 2 rules of "invoices"
    When an agent changes that file
    Then it gets one notice of at most 4096 bytes that names both components
    And the 3 rules the file names go before any other rule of either component

  @id:very-long-title
  Scenario: A title too long to fit is counted, not cut
    Given a file that names one rule, whose title is 5000 bytes long
    When an agent changes that file
    Then the notice takes at most 4096 bytes and counts that rule among the ones left out
