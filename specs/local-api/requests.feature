@spec:local-api.requests
Feature: Which requests the local API answers
  Alondra's own programs on this Mac use the local API without signing, because they address this
  Mac itself. Every other request comes from a paired device and is signed. A request that is
  neither is refused, and a request that names no paired device is refused before its body is read.

  @id:unsigned-addressed-here @unit
  Scenario Outline: An unsigned request is answered only when it is addressed to this Mac
    Given a paired device "Phone"
    When a program on this Mac sends <request> without a signature to the host <host>
    Then the answer is <status>
    And "Phone" is <pairing>

    Examples:
      | request                       | host                  | status | pairing        |
      | GET /devices                  | 127.0.0.1:47800       | 200    | still paired   |
      | GET /devices                  | localhost:47800       | 200    | still paired   |
      | GET /devices                  | [::1]:47800           | 200    | still paired   |
      | DELETE /devices/<its id>      | 127.0.0.1:47800       | 200    | no longer paired |
      | GET /settings                 | other.example:47800   | 403    | still paired   |
      | GET /settings/accounts        | other.example:47800   | 403    | still paired   |
      | GET /devices                  | mac.tailnet.example   | 403    | still paired   |
      | GET /daemon                   | mac.tailnet.example   | 403    | still paired   |
      | DELETE /devices/<its id>      | other.example:47800   | 403    | still paired   |

  @id:forwarded-is-not-local @unit
  Scenario Outline: A request a proxy forwarded is not a request of this Mac
    Given a request that reaches the local API from 127.0.0.1
    When it carries the header <header>
    Then it is not treated as a request of this Mac

    Examples:
      | header          |
      | CF-Ray          |
      | Forwarded       |
      | X-Real-IP       |

  @id:refused-before-its-body @unit
  Scenario Outline: A request that names no paired device is refused before its body is read
    Given a forwarded request that announces a body of 4194304 bytes and sends none of it
    When it names <device>
    Then the answer is 401
    And the local API reads none of its body

    Examples:
      | device                     |
      | no device                  |
      | a device that is not paired |

  @id:signed-by-its-device @unit
  Scenario Outline: A request of a paired device is answered only when its signature is valid
    Given a paired device "iPhone"
    When a forwarded request names "iPhone" and is <signed>
    Then the answer is <status>

    Examples:
      | signed                                              | status |
      | signed by "iPhone" now                              | 200    |
      | signed with another key                             | 401    |
      | signed by "iPhone" for another body                 | 401    |
      | signed by "iPhone" and already answered once        | 401    |
      | signed by "iPhone" ten minutes ago                  | 401    |
