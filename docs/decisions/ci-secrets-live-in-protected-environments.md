+++
id = "ci-secrets-live-in-protected-environments"
title = "A CI secret lives only in a protected environment"
status = "accepted"
date = "2026-12-17"
supersedes = []
superseded_by = ""
+++

## Context

GitHub Actions will sign and notarize releases, so it will hold secrets in a public repository that anyone can open a pull request against. A secret of the repository is readable by every workflow that runs on one of its branches. A secret of an environment is readable only by a job that names the environment, from the branches and tags the environment accepts.

## Decision

No secret belongs to the repository: each one belongs to an environment. "release" holds what signs and notarizes, accepts only main and the version tags "alondra-v*" and "v*", and waits for the maintainer's approval on every run, with no way past it for an administrator. "cache-warm" holds what fills the remote cache and accepts only main. A test in "tools/ci" reads every workflow and refuses a secret outside those two environments, the triggers "pull_request_target" and "workflow_run", an action that is not pinned to a commit, and a token that can write outside the environment "release". The files that control CI and releases have a code owner.

The test parses YAML with a library pinned in "Cargo.lock", because GitHub reads YAML and a text search would miss the other ways of writing the same thing.

## Consequences

A new environment with secrets needs a change of this decision and of the test. A pull request that changes the files that control CI waits for its owner, and is never merged automatically. The settings kept by GitHub are not in the repository: they are checked through its API when they change.

## Confirmation

`legacy.workflow-policy`.
