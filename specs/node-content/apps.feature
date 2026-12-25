@spec:node-content.apps
Feature: Links and images of a node's text wait for the user in the apps
  The Markdown of a card in the iPhone and Mac apps links only to the web and to mail; a link to a
  file, another app or a system setting is plain text.

  An image tells its server who opened the card and when, so only the images on GitHub, where pull
  requests keep theirs, and the copies Alondra stores load by themselves. An image on any other
  server shows a box with its name and "Load from <server>", and loads when the user presses it.

  @id:links @unit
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

  @id:images @unit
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
