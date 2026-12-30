# AGENTS.md - PiVOLT (`pivolt`)

## Project Overview
`pivolt` (`v0.7.0`) is a standalone Rust Terminal User Interface (TUI) and unified Command Line Interface (CLI) for real-time power telemetry, thermal diagnostics, CPU governor tuning, and PWM fan control across **Raspberry Pi 5**, **generic Linux**, and **macOS**.

- **Brand / Attribution:** `PiVOLT` • `picogeeks.com`
- **Core Stack:** Rust (Edition 2024), `ratatui`, `crossterm`, `clap`, `serde`, `csv`, `owo-colors`, `ureq` (`rustls`), `libc`
- **Pi 5 Architecture:** Zero `vcgencmd` subprocesses. Communicates directly with the VideoCore firmware mailbox via `/dev/vcio` `ioctl` (`IOCTL_MBOX_PROPERTY`) and standard Linux `sysfs`/`hwmon`.
- **Cross-Platform Design:** Every backend implements `TelemetryBackend` and exposes `Capabilities`. Both the TUI and CLI hide panels, rows, and keybindings unavailable on the current host.

## Module Layout
- `src/main.rs` - CLI dispatch & TUI entrypoint
- `src/model.rs` - `Snapshot`, `Capabilities`, `PowerRail`, `HealthStatus`, `TelemetryBackend` trait
- `src/parsers.rs` - Pure hardware/telemetry parsers & formatters
- `src/hardware/vcio.rs` - Direct `/dev/vcio` mailbox `ioctl` buffer encoder/decoder
- `src/hardware/sysfs.rs` - Shared Linux sysfs helpers (PWM fan, thermal curve, cpufreq, NVMe, PCIe, write-permission checks)
- `src/hardware/pi5.rs` - Native Raspberry Pi 5 / Pi 500 / CM5 backend
- `src/hardware/linux.rs` - Generic Linux backend (RAPL powercap, hwmon, ACPI battery/AC, cpufreq, fans)
- `src/hardware/macos.rs` - Native macOS backend (`sysctl` + `AppleSmartBattery` `PowerTelemetryData` + thermal pressure)
- `src/sim.rs` - Stress-aware `--demo` / `--demo-warn` simulated Pi 5 backend
- `src/export.rs` - JSON serializer & CSV logger
- `src/cli.rs` - `clap` CLI subcommands with pre-padded ANSI color output
- `src/tui/` - Adaptive capability-aware `ratatui` TUI, Braille sparkline, modals, and `TestBackend` tests
- `src/theme.rs` - 6 built-in themes
- `src/stress.rs` - Multi-core CPU stress runner
- `src/update.rs` - 24h-cached non-blocking GitHub release check + safe clipboard/browser helpers

## Build, Run & Verification Commands

```bash
# Run unit, CLI, and TUI TestBackend tests
cargo test

# Lint and formatting checks
cargo fmt --check
cargo clippy --all-targets -- -D warnings

# Run native live telemetry on current host (Pi 5, Linux, or macOS)
cargo run -- status
cargo run

# Run simulated Pi 5 telemetry anywhere
cargo run -- --demo
cargo run -- --demo --interval 250ms

# Build optimized release binary
cargo build --release
```
