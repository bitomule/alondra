+++
title = "An added Claude account is named by a path Claude Code protects"
component = "node-environment"
+++

## Context

Claude Code saves a long output of a command under its configuration folder, in "projects", and the node reads it again from there. An added account's "projects" is a link to the user's own "~/.claude/projects", so that a conversation goes on when its task changes account. Claude Code protects every ".claude" folder: when a command may write (it takes "sed -n '2,$p' file" for one) and its path reaches a protected folder through a link, without naming one itself, auto mode does not let its classifier decide and asks the user. When the path itself names a protected folder, the classifier decides. Measured with Claude Code 2.1.358 against a model double: the same command asked on an added account and did not on the default one.

## Decision

A node on an added account gets its folder as "<account>/.claude", a link to the account's folder itself. Every path Claude Code gives the node then names a protected folder, and the classifier decides, as on the default account. Claude Code keeps the sign-in under the name of its configuration folder, so the node also gets CLAUDE_SECURESTORAGE_CONFIG_DIR with the account's folder: the sign-in the user already made stays valid.

Three other ways were discarded. Adding the folder to the node's working directories does not stop the question, because the protected folder is checked apart. A "projects" of its own for each account stops it, but a conversation would no longer go on in another account. A list of allowed commands, or answering the question from Alondra, relaxes the review of commands that do write.

## Consequences

No command is approved by Alondra and auto mode stays on: the classifier reviews the ones that write. CLAUDE_SECURESTORAGE_CONFIG_DIR is not in Claude Code's documentation; if a release stopped reading it, the nodes of an added account would find no sign-in until the user signed in for the new path. The opt-in native check covers both facts, the question and the name of the sign-in. An account folder that already holds a ".claude" of its own is used as it is, and its nodes keep asking.

## Confirmation

The scenarios of "node-environment.account", and the check with the real Claude Code under tests/native/claude.
