@spec:github-reads.boundary
@decision:component-boundaries
Feature: What GitHub reads may reach
  How the daemon reads pull requests from GitHub, how often, and what it does while GitHub's
  rate limits refuse it. It reads the domain's state and records what GitHub answered; it decides
  nothing about tasks, merges or deliveries.

  @id:depends-on-no-component @boundary:dependencies
  Scenario: GitHub reads depend on no other component
    Given the boundary of "github-reads"
    When the components it depends on are listed
    Then the list is empty
