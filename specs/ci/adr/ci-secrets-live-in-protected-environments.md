+++
title = "A CI secret lives only in a protected environment"
component = "ci"
+++

## Context

GitHub Actions signs and notarizes releases, so it holds secrets in a public repository that anyone can open a pull request against. A secret of the repository is readable by every workflow that runs on one of its branches. A secret of an environment is readable only by a job that names the environment, from the branches and tags the environment accepts. GitHub passes no secret to a workflow a fork's pull request starts.

The check of a pull request compiled the same 643 actions from scratch every time. Reading them from the remote cache needs a key, and the code of a pull request, with the dependencies it compiles, can read whatever key its job holds.

## Decision

No secret belongs to the repository: each one belongs to an environment. "release" holds what signs and notarizes, accepts only main and the version tags "alondra-v*" and "v*", and waits for the maintainer's approval on every run, with no way past it for an administrator. "cache-warm" holds what fills the remote cache and accepts only main. "pull-request" holds one secret, a BuildBuddy key of its own that reads the remote cache, cannot write to it and sends build reports, and accepts pull requests and the branches of the repository. A test in "tools/ci" reads every workflow and refuses a secret outside those three environments, any secret but that key in "pull-request", the triggers "pull_request_target" and "workflow_run", an action that is not pinned to a commit, and a token that can write outside the environment "release". The files that control CI and releases have a code owner.

The test parses YAML with a library pinned in "Cargo.lock", because GitHub reads YAML and a text search would miss the other ways of writing the same thing.

## Consequences

Whoever can push a branch, and any dependency the check compiles, can read the key of "pull-request". With it they can read the remote cache and the reports of builds whose id or commit they know, and send false reports; they cannot change what a release takes from the cache. Deleting that key in BuildBuddy stops it without touching the others.

A new environment with secrets needs a change of this decision and of the test. A pull request that changes the files that control CI waits for its owner, and is never merged automatically. The settings kept by GitHub are not in the repository: they are checked through its API when they change.

## Confirmation

`ci.workflow-policy` and `ci.buildbuddy`.
