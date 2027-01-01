@spec:node-content.apps @bazel
Feature: Links and images of a node's text wait for the user in the apps
  The Markdown of a card in the iPhone and Mac apps links only to the web and to mail; a link to a
  file, another app or a system setting is plain text.

  An image tells its server who opened the card and when, so only the images on GitHub, where pull
  requests keep theirs, and the copies Alondra stores load by themselves. An image on any other
  server shows a box with its name and "Load from <server>", and loads when the user presses it.

  An image in a table is drawn in its cell. An image that could not be loaded says so in its place,
  with its name and why.

  @id:links
  Scenario Outline: Only web and mail links open
    Given a card whose text holds a link named "<text>" to "<address>"
    When the app reads the text
    Then "<text>" is <shown>

    Examples:
      | text        | address                                                 | shown      |
      | guide       | https://example.com/guide                               | a link     |
      | guide       | http://example.com/guide                                | a link     |
      | write       | mailto:ana@example.com                                  | a link     |
      | the preview | file:///tmp/x/preview.command                           | plain text |
      | settings    | x-apple.systempreferences:com.apple.preference.security | plain text |
      | docs        | docs/readme.md                                          | plain text |

  @id:images
  Scenario Outline: Only GitHub's images load by themselves
    Given a card whose text holds an image at "<address>"
    When the app shows the card
    Then the image <loads>

    Examples:
      | address                                                      | loads                                                       |
      | https://github.com/a/b/raw/main/shot.png                     | loads by itself                                             |
      | https://raw.githubusercontent.com/a/b/main/shot.png          | loads by itself                                             |
      | https://private-user-images.githubusercontent.com/1/shot.png | loads by itself                                             |
      | https://ci.example.com/badge/main.png                        | waits in a box that says "Load from ci.example.com"         |
      | https://evilgithub.com/p.png                                 | waits in a box that says "Load from evilgithub.com"         |
      | https://github.com.example.com/p.png                         | waits in a box that says "Load from github.com.example.com" |

  Scenario Outline: An image in a table is drawn in its cell
    Given a card whose text holds a table with the columns "Before" and "After" and a row with <cell> under "After"
    When the app shows the card
    Then under "After" the app draws <drawn>

    Examples:
      | cell                                      | drawn                                          |
      | an image Alondra stores                   | the image                                      |
      | two images Alondra stores                 | the two images, one below the other            |
      | the text "Dark" and an image after it     | the text "Dark" and the image below it         |
      | an image on ci.example.com                | a box that says "Load from ci.example.com"     |

  Scenario Outline: An image that could not be loaded says why
    Given a card whose text holds an image named "after.png" that <problem>
    When the app shows the card
    Then in the image's place the app shows "after.png" and "<message>"

    Examples:
      | problem                                         | message                                                  |
      | Alondra stores, and the Mac does not answer     | Couldn’t download it from your Mac · Retry               |
      | Alondra stored, and the Mac no longer holds     | This file is no longer on your Mac as the card names it  |
      | is on github.com, which does not give it        | Couldn’t load it from github.com                         |
