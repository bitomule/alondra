# Updating Claude Code, Codex and Antigravity

How Alondra knows that a program has a new version and how it installs it. The specs under
`specs/program-updates/` are the source of truth; where this page disagrees with one, the spec wins.

## Knowing there is a new version
<!-- section: program-updates.versions-overview explains: program-updates.versions, decision:programs-are-updated-by-their-own-updater -->

Every 6 hours each Mac asks for the newest version of the programs it has, at the place its kind of
install gets it from: the maker's own server, npm or Homebrew. If you follow the stable channel of
Claude Code, only a stable version is offered. The notice says which models the version brings. It
is a row in Settings and one quiet line, never a card or a notification. A version the catalog marks
as failing is not offered; if you already have it, you are warned and your tasks go on. If Alondra
cannot find out the newest version, or does not know how you installed the program, it says so.

## Installing it without cutting a turn
<!-- section: program-updates.installing-overview explains: program-updates.installing, decision:programs-are-updated-by-their-own-updater, decision:an-update-is-recorded-before-it-runs -->

Alondra runs the program's own updater, or Homebrew. The installers of Claude Code and Codex put the
new version beside the old one, so they run at once. With npm or Homebrew, and always with
Antigravity, the program in use is replaced: Alondra waits for the turns of that program to end and
holds the new ones meanwhile. Those tasks say that they wait for the update, and the other programs
go on. You can cancel while it waits. If you are using the program in a window of your own, Alondra
tells you and holds nothing.

When it ends, Alondra asks the program its version and says from which to which it went, or why it
did not. The update is recorded before it runs, so pressing twice or restarting Alondra never makes
two.

## The automatic mode
<!-- section: program-updates.automatic-overview explains: program-updates.automatic -->

It is off until you turn it on, on each Mac. A new version is installed 24 hours after that Mac first
saw it. If it would replace the program in use, it waits for a moment with no turn of that program
and never holds one to get it, so on a very busy Mac it can take long. A version that fails to
install is not tried again on its own. Alondra's own automatic update is another switch.

## `alondra update`
<!-- section: program-updates.command-overview explains: program-updates.command -->

It updates Alondra and then each of the three programs that is installed, with a line for each. If a
program has turns under way that the update would cut, the command leaves it waiting and ends.
`--check` only looks.

## Which Codex Alondra accepts
<!-- section: program-updates.codex-versions-overview explains: program-updates.codex-versions, decision:codex-is-accepted-from-a-minimum -->

Codex 0.163.0 and every later version. Before, only that exact one worked. A version that turns out
to fail is marked in the catalog, and the mark reaches your Mac without updating Alondra.

## Programs in Settings
<!-- section: settings-screen.programs-overview explains: settings-screen.programs -->

Each installed program has its version, what is available, its button and how the last update ended.
From an iPhone you choose the Mac and the program; the iPhone never sends a command or a version.

## Raising the Agent SDK
<!-- section: pinned-tools.agent-sdk-overview explains: pinned-tools.agent-sdk -->

For whoever maintains Alondra: `make agent-sdk` raises the library Alondra uses to talk to Claude
Code, with its lock file, its licenses and the versions the tests name, or leaves everything as it
was. Users get it with each release of Alondra.
