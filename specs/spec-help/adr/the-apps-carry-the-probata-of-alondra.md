---
title: The iPhone and Mac apps carry the Probata library Alondra carries
---

## Context

The terminal checks, completes and explains the specs while the user writes, with the Probata library inside its own program. The iPhone and the Mac are to have an editor too, of elements and forms, with the text as an advanced view. They could ask the Mac that runs Alondra for each check, write a second reader of specs in Swift, or carry the same library. Asking adds a trip over the network to every pause in the writing and gives nothing without a connection. A second reader would drift from the first.

The apps already carry one library written in Rust, the one that connects them to the Mac. It comes built by others, with another version of the compiler, and leaves in sight a name of Rust's own that a second library can bring too.

## Decision

The apps carry the Probata library at the revision the terminal and the daemon carry, built from source by the same build. The terminal and the apps share the code that turns what Probata finds into problems, offers and explanations in the user's language, so neither can say something else.

The library is joined to the apps through a few C functions that take and give JSON, written by hand. Everything else in it stays hidden, so it never meets the names of the other Rust library. A generator of Swift code for Rust was left out: it adds a tool and a runtime for a handful of functions.

The app holds the project in memory and gives texts; the library reads no file and opens no connection. The elements of a project come in the form Probata gives them. When an editor needs something Probata does not give, it is added to Probata, never worked out in the apps.

The reading of the daemon is still the one that counts when an edit is previewed or applied.

## Consequences

Both apps grow by the library once a screen uses it. A new revision of Probata reaches the terminal, the daemon and the apps in one change, but the apps are updated apart: an app and a daemon can hold different versions, and the help says its own so that a screen can tell. The build prepares Rust for the iPhone and its simulator.

If the size or the time it takes on an iPhone is not acceptable, the apps can ask the daemon instead, and only this decision and the join change.

## Confirmation

The rules of `spec-help`.
