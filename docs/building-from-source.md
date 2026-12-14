# Building Alondra from source

For building Alondra from this repo instead of installing it with Homebrew
(`brew install bitomule/tap/alondra`, see [`INSTALL.md`](../INSTALL.md)). Every step ends with a
**Check**: run it and compare with **Success** before going on. Where a step needs the human
(Apple account, iPhone, a secret key), stop and ask.

What gets installed:

| Piece | Where |
|---|---|
| `alondrad`, the daemon (24/7 HTTP server, SQLite) | `~/.local/bin/alondrad`, run by launchd through `~/.alondra/bin/alondrad-launcher` |
| `alondra`, the CLI/TUI and the nodes' MCP server | `~/.local/bin/alondra` |
| Settings, database, logs, APNs key | `~/.alondra/` |
| Claude Code plugin `alondra` | this repo, registered as the marketplace `alondra`; alondrad loads it only into the sessions it launches, never into every session |
| iOS app (on the iPhone) and Mac app | built here with Bazel, signed with your Apple team |

Nothing comes from Homebrew or TestFlight except the generic tools in step 1. Keep the
defaults for the install folder (`~/.local/bin`) and the port (`47800`): the plugin's hooks
and its `bin/alondra` wrapper point to them.

Run every command from the root of the repo unless a step says otherwise.

To only compile and test, without installing anything or signing an app, steps 1 and 2's
`make build` and `make test` are enough: they need no Apple account, no profiles and no
account on any build cache.

## 1. Requirements

- macOS 26 or later on Apple Silicon.
- Xcode 27 or later (it ships Swift 6.4, which `Package.swift`'s `swift-tools-version:6.4` requires),
  opened once (licence accepted), with its command line tools selected.
- [Homebrew](https://brew.sh) only to get the generic tools below.
- `bazelisk` (it downloads the Bazel version pinned in `.bazelversion`). You do **not** need
  Rust for Alondra: Bazel's `rules_rust` downloads its own toolchain.
- Claude Code with background sessions (`claude --bg`), logged in.
- `tmux` (Alondra wakes stopped nodes through it), `gh` (logged in) and `jq`.

```bash
xcode-select --install 2>/dev/null; sudo xcodebuild -license accept
brew install bazelisk tmux gh jq
```

Nothing else is installed by hand to build and test. Bazel downloads, checks against a pinned hash
and keeps in its output base the program the tests need besides the toolchains, and the first
Bazel command of a checkout puts it on `PATH` as launchers in `~/.local/bin` (keep it on `PATH`;
[`bazel/env/README.md`](../bazel/env/README.md)):

- `simpool`, which leases the iOS simulators the snapshot tests run on. The runner finds the pinned
  one through `SIMPOOL_BIN`, which the build sets, with no `simpool` of your own installed.

Its version is in `bazel/env/tools.bzl`, the only place to change it.

**Check**

```bash
uname -m; sw_vers -productVersion; xcodebuild -version | head -1; xcode-select -p
bazelisk --version; tmux -V; gh auth status 2>&1 | head -3; jq --version
claude --version; claude --help | grep -c -- '--bg'
```

**Success:** `arm64`; macOS `26.x` or later; `Xcode 27.x` or later; a path inside
`Xcode*.app/Contents/Developer` (not `/Library/Developer/CommandLineTools`: if so, run
`sudo xcode-select -s /Applications/Xcode.app`); `bazel 8.4.2` (run it from the repo, it reads
`.bazelversion`); `tmux 3.x`; gh logged in (if not: `gh auth login`); `jq-1.x`; a Claude Code
version and a number ≥ 1.

### Apple tests need Xcode 27 *selected*, not only installed

The Swift tests embed rpaths through `/var/db/xcode_select_link`, the link `xcode-select` keeps.
With `DEVELOPER_DIR` pointing at Xcode 27 while `xcode-select -p` names another Xcode or the
command line tools, the rpaths still go through the old selection: `DEVELOPER_DIR` alone is not
enough. Select it, once:

```bash
sudo xcode-select -s /Applications/Xcode.app    # the Xcode 27 or later you installed
```

The selected toolchain also decides how the Swift packages resolve: when it is older than
Swift 6.4, they resolve to the old `swiftpkg_xctest_dynamic_overlay` repository (the former name of
`swiftpkg_swift_issue_reporting`, the one `MODULE.bazel` declares). Selecting Xcode 27 fixes both.

**What an older selected Xcode breaks.** Xcode 27.0 is enough: `--xcode_version=27.1` in `build:ci`
only pins what CI runs. With Xcode 26.x selected (Swift 6.3, older than the tools version 6.4 of
`Package.swift`):

- A Swift package that ships a manifest for Swift 6.0 (the file named `Package`, `@swift-6.0`, `.swift`) next to a tools-6.4 `Package.swift`
  (swift-case-paths, swift-clocks, swift-perception, swift-composable-architecture and others)
  is described from the old manifest, so its generated `BUILD.bazel` depends on
  `@swiftpkg_xctest_dynamic_overlay`, which `Package.resolved` does not pin. Analysis fails with
  `No repository visible as '@swiftpkg_xctest_dynamic_overlay' from repository
  '@@rules_swift_package_manager++swift_deps+swiftpkg_swift_case_paths'`.
- `AlondraLiveActivityBundle.swift` reads `isDynamicIslandLimitedInWidth`, which is
  `@available(iOS 27.0)`: the iOS 26.x SDK does not have it and the compile fails. The code guards
  the use with `#available(iOS 27, *)`, which does not help a compiler that has no such symbol.
- The Swift Testing suites abort at load with `dyld: Symbol not found ... Testing.framework`,
  because the test host links the `Testing.framework` of the *selected* Xcode.
- `//:sourcekit_lsp_workspace_test` waits its whole 60 s: the `sourcekit-lsp` of that Xcode never
  starts the build server for a tools-6.4 `Package.swift`. The test runs with an empty environment,
  so `DEVELOPER_DIR` cannot rescue it.

Passing `--xcode_version=27.0` and `--repo_env=DEVELOPER_DIR=<Xcode 27>/Contents/Developer` makes
the snapshot suites and `//apple:AlondraLiveActivity` build and pass, but not the Swift Testing
suites or the SourceKit-LSP test: only a selected Xcode 27 does.

**A checkout whose output base fetched the Swift packages under an older Xcode keeps the wrong
`BUILD.bazel` files** (Bazel does not refetch a repository when the selected Xcode changes). A new
checkout fetches them with whatever is selected at that moment. After selecting Xcode 27, regenerate
them in that checkout, from its root (it touches no other checkout's output base):

```bash
repos=$(python3 -c 'import json; print(" ".join("--repo=@@rules_swift_package_manager++swift_deps+swiftpkg_" + pin["identity"].replace("-", "_") for pin in json.load(open("Package.resolved"))["pins"]))')
bazelisk fetch --force $repos
```

**Success:** it ends with `All requested repos fetched successfully`, and
`grep -c xctest_dynamic_overlay "$(bazelisk info output_base)/external/rules_swift_package_manager++swift_deps+swiftpkg_swift_case_paths/BUILD.bazel"`
prints `0`.

## 2. Build and install alondra and alondrad

The first build downloads Bazel, the Rust toolchain and the crates: several minutes. The
repository does not read any remote build cache unless you pass `--config=buildbuddy`.

Third-party crates and test crates compile from scratch and are cached, so a second checkout reuses
the first's. The libraries and binaries of this repository compile incrementally: an edit after the
first build recompiles only what changed in each crate it reaches. Their state takes about 7 GB inside
Bazel's output base
(`bazelisk info output_base`), next to everything else Bazel builds, and is never cached; `bazelisk
clean --expunge` deletes it with the rest of the output base, and `make clean-incremental` drops it
alone if rustc fails with an internal error that names the incremental state. Releases never build
incrementally (`--config=release`).

```bash
make install
```

`make install` builds the CLI, the daemon and the Mac app, then copies `alondra` and
`alondrad` to `~/.local/bin`. Put that folder on `PATH` if it is not:

```bash
grep -q '.local/bin' ~/.zshrc || echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.zshrc
export PATH="$HOME/.local/bin:$PATH"
```

**Check**

```bash
command -v alondra alondrad; alondra --help | head -3; alondra config list
```

**Success:** both paths in `~/.local/bin`; the help text; `alondra config list` prints the settings
in effect (defaults at this point: `port = 47800`, `listen = 127.0.0.1`).

## 3. Configure: `alondra`

`alondra` on a Mac never set up runs the setup wizard: it asks for the projects folder (the one
you run it from is the default) and whether to turn on the relay, writes
`~/.alondra/config.toml`, installs the launchd service
(`~/Library/LaunchAgents/dev.alondra.alondrad.plist`) and adds this repo as a Claude Code plugin
marketplace (alondrad finds the plugin there and loads it into each session it launches). It
does not enable the plugin for every Claude session; if an older install did, it turns that off
with `claude plugin disable alondra@alondra --scope user`, which sets
`"enabledPlugins": {"alondra@alondra": false}` in `~/.claude/settings.json`.
Without a terminal, `alondra doctor --fix --no-input` does the same and never asks; plain
`alondra doctor` shows what it would change without changing anything.

Then set the values the wizard does not ask:

- `name`: the human's first name. The nodes address them by it.
- For the iPhone to reach this Mac on the same Wi-Fi: `listen 0.0.0.0` and
  `public_url http://<LocalHostName>.local:47800`, where `<LocalHostName>` is
  `scutil --get LocalHostName`. Anyone on that network can reach the port; use it on a network
  you trust. For access from outside home see step 6 instead.

```bash
alondra doctor                      # what it would change
alondra doctor --fix --no-input     # or plain `alondra` in a terminal
H=$(scutil --get LocalHostName)
alondra config set name "<first name>"
alondra config set listen 0.0.0.0
alondra config set public_url "http://$H.local:47800"
```

`config set listen` restarts the daemon so it listens on the new address.

**Check**

```bash
alondra config list; curl -s http://127.0.0.1:47800/v1/health | jq .config; alondra doctor
```

**Success:** `alondra config list` shows your `name`, `listen = 0.0.0.0`, `public_url`; the health
answer has the same values; `alondra doctor` shows ✓ for `config`, `alondrad`, `launchd`,
`claude`, `plugin`, `tmux`. Expected at this point: `!` for
`apns` (step 4) and `pairing` (step 5). Only the sessions Alondra launches load the plugin;
any other Claude session never talks to Alondra.

### Keep private names out of public pull requests

Add a top-level `private_names` list to your personal `~/.alondra/config.toml`
(`$ALONDRA_HOME/config.toml` when that variable is set), before any TOML table.
For example, these names are fictional:

```toml
private_names = ["example-private-project", "Example Device"]
```

Use names of repositories, apps or machines that must stay private. Keep this list in
your personal configuration, outside the repositories your nodes work on. The default
is an empty list; remove the key or set `private_names = []` to clear it. Entries must
not be blank. Edit the file directly; this setting is not a `config set` key.
Changes apply to the next delivery without restarting the daemon.

Before accepting a node's final delivery, Alondra checks every open PR included in it.
For repositories GitHub identifies as public, it searches the PR title, description,
changed paths and added diff lines for each literal name, ignoring case and surrounding
whitespace in the configured entry. A substring is enough to match, including a name
inside a URL. Deleted and unchanged lines are not searched, so a node can remove a name
already present in the repository.

A match returns `private_names_in_public_content` to the node, naming what to remove
and where. An unreadable configuration, unknown visibility, failed or incomplete read,
or a diff larger than 2 MiB also prevents delivery. If the PR changes while it is read,
the node must deliver again. With an empty list, no extra GitHub reads are made;
private and internal repositories are not checked for names.

This check runs when the node delivers its work in Alondra. It does not prevent an
earlier push or PR creation from publishing the content, remove previous disclosures,
or detect names absent from the list. It supplements the node's editorial review.

## 4. Notifications with your own Apple developer account

This needs a paid Apple Developer Program membership. Pick a bundle ID prefix you own, e.g.
`com.<you>.alondra`. Two IDs are used:

| What | Bundle ID |
|---|---|
| iOS app and Mac app (the Mac is not signed with a profile, no portal work) | `com.<you>.alondra` |
| Notification service extension | `com.<you>.alondra.NotificationService` |

### 4a. Bundle IDs, push, certificate, device, profiles

With the [`asc`](https://github.com/rudrankriyam/App-Store-Connect-CLI) CLI, if installed and
logged in (`asc auth status`):

```bash
asc bundle-ids create --identifier com.<you>.alondra --name "Alondra" --platform IOS
asc bundle-ids create --identifier com.<you>.alondra.NotificationService --name "Alondra Notification Service" --platform IOS
asc bundle-ids capabilities add --bundle <app bundle resource id> --capability PUSH_NOTIFICATIONS
asc devices register --name "<iPhone name>" --udid <iPhone UDID> --platform IOS   # UDID: xcrun devicectl list devices --columns hardwareProperties.udid
asc certificates list --certificate-type DEVELOPMENT                               # reuse one whose private key is in this Mac's keychain
asc profiles create --name "Alondra Development" --profile-type IOS_APP_DEVELOPMENT \
  --bundle <app bundle resource id> --certificate <cert id> --device <device id>
asc profiles create --name "Alondra NotificationService Development" --profile-type IOS_APP_DEVELOPMENT \
  --bundle <extension bundle resource id> --certificate <cert id> --device <device id>
asc profiles download --id <app profile id> --output ~/.alondra/signing/Alondra_Development.mobileprovision
asc profiles download --id <extension profile id> --output ~/.alondra/signing/Alondra_NotificationService_Development.mobileprovision
```

(`asc bundle-ids list` gives the resource IDs. If the `asc-signing-setup` skill is available
it covers these commands in detail.)

Without `asc`, on https://developer.apple.com/account/resources: Identifiers → + → App IDs →
the two IDs above, with **Push Notifications** checked on the app one; Devices → + → the
iPhone's UDID; Profiles → + → iOS App Development, once per ID, with your Apple Development
certificate and the iPhone; download both into `~/.alondra/signing/` with the file names above.

The repository holds no profiles. Bazel reads them from your signing folder, `~/.alondra/signing`
(set `ALONDRA_SIGNING_DIR` to use another one), so `mkdir -p ~/.alondra/signing` and download
the profiles there instead of into the checkout.

A signing certificate with its private key must be in the login keychain. If there is none:
Xcode → Settings → Accounts → your team → Manage Certificates → + → Apple Development.

**Check**

```bash
security find-identity -v -p codesigning | grep "Apple Development"
for p in ~/.alondra/signing/*.mobileprovision; do security cms -D -i "$p" | plutil -extract Entitlements.application-identifier raw -; security cms -D -i "$p" | plutil -extract Entitlements.aps-environment raw -; done
```

**Success:** at least one `Apple Development` identity; for each profile `<TEAMID>.<bundle id>`
matching the table, and `development` for the app profile (the extension profile has no
`aps-environment`; an error on that line for it is fine).

### 4b. Notifications

Notifications reach the iPhone through the Alondra relay, which holds the APNs key:

```bash
alondra relay on
```

It signs in in the browser, registers this Mac and restarts the daemon.

**Check:** `alondra relay status` says it is on and with which account.

### 4c. Signing file and the apps

```bash
cp signing/signing.example.bzl ~/.alondra/signing/signing.bzl
```

Edit `~/.alondra/signing/signing.bzl`: `IOS_BUNDLE_ID = "com.<you>.alondra"`; keep the
other lines, which derive `.NotificationService` and `.LiveActivity` from it and name the profiles
downloaded in 4a. The team comes from the profiles (or from a `TEAM_ID = "..."` line you add).
The entitlements and the push Keychain group are generated from these values at build time, so
no file in `apple/` names a bundle id or a team.

Build and install the iOS app on the iPhone (USB or same Wi-Fi, unlocked, Developer Mode on:
Settings → Privacy & Security → Developer Mode):

```bash
bazelisk build //apple:AlondraiOS --ios_multi_cpus=arm64
IPA=$(bazelisk cquery --output=files //apple:AlondraiOS --ios_multi_cpus=arm64 2>/dev/null | grep '\.ipa$')
rm -rf /tmp/alondra-ipa && unzip -q "$IPA" -d /tmp/alondra-ipa
xcrun devicectl list devices
codesign -dvv /tmp/alondra-ipa/Payload/Alondra.app 2>&1 | grep -E '^Identifier|TeamIdentifier'
xcrun devicectl device install app --device <iPhone name or id> /tmp/alondra-ipa/Payload/Alondra.app
```

`--ios_multi_cpus=arm64` is required: without it Bazel builds for the simulator, unsigned. The
`codesign` line must show your bundle ID and your team, not `TeamIdentifier=not set`.

Build and install the Mac app in `~/Applications` (it opens at the end):

```bash
make mac
```

**Check**

```bash
xcrun devicectl device info apps --device <iPhone> 2>/dev/null | grep -i alondra
ls ~/Applications/Alondra.app
```

**Success:** the iPhone lists `com.<you>.alondra`; the Mac app exists and is open. On the
iPhone, open Alondra and allow notifications. If iOS says the developer is untrusted:
Settings → General → VPN & Device Management → trust it.

## 5. Pair the iPhone

Open Alondra on the iPhone on the same Wi-Fi: it finds this Mac, both screens show the same
code, and you allow it on the Mac (the Mac app, the TUI or `alondra device approve <id>`). A
device that is not on this network gets an invitation through the relay: `alondra device invite`.

**Check**

```bash
alondra device list; alondra doctor
```

**Success:** the iPhone is listed; `alondra doctor` is all ✓ and exits with code 0. Last
proof: `claude --bg --name "test/alondra" -- "Use the alondra ask tool to ask me yes or no."`
makes the question appear on the iPhone with a notification.

## 6. Remote access (optional)

- **Same Wi-Fi:** what step 3 set up (`listen 0.0.0.0`, `http://<LocalHostName>.local:47800`).
- **Outside home: Tailscale.** Install Tailscale on the Mac and the iPhone, same tailnet. Serve
  the daemon over HTTPS (the iOS app only allows plain HTTP to local names and IPs, so a
  `*.ts.net` name needs HTTPS). The daemon can go back to listening only on this Mac:

  ```bash
  tailscale serve --https=443 --bg localhost:47800     # accept enabling HTTPS if it asks
  alondra config set listen 127.0.0.1
  alondra config set public_url https://<mac>.<tailnet>.ts.net
  ```

  **Check:** from the iPhone with Wi-Fi off, the app loads its tasks;
  `curl -s https://<mac>.<tailnet>.ts.net/v1/health | jq .ok` from any tailnet device.

## 7. Troubleshooting: `alondra doctor`

`alondra doctor` (or `--json` for agents) prints one line per check, and under each failure the
command that fixes it. It exits with 1 when any check is ✗.

| Check | ✗ / ! means | Fix |
|---|---|---|
| `config` | `~/.alondra/config.toml` missing (! defaults) or invalid (✗) | `alondra doctor --fix`; or fix/remove the file |
| `alondrad` | ✗ the daemon does not answer on the port. ! it answers with other settings than `config.toml` | `alondra doctor --fix`, `tail ~/.alondra/alondrad.log`; ! → `launchctl kickstart -k gui/$(id -u)/dev.alondra.alondrad` |
| `hooks` | the port is not 47800, so the plugin's hooks miss the daemon | remove `port` from `config.toml` and `ALONDRA_PORT` |
| `launchd` | ✗ service not loaded; ! loaded but stopped (usually a crash at start), disabled in launchd (also while the daemon runs: it would not start after restarting the Mac), the daemon was started by hand, the daemon runs another version than the installed `alondrad`, or a daemon holds the HOME without answering and launchd has no job for it | `alondra doctor --fix`; read `~/.alondra/alondrad.log` |
| `login-item` | ! macOS has Alondra turned off in System Settings > General > Login Items & Extensions (read from ServiceManagement's status of the LaunchAgent plist, which asks for no authorization; nothing is said unless it reports the item needs approval) | turn it on under Allow in the Background; `--fix` cannot |
| `ledger-driver` | ! the clone you run it in registers a specs ledger merge driver whose program does not exist, so merging `specs/ledger/` stops on a conflict (nothing is said in a clone with no driver or a working one) | `make ledger-merge-driver` |
| `claude` | Claude Code is not on `PATH` | install Claude Code |
| `plugin` | ✗ the marketplace is not registered, so alondrad cannot load the plugin into its nodes; ! the plugin is enabled for every Claude session | ✗ → run from the repo: `claude plugin marketplace add "$PWD"`; ! → `alondra doctor --fix` (or the `claude plugin disable … --scope …` doctor prints) |
| `tmux` | tmux missing: stopped nodes cannot be woken | `brew install tmux` |
| `apns` | ! no relay: no notifications | `alondra relay on` (step 4b) |
| `apns push` | Apple rejects the push (403) or answers oddly | `alondra doctor --deep --test-push`; check `alondra relay status` |
| `pairing` | no paired device | step 5 |
| `startup` | ✗ the daemon is down because its last starts failed; after 3 failures in a row launchd retries every few minutes instead of every 10 seconds | read the reason and `~/.alondra/alondrad.log`; installing a fixed binary (`alondra update`) retries at once |
| `upgrade` | ! a newer binary was installed but failed its startup check (`alondrad --preflight`), so the running version was kept | wait for a fixed release, then `alondra update` |
| `update` | ! a newer release exists, or an automatic update (`auto_update`) failed | `alondra update` |

### Upgrades restart the daemon by themselves

When launchd runs the daemon, it checks every minute whether the file at the path the launcher
started (for Homebrew, `/opt/homebrew/opt/alondra/bin/alondrad`) was replaced. launchd runs the
launcher at a fixed path so macOS keeps the Local Network permission across updates; it passes the daemon's exit on, so
launchd restarting the job restarts the daemon. The new binary
first runs `alondrad --preflight`, which loads the configuration and replays the stored state
on a private copy of `~/.alondra`, changing nothing. Only if that passes does the daemon release
the hooks it holds and exit, and launchd starts the new version. A binary that fails preflight
is not started: the old daemon keeps running and `alondra doctor` shows why. A daemon started
by hand, outside launchd, is never restarted, and nothing brings it back if it stops: `alondra
doctor` warns about it. `alondra doctor --fix` puts it back under launchd with its nodes running:
it enables the job and loads it, the daemon launchd starts waits for the HOME, and only then the
daemon started by hand leaves. If launchd refuses the job, that daemon keeps running and doctor
shows the error.

`--fix` also restarts a daemon that runs another version than the installed `alondrad`, under
launchd too: once the installed binary passes `alondrad --preflight` it sends the daemon SIGUSR1,
which exits with 75 and leaves the SDK hosts running for the daemon launchd starts (`launchctl
kickstart -k` would stop them). A daemon that holds the HOME without answering, with no job loaded,
is asked to leave the same way and ended if it does not, once you agree. Every `--fix` that starts
the service ends by checking that `/daemon` answers with the installed version and that launchd
runs it. Whether turning the Login Items switch off also disables the job in launchd has not been
checked: doctor reports the switch and the launchd state separately.

While the daemon is older than the CLI, as in every upgrade until it restarts, a card a node sends
that the daemon refuses waits up to an hour and goes again, as the same command, once the daemon
runs the same version. After that the node hears `version_mismatch` with both versions.

### Staying up to date

With a Homebrew install (`brew install bitomule/tap/alondra`), `alondra update` runs
`brew upgrade bitomule/tap/alondra`, says so when there was nothing newer, waits up to 90
seconds until the daemon reports the new version (or reports why the new binary failed its
startup check) and ends with the `alondra doctor` lines. `alondra update --check` only says
whether a newer release exists. A daemon from before self-restart is checked with
`alondrad --preflight` and restarted through launchd once. So is a daemon that remembers the
new binary failing its startup check: running `alondra update` again checks it anew, and the
daemon itself tries a rejected binary again every 10 minutes, so a cause that is gone (a stray
file in HOME) no longer holds the upgrade back. A source install (`make install`)
is updated from its checkout instead.

The daemon looks for new releases (the `alondra-v*` releases of `bitomule/homebrew-tap`) when
it starts and every 6 hours; `alondra doctor`, the TUI header and the overview JSON (`update`)
show the running version, the newest release and any binary that failed preflight. To install
new releases without asking, add to `~/.alondra/config.toml`:

```toml
auto_update = true
```

The daemon then runs `brew upgrade bitomule/tap/alondra` itself once per new version. A failed
upgrade (no network, Homebrew busy) is tried again three times, 30 minutes, 2 hours and 8 hours
later; after that it waits for the next version. It logs each outcome in
`~/.alondra/alondrad.log` (`alondra doctor` shows a failure and whether it will be tried again)
and restarts into the new binary as described above. It only does this when launchd runs a Homebrew install.

Other problems:

- **`alondra doctor --fix` says it is not touching something:** another launchd plist already
  runs `alondrad`. Read the line it prints and remove the other service.
- **The build fails on signing** (a missing `signing.bzl` makes Bazel use `signing/signing.example.bzl`):
  `signing.bzl` names a profile file that is not in your signing folder, or the profile does
  not include this iPhone or your certificate. Redo 4a.
- **The iPhone cannot reach the Mac on Wi-Fi:** `curl http://<LocalHostName>.local:47800/v1/health`
  from the Mac must answer; allow incoming connections to `alondrad` if the macOS firewall
  asks; the iPhone must allow Local Network access for Alondra (Settings → Privacy).
- **Logs:** `~/.alondra/alondrad.log`, and `alondrad.log.1` with the lines before it reached
  48 MB. The daemon rotates it itself; `tail -F` keeps following it across a rotation.
