@spec:finished-work.index
@decision:the-index-of-finished-work-can-be-thrown-away @bazel
Feature: The index of finished work is a file that can be thrown away
  The search keeps an index in a file of its own in Alondra's home. Everything in it comes from
  what Alondra already keeps, so losing it loses nothing. It is brought up to date by the search
  itself: no timer, no work when nobody searches, and nothing of it stays in memory.

  Scenario Outline: A missing or unusable index is made again by the next search
    Given finished work whose searches were answered before and an index file that <state>
    When the same words are searched
    Then the results are the ones answered before

    Examples:
      | state                                   |
      | was deleted                             |
      | is cut in half                          |
      | was made by another version of the index |
      | was made from another copy of the data  |

  Scenario: A search sees what ended just before it
    Given an index that is up to date
    When a task whose title holds "marmot" ends and "marmot" is searched next
    Then the task is found

  Scenario: Only what changed is indexed again
    Given a history of 2,500 ended tasks already indexed
    When one more task ends with 3 deliveries and decisions and a search runs
    Then the search indexes the entries of that task and its request and no other

  Scenario: Nothing is indexed until someone searches
    Given a home that never had a search
    When 100 tasks end
    Then the index file does not exist

  Scenario: Two first searches at once give the same results
    Given finished work without an index
    When two searches for the same words start at the same time
    Then both give the same results, equal to those of a search made after them

  Scenario: An index that cannot be written stops only the search
    Given the index file cannot be written
    When a search runs and then a task is created
    Then the search is refused with the code "search_unavailable"
    And the task is created

  Scenario: Only the user's account can read the index file
    Given finished work without an index
    When a search makes the index file
    Then only its owner can read or write the file

  Scenario: A history of the real size is found whole
    Given an invented history of 2,500 ended tasks and 15,600 cards, with 40 known words each placed in a known set of entries
    When each of the 40 words is searched and every page is followed
    Then the results of each word are exactly the entries it was placed in

  Scenario: Searching keeps no memory
    Given the invented history of 2,500 ended tasks and 15,600 cards, already indexed
    When 100 searches run
    Then the bytes kept allocated afterwards, SQLite's included, are at most 1 MB (1,048,576 bytes) above those kept before them

  Scenario: Making the index takes no more memory for a longer history
    Given an invented history of 250 ended tasks and 1,560 cards and one of 2,500 ended tasks and 15,600 cards
    When the first search of each makes its index
    Then the most memory in use while indexing the long history, SQLite's included, is at most 4 MB (4,194,304 bytes) more than while indexing the short one
