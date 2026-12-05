+++
id = "shared-frames-are-components"
title = "The TUI's frame and the protocol of views are components of their own"
status = "accepted"
date = "2026-11-30"
supersedes = []
superseded_by = ""
+++

## Context

A delivery that changes a file no boundary covers is refused. The files every screen of the terminal shares (its app state, keys, lists and reader) and the files of the protocol of views (the items and capabilities every client draws) belonged to no component, so a change to any screen either left them uncovered or claimed them for a component they have nothing to do with.

## Decision

The protocol of views is the component `view-protocol`, and the terminal's frame is the component `tui-shell`, created by the first work that changes it. They own those shared files and promise little: their dependencies and what Enter opens. A screen keeps its own code in files of its own component; a change it needs in the frame or the protocol adds its scenarios to `tui-shell` or `view-protocol` instead of claiming their files.

## Consequences

Work on any screen covers the shared files it touches without inventing an owner. The frame depends on every component whose screen it hosts, so a change to one of them makes the frame's suite run again, and a new screen it hosts adds itself to the frame's dependencies.

## Confirmation

`view-protocol.boundary`, and `tui-shell.boundary` once the frame is a component.
