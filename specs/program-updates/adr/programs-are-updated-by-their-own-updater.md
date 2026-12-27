+++
title = "Alondra updates a program only with that program's own updater, chosen by how it was installed"
component = "program-updates"
+++

## Context

Claude Code, Codex and Antigravity are installed by the user in several ways: their own installer, npm or Homebrew. New models need new versions, and doing it by hand on every Mac is easy to forget. Downloading and placing the programs ourselves would make Alondra answer for their signatures, their layout and their settings.

## Decision

Alondra finds the kind of install by where the program on the daemon's PATH really lives, and runs one command from a closed list: the program's own "update", or "brew upgrade --cask" with the cask it came from. It never downloads a program itself, installs a missing one, changes the channel the user follows or goes back a version. A client only names the program: the command and the version are the daemon's.

The newest version is read from where that kind of install gets it, so nothing is offered that the updater cannot bring. An install Alondra does not know is left to the user.

An update that puts the new version beside the running one does not wait. One that replaces the program waits for the turns of that program and holds the new ones. Alondra never ends a process it did not start: a window of the user's own stops the update.

## Consequences

The version that ends up installed is the one the updater chose, which can be newer than the one offered, so the result is always read from the program. Homebrew and the vendors see the address of the Mac that asks, as when the user updates by hand. If a vendor moves the address of its versions, Alondra says it cannot know the newest until a release corrects it.

## Confirmation

"program-updates.versions" and "program-updates.installing".
