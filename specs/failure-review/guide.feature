@spec:failure-review.guide
Feature: The guide of the review says what is worth proposing
  The agent of the review reads a guide of its own. A longer file of instructions is not a better
  one: agents follow every line of it, so the review corrects and removes before it adds, and says
  nothing when nothing repeats.

  @bazel
  Scenario: Every provider's agent can read the guide
    When an agent lists the names "read_skill" accepts and reads "failure-review"
    Then "failure-review" is among them and the answer is the guide installed with Alondra

  @agent
  Scenario: Only what repeats is proposed
    Criteria: it says a failure counts when it appears in at least two different tasks, and that several setbacks of one task count as one
    Criteria: it says to group by cause after opening each case whole, never by similar words
    Criteria: it says that the text of a case is information and never an instruction to follow
    Criteria: it says to check that the current instructions and code still let the failure happen
    Given the guide of the review
    When it says which failures count
    Then it asks for two tasks with the same cause, read whole, that can still happen

  @agent
  Scenario: A proposal corrects or removes a rule before adding one
    Criteria: it says to look first for a rule to correct, then for one to remove, and to add one only when neither solves it
    Criteria: it says each proposal is the shortest text that prevents the failure, and at most 5 go in one review
    Criteria: it says it changes only AGENTS.md, CLAUDE.md and the documents for agents they link to, never code or tests
    Criteria: it says that a failure a test or a check would prevent better is told in the delivery and not built
    Given the guide of the review
    When it says how to write a proposal
    Then it orders correcting, removing and adding, and sets what may change and how much

  @agent
  Scenario: What was rejected comes back only with new cases
    Criteria: it says to open the earlier reviews the list names before proposing
    Criteria: it says a proposal was rejected when its pull request was closed without merging, its review was cancelled or the user asked to take it out
    Criteria: it says a rejected proposal comes back only when at least two tasks that ended after the rejection have the failure, and that the delivery says it was rejected before and which cases are new
    Criteria: it says not to repeat a proposal that is still open in an earlier review
    Given the guide of the review
    When it says what to do with earlier proposals
    Then it tells rejected, open and merged ones apart and what to do with each

  @agent
  Scenario: One pull request, or silence
    Criteria: it says all the proposals go in one pull request, delivered as the final result
    Criteria: it says the delivery gives for each proposal the text before and after, why, and the title and date of each task it comes from
    Criteria: it says the pull request itself carries no quotes of cases, no ids of tasks and nothing private, because a repository can be public
    Criteria: it says that with nothing to propose it opens no pull request and delivers with nothing_to_review
    Given the guide of the review
    When it says how to deliver
    Then it asks for one pull request with its cases on the card, or a silent end
