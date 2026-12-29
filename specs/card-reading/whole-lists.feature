@spec:card-reading.whole-lists
@decision:a-plan-card-tells-one-story
Feature: A card names everything it speaks of
  A card never shows a few names and then how many more there are: whoever decides on it reads all
  of them, as a compact list. Its face may leave the list for the opened card.

  @unit
  Scenario Outline: The opened card lists every name
    Given <card>
    When its opened card is built in English and in Spanish
    Then it names <all>, each once and whole
    And no part of the card says how many more there are

    Examples:
      | card                                                                                    | all              |
      | a final delivery with 30 changed files outside its specs                                | the 30 files     |
      | the card to sign in to an MCP server that 8 tasks wait for                              | the 8 tasks      |
      | the card of a Mac without memory that stopped 8 nodes                                   | the 8 nodes      |
      | the card of a batch the orchestrator left halfway while it handled 8 things             | the 8 things     |
      | the card of a decision the orchestrator did not review, with 8 plans that wait for it   | the 8 plans      |
      | the card of a pull request a stopped agent left open, with 8 checks that failed         | the 8 checks     |
      | the card of the pace of usage of 8 accounts                                             | the 8 accounts   |
