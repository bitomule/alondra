@spec:github-reads.boundary
@decision:component-boundaries
Feature: What GitHub reads may reach
  How the daemon reads pull requests from GitHub, how often, and what it does while GitHub's
  rate limits refuse it. It reads the domain's state and records what GitHub answered; it decides
  nothing about tasks, merges or deliveries. The one other component it uses is the task flow:
  when a delivery waits for the base of its pull requests, the PR watcher reads that base on
  GitHub and hands it to the task flow's reading of the specs.

  @id:depends-only-on-task-flow @boundary:dependencies
  Scenario: GitHub reads depend only on the task flow
    Given the boundary of "github-reads"
    When the components it depends on are listed
    Then the list is "task-flow" alone
