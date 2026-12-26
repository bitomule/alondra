@spec:github-reads.settling
@decision:a-press-never-waits-for-githubs-answer
Feature: Alondra asks GitHub a few times more while it works out whether pull requests can merge
  GitHub answers "not known yet" while it works out whether a pull request can merge, and sends no
  notice when it has. Alondra asks again in a short series that ends: 2, 4, 8, 16 and 30 seconds,
  each counted from the answer before. Each question is one grouped read of the repository, and is
  asked only while a pull request delivered to the user waits for a merge there. The series ends as
  soon as GitHub answers for every one of them. After it, only a change in the repository, a press or
  an order that already waits asks again.

  @id:asked-until-github-answers @unit
  Scenario: The series ends with GitHub's answer
    Given 6 presented pull requests in "owner/site", and a merge there makes GitHub not know whether any of them can merge
    When GitHub answers for all 6 at the second question of the series
    Then the series made exactly 2 grouped reads of "owner/site", 2 and 4 seconds after the answer before each
    And each of the 6 pull requests shows GitHub's answer
    And "owner/site" is not read again while nothing changes there

  @id:gives-up-after-five @unit
  Scenario: The series ends after five questions without an answer
    Given a presented pull request "owner/site#7" nobody has accepted, and GitHub never says whether it can merge
    When one hour passes with nothing else changing in "owner/site"
    Then the series made exactly 5 grouped reads of "owner/site", after 2, 4, 8, 16 and 30 seconds
    And no other grouped read of "owner/site" was made in that hour

  @id:nobody-waits-nobody-asks @unit
  Scenario: No question is asked when no delivered pull request waits
    Given 10 open pull requests in "owner/site", none of them presented, and GitHub does not know whether they can merge
    When ten minutes pass with nothing changing in "owner/site"
    Then the series makes no read of "owner/site"

  @id:a-change-starts-the-series-again @unit
  Scenario: Another merge during the series starts it again instead of adding a second one
    Given the series of "owner/site" has asked twice
    When another pull request of "owner/site" is merged and GitHub does not know again whether the rest can merge
    Then the next questions come 2, 4, 8, 16 and 30 seconds after the read of that merge
    And at no moment do two series ask about "owner/site"

  @id:an-order-keeps-asking @unit
  Scenario: A merge the user pressed is asked about each minute after the series
    Given the user pressed merge on "owner/site#7" and the five questions of the series ended without an answer
    When GitHub answers ten minutes later that it can merge
    Then after the series "owner/site" was read at most once a minute
    And "owner/site#7" is merged within one minute of that answer

  @id:an-hour-with-merges @unit
  Scenario: An hour with five merges stays within 60 calls
    Given 12 open pull requests of live tasks in "owner/site" with finished checks, 6 of them presented
    When the user merges 5 of them along one hour and after each merge GitHub answers at the second question
    Then the daemon spends at most 60 calls on GitHub in that hour, deliveries aside
