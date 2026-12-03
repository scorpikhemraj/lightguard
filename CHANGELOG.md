# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- `lightguard doctor [--json]` diagnostics for config, data dir, /proc, Docker socket, journal, notify-send, and systemd-run.
- `lightguard incident-report --format markdown [--output <path>]` export with pressure timeline, top memory users, OOM events, and forecast.
- MCP `lightguard_incident_report` accepts `format: "markdown"`.

### Changed

- Incident reports now note journal availability and redact paths/usernames in markdown exports.

## [0.1.0] - 2026-12-02

### Added

- CLI and full-screen TUI for RAM, swap, PSI memory/CPU pressure, load, temperature, disk use, and pressure forecasts.
- Process list grouped by application, with duplicate detection and protected-process handling.
- Docker container memory, limit, swap, and CPU reporting, plus container stop, start, and restore actions.
- Local `journalctl` evidence for OOM kills and GNOME session restarts.
- Launch-cost estimates with `whatif`, plus the `guard run` and `maintenance` helpers.
- Background daemon with observe and enforce modes, configurable thresholds, notifications, and local history.
- Local MCP stdio server with read-only and confirmation-gated assistant tools.
- Debian package, Linux tarballs for `amd64` and `arm64`, and `SHA256SUMS` release automation.
- Demo GIF, hero screenshot, and a reproducible capture script under `assets/` and `scripts/`.

### Changed

- Demo capture renders the TUI on a fixed character grid, preserves redaction alignment, and handles ANSI and UTF-8 sequences split across terminal reads.

[Unreleased]: https://github.com/scorpikhemraj/lightguard/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/scorpikhemraj/lightguard/releases/tag/v0.1.0
