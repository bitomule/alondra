# Alondra

**A software factory that runs on your Mac and that you steer from your iPhone.**

Alondra turns a backlog of requests into merged pull requests. An orchestrator plans each request and
splits it into tasks; Claude Code, Codex and Antigravity agents build them in parallel, each in its own
worktree, on the accounts you already pay for and at the pace your Mac can take. Every decision reaches
you as a card: a question, a plan, a permission, a finished pull request. You answer from the terminal,
the Mac app or the iPhone; the agents carry on.

- **[Backlog to pull request](#from-a-backlog-to-merged-pull-requests):** plans, priorities, dependencies, schedules and merges.
- **[Several accounts](#work-spread-over-your-accounts):** new work goes first where quota is about to expire.
- **[Compute](#paced-to-your-mac):** agents start only when the Mac has the memory and the disk for them.
- **[Executable specs](#executable-specs):** rules tied to the tests that prove them, with [Probata](https://github.com/bitomule/probata).
- **[Remote access](#encrypted-remote-access):** end-to-end encrypted, with no VPN.

Your agents run on your Mac; Alondra Cloud connects your devices. Teams are coming soon.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/tui-tasks-dark.png">
    <img src="docs/images/tui-tasks-light.png" alt="The terminal app: tasks working, waiting for review and waiting for another task, with the model of the selected one" width="100%">
  </picture>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/captures/readme/mac-review-dark.png">
    <img src="docs/captures/readme/mac-review-light.png" alt="The Mac app: a pull request card, with its checks and the buttons to accept it or ask for changes" width="64%">
  </picture>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/iphone-card-dark.png">
    <img src="docs/images/iphone-card-light.png" alt="The iPhone app: a question as a card, with its answers as buttons" width="25%">
  </picture>
</p>

*The terminal, Mac and iPhone apps on a demo sandbox with made-up projects.*

## Install

```bash
brew install bitomule/tap/alondra
alondra
```

`alondra` sets up the rest the first time: your projects folder, the background service and the
Claude Code plugin. Run it again at any time; it only changes what is missing.

You need a Mac on Apple Silicon with macOS 26 or later, and Claude Code, Codex or Antigravity CLI
(1.5.12 or later), already installed and signed in. [`INSTALL.md`](INSTALL.md) has the details, the iPhone and Mac apps, and
what to do when something fails.

Before installing, read [what Alondra does on your Mac](docs/on-your-mac.md): installed programs,
files, connections, permissions and credentials, with source links and a prompt you can give an
agent to audit the checkout.

## What it does

1. **You write a request** in the TUI, the Mac app or the iPhone: "add rate limiting to the API".
2. **The orchestrator** reads it, makes a plan and splits it into tasks. A plan that needs your approval comes back to you
   as a card for approval before any code changes.
3. **Each task gets a node**: an agent session in its own git worktree, running Claude Code,
   Codex or Antigravity CLI with your own account. The orchestrator picks the model and the reasoning effort of each
   task, and Alondra runs it on one of your accounts. A task that depends on another waits until
   that one has landed; the rest work in parallel, within what your Mac and your plans allow.
4. **Cards bring you in only when needed.** A node that has a question, wants a plan approved or
   opens a pull request puts one card in front of you. Nothing else interrupts you.
5. **Alondra merges and cleans up.** When you accept a delivery it merges the pull request and
   removes the task's worktree.

By design, every task and node has one visible state, and a task waits only for capacity or for you.
A task that gets stuck anyway is a bug, and fixing those is part of the work.

## How it works

| Piece | What it is |
|---|---|
| `alondrad` | The daemon: runs 24/7 under launchd, keeps the state in SQLite and serves the API |
| Orchestrator | Turns requests into plans and tasks; runs only when there is work, never as an idle process |
| Nodes | One agent session per task, in its own worktree, through the Claude Agent SDK host, Codex or Antigravity CLI |
| Cards | Questions, plans, permissions and deliveries, each decided from the card alone |
| `alondra` | The CLI and TUI, and the MCP server the nodes use to ask you things |
| iPhone and Mac apps | The same cards and tasks, with push notifications |

Only sessions that Alondra launches take part: a Claude session you start in your own terminal has
no plugin, no task and no card. The design, from the daemon's state model to the read side the
screens use, is in [`docs/architecture/overview.md`](docs/architecture/overview.md).

## Features

### From a backlog to merged pull requests

- **A queue of requests.** Send requests as they come to you, in your own words or from a GitHub issue. The
  orchestrator turns each one into a plan and the plan into tasks, and asks you to approve the plan
  before any code is written when the work calls for it.
- **Priorities and dependencies.** Tasks start by priority, then by age. One that depends on another
  waits until that one has landed; the ones with nothing between them run at the same time.
- **Schedules.** A request can repeat every few hours, days or months, every week, or run once at a set
  time: a dependency update, a weekly review of open issues.
- **Merging and cleaning up.** You accept a delivery and Alondra merges the pull request and removes the
  worktree. A conflict or a failed check goes back to the agent that wrote the change. You can also let
  a project or a request merge on its own once its checks pass.
- **Deciding and doing stay apart.** Only the orchestrator creates tasks. An agent does its own task,
  and something it sees outside it goes to the orchestrator as a suggestion.

### Work spread over your accounts

- **Several accounts of each provider.** Connect the Claude, Codex and Antigravity accounts you have.
  By default a new task goes to the account whose quota would be lost first when it resets, among
  those that offer its model and have enough left to finish a task; you can set a fixed order
  instead. An account whose plan has run out is passed over.
- **When an account runs out halfway.** The task waits for the quota to come back and goes on by itself.
  If you turn it on in Settings, Alondra moves it to another account that can go on with it instead.
- **Model and effort per task.** The orchestrator picks a model and a reasoning effort for each task
  from what your accounts offer, and records why. You can choose the model, the effort and the account
  yourself. A decider that learns from the results of past tasks is coming soon.

### Paced to your Mac

- **As many agents as fit.** Alondra works out how many agents can work at once from the Mac's memory
  and what an agent has been measured to use, or you set the number. A task that waits for you
  or for another task leaves its place to the next one.
- **Memory and disk before each start.** An agent starts only when there is memory for it and disk for
  what builds of that project have taken before. While it waits, the task says what is missing.
- **Worktrees that share files.** A new worktree shares on disk the files it has in common with one
  already open, so it takes the space of what is different.
- **Only the tests it needs.** In a project with Probata specs, Alondra brings an accepted pull request
  up to date and, before merging it, runs just the tests that update left without a valid result, one
  pull request at a time.

### Executable specs

- **Rules that run.** In a project that turns specs on, each rule says what the software does and is
  tied to the test that proves it, or to a judgment when no test can. `alondra spec run` runs the
  tests whose result no longer holds, and `alondra spec validate` lists every rule still without proof.
- **Approved before the code.** The agent proposes the specs with its plan, and you read and approve
  them on the same card, with their diagrams and mockups.
- **Checked by another agent.** In work done in stages one agent writes the plan, another builds it and a
  third checks the result against the specs. A delivery with a rule still to validate is refused.
- **Built on Probata.** [Probata](https://github.com/bitomule/probata) is an open spec framework by the
  author of Alondra, still in its first versions, and the one this repository uses. A project chooses it
  with `engine = 'probata'`; without that line Alondra uses its own, earlier engine.
  [Turn specs on in a project](docs/enable-specs.md) has the steps for that one.

### Encrypted remote access

- **The work stays on your Mac.** `alondrad` runs your agents, keeps the state and serves your devices:
  the terminal, the Mac app and the iPhone app. Alondra Cloud is only a control plane (accounts,
  pairing, push, a relay).
- **Remote access without a VPN.** Away from home your iPhone reaches your Mac over a direct
  connection when the network allows it, and through the relay when it does not. There is nothing
  to install on either side: no Tailscale, no port forwarding to set up.
- **End-to-end encryption between your devices.** Requests and answers are sealed on one device and
  opened on the other. The relay carries bytes it cannot read.
- **More than one Mac.** Pair your iPhone with each of your Macs and switch between them in the
  app. Using several at once from one screen is coming soon.

### Decisions, not conversations

- **An inbox of cards.** A card is one thing: a question, a plan, a permission or a finished pull
  request, with all its context. You answer it from any of your devices and the answer reaches the agent
  that asked. You never read the agents' conversations: a task shows what its agent is doing and the last
  thing it said.
- **Review where you are.** A pull request card says what the task did and how its checks went. You
  accept it, ask for changes, or open the pull request on GitHub.
- **Metrics.** Settings › Metrics on the iPhone and the Mac, `Shift+M` in the TUI and
  `alondra metrics` show how your tasks went, by model and effort and by project: how many were
  done with no rework, the rounds of changes and your interventions, the provider's estimate of
  their cost, tokens, steps, and the time spent working, waiting for you and queued. The
  orchestrator reads the same numbers when it picks a model.
  `alondra metrics specs` adds what work with approved specs cost and how it went, by specs level
  and by the model that implemented it. `alondra metrics search` counts how often the orchestrator
  and the agents search the work already finished.
  <!-- implements: finished-work/usage -->
- **MCP servers in one place.** Settings on the Mac and the iPhone lists the MCP servers your agents
  use and what each offers, and lets you remove one you added to your own settings. Authorizing a
  server from a device other than the Mac is coming soon.

### Providers and sign-in

Alondra supports **Claude** (through Claude Code), **Codex** and **Antigravity** (through
Antigravity CLI, `agy`), alone or together, with several accounts of each. The orchestrator runs on
Claude or Codex; nodes run on any of the three.

Agent sessions use your Claude Code or Codex login. You can use an existing profile or add an
account through the provider's native sign-in. Claude Code owns its tokens; Alondra's Codex
sign-in flow can publish credentials to the selected profile and Keychain. The
[credential inventory](docs/on-your-mac.md#credentials-and-authority) explains those boundaries.

An Antigravity account signs in with your Google account or Gemini Enterprise through `agy`, or
uses a Gemini API key or a Google Cloud project. A key you enter in the app or with
`alondra accounts set-key` stays in a `0600` file of the account's folder, and only that account's
`agy` receives it. Alondra shows each account's models and usage.

## Alondra Cloud

Alondra Cloud connects your devices: accounts, pairing, push notifications and a
relay for when your iPhone cannot reach your Mac directly. Access opens little by little: join the
waiting list at [getalondra.com](https://getalondra.com).

On the same Wi-Fi your devices connect directly to your Mac, with no account. The
relay is in this repository; Alondra Cloud's accounts are not.

Either way the work happens on your Mac, and the traffic between your devices is end-to-end
encrypted.

## Privacy

Alondra Cloud is a control plane. It does not run your agents and does not read your work.

What passes through it:

- your account (sign-in identity and email);
- the registry of your devices: device IDs, public keys and the endpoint IDs used to connect them;
- push notification tokens, and the push messages themselves, sealed for each device (a generic
  fallback text is used when a device cannot open them);
- connection metadata the relay sees by necessity: addresses, timing and how many bytes it carried.

What Alondra Cloud cannot read:

- your code, repositories and worktrees;
- task and card contents, plans, diffs, transcripts and attachments, which travel between your
  devices end to end, as sealed envelopes the relay carries without being able to open them;
- your Claude, Codex and Antigravity credentials: local provider profiles, Keychain and the
  `0600` key file of an Antigravity account hold them, and the provider tools use them to authenticate directly with their services. See the
  [credential inventory](docs/on-your-mac.md#credentials-and-authority).

How devices talk to a Mac is in [the device protocol](docs/iroh-protocol.md); report anything that looks
wrong under [`SECURITY.md`](SECURITY.md).

## FAQ

**Does it replace Claude Code or Codex?** No. It launches them and adds what they lack across many
sessions: one place for all the questions, a state per task, pull requests and worktrees handled
for you.

**Does my code leave my Mac?** Agents can send it to your providers (Anthropic, OpenAI), GitHub
and the integrations you configure, as if you ran those tools yourself. Alondra Cloud cannot
read your code. See the [connection inventory](docs/on-your-mac.md#connections).

**Do I need an account with Alondra?** Not on the same network. Reaching your Mac from your iPhone
away from home goes through Alondra Cloud.

**Which platforms?** The daemon, CLI and TUI need an Apple Silicon Mac. The apps are for iPhone
and Mac. They are in alpha and come with access to Alondra Cloud: join the waiting list at
[getalondra.com](https://getalondra.com).

**Where are the logs and settings?** In `~/.alondra/`. `alondra doctor` says what works and how to
fix what does not.

## Documentation

- [`INSTALL.md`](INSTALL.md): install, apps, troubleshooting
- [What Alondra does on your Mac](docs/on-your-mac.md): programs, files, connections and an audit prompt
- [`docs/architecture/overview.md`](docs/architecture/overview.md): how the pieces fit
- [The device protocol](docs/iroh-protocol.md): how devices talk to a Mac
- [`docs/building-from-source.md`](docs/building-from-source.md): build it yourself
- [`docs/running-tests.md`](docs/running-tests.md): run the tests

## Contributing

Pull requests go straight to this repository. Read [`CONTRIBUTING.md`](CONTRIBUTING.md) first, and
the [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md). Bugs and ideas are issues here; hangs and
crashes go to [bitomule/alondra-issues](https://github.com/bitomule/alondra-issues); security
reports go through [`SECURITY.md`](SECURITY.md).

## License

Alondra is released under the [Elastic License 2.0](https://www.elastic.co/licensing/elastic-license)
(ELv2, SPDX `Elastic-2.0`). The full text is in [`LICENSE.md`](LICENSE.md); the notices for the software Alondra
includes are in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).

- **You may** use it, copy it, modify it and distribute it, for yourself, inside your company or
  for a client.
- **You may not** offer Alondra to others as a hosted or managed service that gives them a substantial
  part of its features.
- For a permission or a commercial license, write to
  [licensing@getalondra.com](mailto:licensing@getalondra.com).

This is source-available, not an OSI-approved open source license.

The Claude Agent SDK that Alondra downloads when it builds is Anthropic's, under Anthropic's own
terms, and is not covered by this license.

### Trademark

"Alondra" and the Alondra logo are not licensed. The license covers the code, not the name or the
logo: forks and derived services must use another name and another logo. A project that builds on Alondra and
uses "Alondra" in its name should say that it is not affiliated with this project.

Copyright 2026 David Collado Sela.
