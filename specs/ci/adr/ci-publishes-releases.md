+++
title = "GitHub Actions makes and publishes the whole release; the Mac is only a reserve"
component = "ci"
supersedes = "ci-signs-and-the-mac-publishes"
+++

## Context

GitHub Actions signed and notarized a release and left it in a draft, and the maintainer's Mac ran the end-to-end tests and the upgrade rehearsal and published it, because the rehearsal started from a copy of a real installation. Most of its cases need no real data: on a GitHub runner, the published 0.3.104 passed five of the six cases that already used invented data, and the sixth failed only because it assumed the language of the machine. The two end-to-end tests of the release pass there too. The speed budget of the views cannot: it counts CPU instructions and those virtual machines do not count them.

## Decision

One job of the workflow `Release`, in the `release` environment, does everything after the maintainer approves the run: checks, build, signature, notarization, tests, rehearsal, draft, tag, publication and formula. Nothing is written outside the job until the tests and the rehearsal passed. A run after a cut goes on with the uploaded bytes and never replaces them. The tap is written with the fine-grained token that reaches only the tap; the tag is created with the job's own token, which has `contents: write` only in that job. The build reads the remote cache with a read-only key and never writes to it.

Every case of the rehearsal that a release needs starts from invented data. The case on a copy of the real home runs only when somebody names it, never blocks a release and never reaches GitHub. The speed budget of the views is a check of the spec ledger, recorded on a Mac before a change merges, and the release refuses a commit the ledger does not validate.

A release made whole on the Mac stays as a reserve for a day GitHub cannot. The way in between, where the Mac published what GitHub prepared, is gone.

## Consequences

The maintainer approves a run and does nothing else. The signing identity, the notary key, the tap token and the cache key are secrets of the `release` environment. A release trusts what the remote cache holds, which only `main` in the `cache-warm` environment and the maintainer's Mac write. A fault that only the maintainer's real data would show no longer stops a release: it is looked for by hand with the case `live`. A change to the code the views run costs one more compile of the speed test before it merges.

## Confirmation

The tests of `ci.release-from-ci` drive `ci-release.py` with doubles of `gh`, `git`, `codesign`, `security`, `notarytool` and Bazel, and a test reads `.github/workflows/release.yml`. A dry run on the pull request goes through the tests and the rehearsal on a runner.
