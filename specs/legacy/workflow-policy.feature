@spec:legacy.workflow-policy
@decision:ci-secrets-live-in-protected-environments
Feature: A workflow that could leak a secret is refused
  Every workflow under ".github/workflows" and every composite action under ".github/actions" is
  read by a test. It refuses the triggers that run with the repository's rights on somebody else's
  code, a secret outside a protected environment, an action that is not pinned to a commit, and a
  token that can write more than the job needs. The protected environments are "release" and
  "cache-warm". Each refusal names the file, the job when there is one, and the rule.

  @id:repository-passes @all-tests
  Scenario: The workflows of the repository follow the policy
    Given every ".yml" and ".yaml" file under ".github/workflows" and ".github/actions"
    When the policy reads them
    Then it reads at least ".github/workflows/ci.yml" and reports 0 problems

  @id:privileged-triggers @all-tests
  Scenario Outline: A trigger that runs with the repository's rights is refused
    Given a workflow "bad.yml" whose "on" names "<trigger>", written as a word, a list or a map
    When the policy reads it
    Then it reports "bad.yml: trigger <trigger> is not allowed"

    Examples:
      | trigger             |
      | pull_request_target |
      | workflow_run        |

  @id:secret-outside-environment @all-tests
  Scenario Outline: A secret outside a protected environment is refused
    Given a workflow "bad.yml" whose job "build" holds "<use>" and whose "environment" is <environment>
    When the policy reads it
    Then it reports "bad.yml: job build uses a secret outside a protected environment"

    Examples:
      | use                        | environment             |
      | ${{ secrets.SIGNING_KEY }} | absent                  |
      | ${{ secrets['KEY'] }}      | "staging"               |
      | ${{ toJSON(secrets) }}     | absent                  |
      | secrets: inherit           | absent                  |
      | ${{ secrets.SIGNING_KEY }} | "${{ inputs.target }}"  |

  @id:secret-for-every-job @all-tests
  Scenario: A secret given to every job is refused
    Given a workflow "bad.yml" whose top-level "env" holds "${{ secrets.SIGNING_KEY }}"
    When the policy reads it
    Then it reports "bad.yml: a secret is given to every job"

  @id:secret-in-environment @all-tests
  Scenario Outline: A secret inside a protected environment is accepted
    Given a workflow whose job names the environment "<environment>", as a word or as the "name" of a map, and uses "${{ secrets.SIGNING_KEY }}"
    When the policy reads it
    Then it reports 0 problems

    Examples:
      | environment |
      | release     |
      | cache-warm  |

  @id:unpinned-action @all-tests
  Scenario Outline: An action that is not pinned is refused
    Given a workflow or composite action "bad.yml" that uses "<action>"
    When the policy reads it
    Then it reports "bad.yml: <action> is not pinned to a commit"

    Examples:
      | action                                           |
      | actions/checkout@v5                              |
      | actions/checkout@main                            |
      | actions/checkout@3d3c42e                         |
      | actions/checkout                                 |
      | example/shared/.github/workflows/build.yml@v1    |
      | docker://alpine:3                                |

  @id:pinned-action @all-tests
  Scenario: A pinned or local action is accepted
    Given a workflow that uses an action at a 40-character commit, a "docker://" image at a "sha256" digest and an action that starts with "./"
    When the policy reads it
    Then it reports 0 problems

  @id:token-permissions @all-tests
  Scenario Outline: A token that can write too much is refused
    Given a workflow "bad.yml" with <permissions>
    When the policy reads it
    Then it reports "bad.yml: <problem>"

    Examples:
      | permissions                                                     | problem                                           |
      | no top-level "permissions"                                      | the workflow does not declare its permissions     |
      | top-level "permissions: write-all"                              | every job can write                               |
      | top-level "contents: write"                                     | every job can write                               |
      | job "build" with "permissions: write-all" in "release"          | job build can write everything                    |
      | job "build" with "contents: write" and no environment           | job build can write outside the release environment |
      | job "build" with "contents: write" in "cache-warm"              | job build can write outside the release environment |

  @id:release-may-write @all-tests
  Scenario: A release job may write what it names
    Given a workflow with top-level "contents: read" whose job in the environment "release" declares only "contents: write"
    When the policy reads it
    Then it reports 0 problems

  @id:unreadable-workflow @all-tests
  Scenario: A workflow that cannot be read is refused
    Given a workflow "bad.yml" that is not valid YAML or whose root is not a map
    When the policy reads it
    Then it reports "bad.yml: cannot be read as a workflow"

  @id:code-owners @all-tests
  Scenario: The files that control CI and releases have an owner
    Given ".github/CODEOWNERS"
    When its rules are read
    Then they are exactly "/.github/", "/deploy/", "/tools/ci/", "/.bazelrc", "/.bazeliskrc", "/.bazelversion" and "/MODULE.bazel"
    And each names the same single owner
