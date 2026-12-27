+++
id = "a-mac-release-brings-its-beta"
title = "A release made on the Mac publishes the TestFlight beta last, and App Store Connect remembers which was the last one"
status = "proposed"
date = "2026-12-24"
supersedes = []
superseded_by = ""
+++

## Context

Betas of the iPhone and Mac apps went out only when somebody ran the `/beta` skill, so the apps fell weeks behind the daemon. The App Store profiles, the distribution identities and the App Store Connect key exist only on the maintainer's Mac. A tag of a build number is created before its upload, so a tag does not prove that a beta was published. A build number uploaded from a branch once left main behind App Store Connect and stopped the next beta.

## Decision

The local release (`deploy/brew/release.sh`) publishes the beta as its last step, after the release is complete. The beta is made by the script of the `/beta` skill, never by a second copy of it. The last beta is read from App Store Connect: the newest build both platforms have in every group. No file records it. The tag `v<version>-<build>` gives its commit. A beta is due when Bazel's own list of what the two apps are made of, or the files that pin their dependencies, differ between that commit and main. In doubt a beta goes out: an extra one costs a notice, a missing one leaves testers behind.

The beta is made in a temporary clone of main, so the checkout of the release stays as it is and only the tag of that beta is pushed. The new build number is above what App Store Connect holds and is on main before the first upload.

## Consequences

The Mac works some minutes more in each release that changes the apps. A change of build configuration that leaves the apps the same still brings a beta. A release made in GitHub Actions publishes no beta; `make beta` does it afterwards on the Mac. External testers get each beta without the maintainer looking at it first.

## Confirmation

The tests of `apple-beta.with-each-release` run the release and the beta with doubles of `asc`, `git` remotes, Bazel, the `/beta` script and the Mac's notifications, and none of them reaches Apple.
