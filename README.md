<div align="center">

<img src="assets/logo.svg" alt="Lightguard logo" width="420">

# lightguard

**A local-first memory pressure monitor and safety assistant for Linux.**

Understand what is using memory, spot pressure before it becomes an OOM event, and review cleanup options before anything is stopped.

![Lightguard TUI dashboard](assets/hero.png)

[Features](#what-lightguard-does) · [Demo](#see-it-in-action) · [Install](#install-from-source) · [Docker](#docker-host-integration) · [Releases](#releases) · [Contributing](#contributing-and-support)

[![CI](https://github.com/scorpikhemraj/lightguard/actions/workflows/ci.yml/badge.svg)](https://github.com/scorpikhemraj/lightguard/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/scorpikhemraj/lightguard)](https://github.com/scorpikhemraj/lightguard/releases)
![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)
![Platform: Linux](https://img.shields.io/badge/platform-Linux%20%7C%20Ubuntu-orange.svg)
![Language: Rust](https://img.shields.io/badge/language-Rust-orange.svg)

</div>

**Quick install (Debian/Ubuntu):**

```bash
curl -fLO https://github.com/scorpikhemraj/lightguard/releases/download/v0.1.0/lightguard-0.1.0-amd64.deb
sudo apt install ./lightguard-0.1.0-amd64.deb
```

Other distributions can build from source or use the tarball; see [Install](#install-from-source) and [Releases](#releases).

> **Default to observe. Review before taking action.** Lightguard is designed to explain memory pressure—not silently kill your apps.

## Why Lightguard?

Linux gives you plenty of raw memory and process data, but it can be hard to turn that into a useful answer when your desktop slows down. Lightguard brings memory, swap, pressure, processes, containers, and recent OOM evidence into one local CLI and terminal dashboard.

It is useful for:

- Ubuntu and Linux desktop users investigating slowdowns or OOM kills
- Developers running Docker containers alongside memory-hungry tools
- People running local AI models, browsers, games, or large builds
- Linux workstation and homelab users who want a quick pressure check

## What Lightguard does

- Reports RAM, swap, memory/CPU pressure (PSI), load, temperature, disk use, and a pressure forecast.
- Lists processes by memory use and groups related browser processes in the dashboard.
- Shows Docker container memory, limits, swap, and CPU when Docker is available.
- Searches local journal data for OOM kills and GNOME session restarts.
- Estimates whether a configured application may fit before you launch it.
- Provides a full-screen TUI and local MCP tools for compatible assistants.
- Uses a replaceable desktop notification rather than stacking repeated alerts.

Forecasts and launch-cost estimates are heuristics based on local measurements/configuration; they are guidance, not guarantees.

## See it in action

The 30-second walkthrough below uses real local output from the binary. It covers version and status, the heaviest processes, a launch estimate, and the TUI.

![Lightguard 30-second demo](assets/demo.gif)

Try the same commands after installation:

```bash
lightguard --version
lightguard status
lightguard top 6
lightguard whatif brave
lightguard tui
```

Example terminal output:

```text
$ lightguard --version
lightguard 0.1.0

$ lightguard status
RAM      1497/7193 MB available, 55% swap used
PRESSURE memory some 0.00 full 0.00 | CPU 1.85 | load 1.38
SYSTEM   56 C, disk 58% used, committed 43868 MB
FORECAST stable (slope 0.0 MB/s, 4 samples)
MODE     observe | interval 2s | cooldown 90s

$ lightguard top 6
PID      USER         RSS(MB) STATE   COMMAND
18886    user             875 S       opencode
8357     user             525 S       brave
8516     user             504 S       brave
16078    user             323 S       brave
18204    user             321 S       brave
7039     user             297 S       brave

$ lightguard whatif brave
brave: NEEDS CLEANUP (estimated cost 1200MB, available 1495MB, cleanup needed)
```

Values depend on your machine and local history. The TUI includes **Apps**, **Containers**, **Usage**, and **Events** views. Assets can be regenerated with `python3 scripts/capture_demo.py`.

## Requirements

- Linux with a stable Rust toolchain to build from source
- `/proc` and cgroup access for process and system metrics
- Optional Docker daemon/socket access for container views and container actions
- Optional `systemd --user` for the background service and memory-capped launches
- Optional `journalctl` for OOM evidence and a desktop notification service with `notify-send` for alerts

Read-only monitoring does not require root. Lightguard is local-first and does not need a cloud account or remote service; building from source downloads dependencies through Cargo.

## Install from source

```bash
git clone https://github.com/scorpikhemraj/lightguard.git
cd lightguard
cargo build --release

mkdir -p "$HOME/.local/bin" "$HOME/.config/lightguard" "$HOME/.config/systemd/user"
install -m 755 target/release/lightguard "$HOME/.local/bin/lightguard"

# Add ~/.local/bin to PATH if needed (for Bash):
# echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.bashrc
# source ~/.bashrc

# Install the example config only if you do not already have one.
if [ ! -e "$HOME/.config/lightguard/config.toml" ]; then
  install -m 644 config.toml.example "$HOME/.config/lightguard/config.toml"
fi

lightguard --version
lightguard status
lightguard tui
```

To run the background user service and desktop notifications, install and start the included systemd user unit:

```bash
install -m 644 lightguard.service "$HOME/.config/systemd/user/lightguard.service"
systemctl --user daemon-reload
systemctl --user enable --now lightguard.service
systemctl --user status lightguard.service
```

Check daemon logs with `journalctl --user -u lightguard -f`. The source-install unit starts the binary from `~/.local/bin/lightguard`; the `.deb` package installs its own unit that uses `/usr/bin/lightguard`.

### Uninstall

```bash
systemctl --user disable --now lightguard.service
rm -f "$HOME/.config/systemd/user/lightguard.service"
rm -f "$HOME/.local/bin/lightguard"
systemctl --user daemon-reload
```

This leaves your configuration and local history in place. Remove `~/.config/lightguard/` or Lightguard's user data separately only if you want to delete them.

## Safety first

The default configuration uses `mode = "observe"`. In observe mode, the daemon samples and reports; it does not automatically terminate processes or stop containers.

Some commands intentionally take action. Read the output and check your configuration before using them:

| Command | Behavior |
| --- | --- |
| `lightguard free` | Dry run: reports potential cleanup; does not execute it. |
| `lightguard enforce-free` | Executes configured cleanup actions. |
| `lightguard restore` | Restarts containers previously stopped by Lightguard. |
| `lightguard kill <pid>` | Terminates one non-root, non-protected user process. |
| `lightguard guard run <command...>` | Tries to launch under a systemd user memory cap; if `systemd-run` fails, the current implementation falls back to launching without that cap. |
| `lightguard maintenance <cmd...>` | Runs cleanup actions, then starts the requested command with reduced scheduling priority. |
| Daemon `mode = "enforce"` | Allows policy-triggered cleanup actions. Do not enable unless you understand and want that behavior. |

Protect important process and container names in `~/.config/lightguard/config.toml`. Review the example configuration before changing mode or using an action command. A memory cap is not a guarantee that a command will complete successfully.

## Command-line

```bash
lightguard --version              # print version and exit
lightguard status                 # memory, pressure, system and forecast
lightguard top 20                 # largest processes
lightguard containers             # Docker container usage (Docker optional)
lightguard oom-log 24             # recent OOM/session-restart evidence
lightguard forecast               # pressure forecast
lightguard whatif brave           # estimate whether an app may fit
lightguard incident-report 24     # local incident summary
lightguard incident-report 24 --format markdown --output incident.md
lightguard doctor                 # check permissions and integrations
lightguard doctor --json          # machine-readable diagnostics
lightguard free                   # dry-run cleanup
lightguard enforce-free           # execute cleanup actions
lightguard restore                # restart containers stopped by Lightguard
lightguard kill <pid>             # terminate one non-protected user process
lightguard guard run <cmd...>     # launch with a memory cap
lightguard maintenance <cmd...>   # clean up, then launch with low priority
lightguard daemon                 # run the policy engine
lightguard tui                    # interactive dashboard
lightguard mcp                    # local MCP stdio server
```

Run `lightguard` with no arguments to see the complete command list. Some commands depend on local system capabilities and permissions; for example, journal access may vary by distribution and user configuration.

### TUI keys

| Key | Action |
| --- | --- |
| `1` / `2` / `3` / `4` | Apps / Containers / Usage / Events |
| `Tab` | Next tab |
| `↑` / `↓` or `j` / `k` | Move selection |
| `PgUp` / `PgDn` / `Home` / `End` | Move by page or jump to the start/end |
| `Enter` | Open details for the selected item |
| `/` | Filter |
| `o` | Change sort |
| `r` | Refresh data |
| `g` | Open the command palette with `launch` prefilled |
| `K` | Terminate the selected non-protected process |
| `N` | Lower the selected process priority |
| `s` | Stop or start the selected container |
| `?` | Help |
| `:` | Command palette |
| `Esc` | Cancel an overlay or clear a filter |
| `q` | Quit |
| Mouse | Select tabs/rows, change sort, and scroll |

The TUI can expose actions. Confirm each action and review what it does before selecting it.

## Configuration

The example config is installed at `~/.config/lightguard/config.toml`. It starts in observe mode and supports protected process/container lists, optional containers, thresholds, notifications, and estimated launch costs.

See [`config.toml.example`](config.toml.example) for all available options. For example, keep monitoring in observe mode and add names you never want considered for cleanup to the protected lists:

```toml
mode = "observe"
protected_processes = ["gnome-shell", "lightguard", "my-important-app"]
protected_containers = ["my-database"]
```

The end of `config.toml.example` has three starting points for gaming, work, and low-memory machines. To use one, copy just its commented TOML settings into `~/.config/lightguard/config.toml` and remove the leading `# ` from each copied line. In an existing configuration, update the matching keys and merge the `[launch_cost_mb]` entries into the existing table.

Each profile uses `observe` mode. Set the protected lists to the actual process and container names on your machine, and tune the example launch estimates to your applications' memory use.

## Docker host integration

Docker is optional and is used only for container information and container cleanup. Lightguard is a host tool: it reads host `/proc`, cgroup, and journal data and talks directly to `/var/run/docker.sock`. It does not need the `docker` CLI for container data.

### Prerequisites

- Docker Engine installed and running on the same host
- Your user can read/write `/var/run/docker.sock`
- Docker cgroup v2 scope data available under `/sys/fs/cgroup/system.slice/` for container CPU statistics

If your user needs socket access, add it to the `docker` group (or configure an equivalent socket ACL), then log out and back in:

```bash
sudo usermod -aG docker "$USER"
docker info
```

> Adding a user to the `docker` group can grant root-equivalent control of the Docker host. Only do this on a workstation you trust, and review protected container names before enabling any action path.

### Configure and try it

```toml
protected_containers = ["my-database", "postgres"]
optional_containers = ["ollama", "playwright", "redis-cache"]
```

```bash
docker info
lightguard containers
lightguard free              # dry run only
lightguard tui               # open the Containers view with 2
```

In the TUI, `s` toggles a selected container after confirmation; protected containers are blocked. MCP exposes `lightguard_containers` as read-only, while `lightguard_pause_stack` and `lightguard_free` should remain confirmation-gated.

Container metrics depend on the host's cgroup layout and socket permissions. If `lightguard containers` reports `docker unavailable`, Docker is not reachable; other Lightguard features still work. Container stop/start actions recorded by cleanup can be reversed with `lightguard restore`.

### System integrations

- **systemd user session:** used by the included background service and for memory-capped launches. Normal read-only CLI commands do not require it.
- **journalctl:** used for local OOM/session-restart evidence; available events depend on journal permissions and distribution.
- **Desktop notifications:** require a working desktop session, notification daemon, and `notify-send`.

## OpenCode MCP

Lightguard provides a local MCP stdio server. Add it to your OpenCode configuration (adapt the file location and permissions to your setup):

```jsonc
{
  "mcp": {
    "lightguard": {
      "type": "local",
      "command": ["lightguard", "mcp"]
    }
  },
  "permission": {
    "lightguard_status": "allow",
    "lightguard_top": "allow",
    "lightguard_containers": "allow",
    "lightguard_oom_log": "allow",
    "lightguard_explain_oom": "allow",
    "lightguard_forecast": "allow",
    "lightguard_whatif": "allow",
    "lightguard_incident_report": "allow",
    "lightguard_free": "ask",
    "lightguard_pause_stack": "ask",
    "lightguard_guard_run": "ask"
  }
}
```

Use confirmation/ask permissions for tools that can change system state. Example questions: “What is using memory?”, “Is it safe to launch Brave?”, and “Show OOM evidence from the last 24 hours.”

## Releases

Published builds are available from [GitHub Releases](https://github.com/scorpikhemraj/lightguard/releases); the latest is [v0.1.0](https://github.com/scorpikhemraj/lightguard/releases/tag/v0.1.0). See [CHANGELOG.md](CHANGELOG.md) for changes. The release workflow runs when a `vX.Y.Z` tag is pushed and publishes:

- Linux tarballs for `amd64` and `arm64`
- Debian `.deb` packages for `amd64` and `arm64`
- A combined `SHA256SUMS` file covering every tarball and package

Debian/Ubuntu installation:

```bash
sudo apt install ./lightguard-<version>-amd64.deb
```

Tarball installation:

```bash
tar -xzf lightguard-<version>-amd64.tar.gz
cd lightguard-<version>-amd64
install -m 755 lightguard "$HOME/.local/bin/lightguard"
```

Verify a downloaded artifact from the same directory as `SHA256SUMS`:

```bash
sha256sum --check --ignore-missing SHA256SUMS
```

Tarballs and `.deb` packages are glibc-based Linux builds; use the `arm64` artifacts on ARM64 systems. Source builds remain available for other compatible Linux setups. Release automation details are in [`docs/RELEASING.md`](docs/RELEASING.md).

## Troubleshooting

- **`lightguard: command not found`:** confirm `~/.local/bin` is on `PATH`, or run `~/.local/bin/lightguard` directly.
- **Service fails to start:** check `systemctl --user status lightguard` and `journalctl --user -u lightguard -e`; confirm the binary exists at `~/.local/bin/lightguard` for source installs or `/usr/bin/lightguard` for package installs.
- **Diagnostics:** run `lightguard doctor` (or `--json`) to check config, /proc, Docker socket, journal access, notify-send, and systemd-run.
- **No container data:** check `docker info` and your user's Docker socket access. Docker is not required for other features.
- **No journal events:** check whether your user can read the relevant journal entries. Results depend on the distribution and permissions.
- **No notifications:** check that a desktop session, notification daemon, and `notify-send` are available.
- **Badge or release appears empty:** CI and release badges only render after workflows are pushed to GitHub and the first release is published.

If you report a bug, include your Linux distribution, output of `lightguard --version`, the command you ran, and relevant error output. Remove usernames, paths, or other private details first. Security reports should use [private vulnerability reporting](https://github.com/scorpikhemraj/lightguard/security/advisories/new), not public issues.

## Development

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --release
cargo build --release
```

`Cargo.lock` is committed to make builds of this end-user application reproducible. Contributions should remain local-first, non-destructive by default, and readable in a terminal. Please include tests for behavior changes and describe any safety implications in the pull request.

## Roadmap

Ideas and contributions welcome:

- Exportable Markdown/HTML incident reports
- TUI tray/status integration
- More container budgets and trend alerts
- Named profiles for work, gaming, and low-memory systems

Roadmap items are ideas, not promises or currently available features.

## Contributing and support

Bug reports, feature ideas, and pull requests are welcome. Please read [`CONTRIBUTING.md`](CONTRIBUTING.md), follow the [`Code of Conduct`](CODE_OF_CONDUCT.md), include steps to reproduce issues, and avoid posting sensitive logs or system details. Run the development checks above before submitting changes.

- [Report a bug or request a feature](https://github.com/scorpikhemraj/lightguard/issues)
- [Ask a question or share your setup](https://github.com/scorpikhemraj/lightguard/discussions)
- [Browse the source](https://github.com/scorpikhemraj/lightguard)
- [Security policy](SECURITY.md)

## Acknowledgements

Lightguard is built with open source Rust crates, including [ratatui](https://github.com/ratatui/ratatui), [crossterm](https://github.com/crossterm-rs/crossterm), [serde](https://github.com/serde-rs/serde), [toml](https://github.com/toml-rs/toml), and [libc](https://github.com/rust-lang/libc). Thanks to the Rust, Linux, and terminal communities whose work makes a local-first tool like this possible.

See [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) for direct and transitive dependency versions, licenses, and source links.

## License

Lightguard is licensed under the [MIT License](LICENSE).
