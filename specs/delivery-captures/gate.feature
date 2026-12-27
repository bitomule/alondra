@spec:delivery-captures.gate
@decision:pr-captures-are-uploads
Feature: A delivery attaches every capture its pull request shows
  The captures of a pull request never go in the repository: the node uploads them as
  attachments of the pull request on the provider and attaches the same files to its final
  delivery. When a final delivery with an open pull request arrives, Alondra reads the
  pull request's description once and checks it image by image. An uploaded image names
  its file in its alt text, and the delivery must attach a file of that name. An image that
  is a file of the repository is refused, except the evidence of a spec. Any other image,
  such as a badge, is not a capture and is left alone. A refused delivery creates no card
  and the node gets every problem at once, each with what to do.

  @id:uploads-attached @unit
  Scenario: Every uploaded image is attached
    Given an open pull request whose description shows 39 uploaded images whose alt texts are "home-en-light.png" to "settings-es-dark.png"
    And a final delivery of that pull request that attaches 39 PNG files with those names
    When the delivery arrives
    Then it is accepted
    And its card holds the 39 captures in the order the description shows them

  @id:upload-not-attached @unit
  Scenario: An uploaded image the delivery does not attach
    Given an open pull request whose description shows an uploaded image with the alt text "home-en-dark.png"
    And a final delivery of that pull request that attaches no file named "home-en-dark.png"
    When the delivery arrives
    Then it is refused with "The pull request shows home-en-dark.png but the delivery does not attach it: attach the same file to the final result."
    And no card is created

  @id:upload-without-name @unit
  Scenario: An uploaded image with no file name
    Given an open pull request whose third image is an upload with an empty alt text
    When a final delivery of that pull request arrives
    Then it is refused with "Image 3 of the pull request has no file name: write the file's name as its alt text."

  @id:repository-file-refused @unit
  Scenario Outline: A capture linked from the repository
    Given an open pull request of "ana/app" whose description shows the image "<link>"
    When a final delivery of that pull request arrives
    Then it is refused with "Captures do not go in the repository: docs/captures/a.png is a file of the repository. Upload it as an attachment of the pull request, attach it to the final result and remove it from the commit."

    Examples:
      | link                                                                                   |
      | docs/captures/a.png                                                                    |
      | https://github.com/ana/app/raw/feature/docs/captures/a.png                             |
      | https://github.com/ana/app/raw/8733a0a1a6c6abebd78c7097ea7598920ce2542d/docs/captures/a.png |
      | https://github.com/ana/app/blob/feature/docs/captures/a.png?raw=true                   |
      | https://raw.githubusercontent.com/ana/app/feature/docs/captures/a.png                  |

  @id:spec-evidence-allowed @unit
  Scenario Outline: The evidence of a spec may stay in the repository
    Given a project whose specs <reader> reads, with a spec that keeps "specs/billing/captures/*.png" as evidence in the <mark>
    And an open pull request whose description shows "specs/billing/captures/refund-en.png" from the repository
    When a final delivery of that pull request arrives
    Then it is accepted

    Examples:
      | reader               | mark                                          |
      | Alondra's own engine | tag "@evidence:specs/billing/captures/*.png"  |
      | Probata              | line "Evidence: specs/billing/captures/*.png" |

  @id:other-images-ignored @unit
  Scenario: An image from elsewhere is not a capture
    Given an open pull request whose description shows "https://img.shields.io/badge/build-passing-green.svg"
    When a final delivery of that pull request arrives with no attachments
    Then it is accepted
    And its card holds no capture

  @id:not-an-image @unit
  Scenario: An attached capture that is not an image
    Given an open pull request whose description shows an upload with the alt text "home.png"
    And a final delivery that attaches "home.png" whose content is text
    When the delivery arrives
    Then it is refused with "home.png is not a PNG or JPEG image: upload and attach it as one of those."

  @unit
  Scenario: A capture attached from the task's worktree
    Given an open pull request whose description shows an upload with the alt text "home.jpg"
    And a final delivery that attaches the JPEG "home.jpg" from a worktree of the task, not yet copied into Alondra's files folder
    When the delivery arrives
    Then it is accepted
    And its card holds the capture "home.jpg", kept as Alondra's own copy

  @unit
  Scenario Outline: An attached capture that cannot be read
    Given an open pull request whose description shows an upload with the alt text "home.jpg"
    And a final delivery that attaches "home.jpg", <file>
    When the delivery arrives
    Then it is refused with "<message>"
    And no card is created

    Examples:
      | file                                                          | message                                                                                                                                                  |
      | a file that no longer exists                                  | home.jpg cannot be read: the attached file no longer exists. Attach a file that exists.                                                                   |
      | a JPEG outside Alondra's files folder and the task worktrees  | home.jpg cannot be read: the attached file is outside Alondra's files folder and the task's worktrees. Copy it into your worktree and attach that copy. |
      | a JPEG in the worktree that Alondra has no permission to open | home.jpg cannot be read: Alondra has no permission to open the attached file. Give it read permission and deliver again.                                  |

  @id:too-large @unit
  Scenario: A capture over 10 MB
    Given an open pull request whose description shows an upload with the alt text "home.png"
    And a final delivery that attaches a PNG "home.png" of 10,485,761 bytes
    When the delivery arrives
    Then it is refused with "home.png is larger than 10 MB: upload and attach a smaller file."

  @id:at-most-100 @unit
  Scenario Outline: At most 100 captures
    Given an open pull request whose description shows <count> uploaded images
    And a final delivery that attaches the <count> PNG files they name
    When the delivery arrives
    Then <outcome>

    Examples:
      | count | outcome                                                                  |
      | 100   | it is accepted with 100 captures                                         |
      | 101   | it is refused with "The delivery has 101 captures; at most 100: remove some from the pull request and from the final result." |

  @id:every-problem-at-once @unit
  Scenario: A delivery with several problems
    Given an open pull request whose description shows, in this order, an upload with the alt text "home-en-dark.png", an upload with an empty alt text, the image "docs/captures/a.png" of the repository and an upload with the alt text "notes.png"
    And a final delivery of that pull request that attaches only "notes.png", whose content is text
    When the delivery arrives
    Then it is refused once, and that refusal holds the 4 problems
    And one is "The pull request shows home-en-dark.png but the delivery does not attach it: attach the same file to the final result."
    And one is "Image 2 of the pull request has no file name: write the file's name as its alt text."
    And one is "Captures do not go in the repository: docs/captures/a.png is a file of the repository. Upload it as an attachment of the pull request, attach it to the final result and remove it from the commit."
    And one is "notes.png is not a PNG or JPEG image: upload and attach it as one of those."
    And no card is created

  @id:provider-without-uploads @unit
  Scenario: A provider without attachments
    Given an open pull request whose description lists the names "home-en-light.png" to "home-es-dark.png" and shows no image
    And a final delivery that attaches those 4 PNG files
    When the delivery arrives
    Then it is accepted
    And its card holds the 4 captures in the order they are attached

  @id:description-unreadable @unit
  Scenario: The provider cannot be reached
    Given an open pull request whose provider does not answer
    When a final delivery of that pull request arrives
    Then it is refused with "The pull request's description could not be read: deliver again in a moment."
    And no card is created

  @id:reads-once @unit
  Scenario: The description is read once per delivery
    Given an open pull request whose description shows 39 uploaded images, all attached
    When a final delivery of that pull request arrives and its card is drawn 10 times
    Then the provider was asked for the description exactly once
    And for no image
