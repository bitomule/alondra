@spec:delivery-captures.skill
@decision:pr-captures-are-uploads
Feature: The node's skill says how to show captures
  The node's skill tells it how captures reach both the pull request and Alondra, so a
  reviewer sees them on the provider and in the delivery card, and how to check that they
  show before delivering.

  @id:how-to-show-captures @review
  Scenario: The skill explains captures from start to end
    Criteria: it says captures never go in the repository, only the evidence of a spec does, and are kept in a folder git ignores
    Criteria: it says to upload them as attachments of the pull request, with GitHub's "gh pr create" or "gh pr edit" and "--attach", or the provider's own upload
    Criteria: it says each image's alt text is its file's name and the same files are attached to the final result
    Criteria: it says that where the provider has no attachments the description lists the captures' names and says they are seen in Alondra
    Criteria: it says to check before delivering that the provider's rendered description shows each capture as an upload that loads as an image, and that links to the repository or by branch do not show in a private repository
    Given the section about pull requests of the node's skill
    When a reviewer reads it
    Then it says captures never go in the repository, only the evidence of a spec does, and are kept in a folder git ignores
    And it says to upload them as attachments of the pull request, with GitHub's "gh pr create" or "gh pr edit" and "--attach", or the provider's own upload
    And it says each image's alt text is its file's name and the same files are attached to the final result
    And it says that where the provider has no attachments the description lists the captures' names and says they are seen in Alondra
    And it says to check before delivering that the provider's rendered description shows each capture as an upload that loads as an image, and that links to the repository or by branch do not show in a private repository
