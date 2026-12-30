<div align="center">

<img src="assets/pivolt-logo.png" alt="PiVOLT" width="430" />

[![Release](https://img.shields.io/github/v/release/picogeeks/pivolt?style=flat-square&color=89b4fa)](https://github.com/picogeeks/pivolt/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/picogeeks/pivolt/ci.yml?label=ci&style=flat-square)](https://github.com/picogeeks/pivolt/actions/workflows/ci.yml)
[![Release CI](https://img.shields.io/github/actions/workflow/status/picogeeks/pivolt/release.yml?label=release%20ci&style=flat-square)](https://github.com/picogeeks/pivolt/actions/workflows/release.yml)
[![Rust](https://img.shields.io/badge/Rust-2024-f74c00?style=flat-square&logo=rust&logoColor=white)](Cargo.toml)
[![License](https://img.shields.io/github/license/picogeeks/pivolt?style=flat-square&color=a6e3a1)](LICENSE)

Real-time power telemetry, thermal diagnostics, and PWM fan control for **Raspberry Pi 5**, **Linux**, and **macOS**, packaged in a standalone Rust terminal UI and CLI.

</div>

## Quick Start

```bash
curl -fsSL https://raw.githubusercontent.com/picogeeks/pivolt/main/install.sh | sh
```

```bash
pivolt             # Adaptive live TUI (use `sudo pivolt` on Pi 5 for fan/gov writes)
pivolt status      # One-shot CLI summary on Pi 5, Linux, or macOS
pivolt --demo      # Preview full Raspberry Pi 5 telemetry on any machine
```

### Normal View
![PiVOLT Normal View](assets/pivolt_full.gif)

### Compact View
![PiVOLT Compact View](assets/pivolt_compact.gif)

### CLI Mode
![PiVOLT CLI Mode](assets/pivolt_cli.gif)

## Features
- ⚡ **Zero `vcgencmd` on Raspberry Pi 5:** Talks directly to the VideoCore firmware mailbox (`/dev/vcio` `ioctl`) and Linux `sysfs`/`hwmon` with zero subprocess overhead.
- 🌍 **Works on Every System:** Runs natively on Raspberry Pi 5 / Pi 500 / CM5, generic Linux (Intel/AMD RAPL powercap domains, `hwmon`, ACPI battery/AC, `cpufreq`, NVMe/PCIe), and macOS (Apple Silicon & Intel power/battery/thermal telemetry without `sudo`). Panels and keybindings unavailable on the current host are cleanly hidden.
- 📈 **Live Power & Braille Sparklines:** Real-time board wattage, rolling 60s and session peak/average stats, pause-safe energy accounting (`mWh` / `Wh`), and high-resolution Braille trend graphs.
- 📊 **Per-Rail Power Breakdown:** Individual Pi 5 PMIC rails (`VDD_CORE`, `DDR_VDD2`, `3V3_SYS`, etc.), Linux RAPL/hwmon power domains, or macOS adapter/battery rails with one-key toggle (`V`) between Watts/Share `%` and Volts/Amps.
- 🔌 **USB-PD Input & Health Diagnostics:** Verifies Pi 5 `5A PD` (25W) vs. `3A Cap` negotiation, live `EXT5V` voltage, and active/historical throttling or undervoltage flags.
- ❄️ **Interactive PWM Fan Control:** Switch between `AUTO` and `MANUAL` (`M`), adjust duty cycle (`+`/`-`), inspect the active thermal curve, and restore safely on exit.
- ⚙️ **CPU Governor Tuning:** Cycle available Linux CPU scaling governors (`ondemand`, `schedutil`, `powersave`, `performance`) with `G`.
- 🔥 **Built-In Stress Test:** Load all CPU cores (`B`) on real hardware (or simulate peak load in `--demo` mode) to verify cooling curves and power stability.
- 📐 **Capability-Aware Responsive TUI:** Adapts from `80x24` SSH windows up to ultrawide terminals with an in-app `?` help overlay.
- 🎨 **6 Built-In Color Themes:** Cycle instantly with `T` across **Tokyo Night**, **Catppuccin Mocha**, **Raspberry Pi**, **Dracula**, **Nord**, and **Gruvbox Dark**.
- 🚀 **Single Static Binary:** Zero runtime dependencies, unified `clap` CLI, structured `--json` output, and `--log` CSV export.

## Installation

### Quick Install (Linux / macOS)

```bash
curl -fsSL https://raw.githubusercontent.com/picogeeks/pivolt/main/install.sh | sh
```

Optional environment variables:
- `PIVOLT_VERSION=v0.7.0` to install a specific release tag
- `INSTALL_DIR=$HOME/.local/bin` to install without `sudo`

### Prebuilt Binary

Download the archive for your platform from [GitHub Releases](https://github.com/picogeeks/pivolt/releases/latest) (e.g. `pivolt_linux_arm64.tar.gz` for Raspberry Pi 5):

```bash
curl -fsSLO https://github.com/picogeeks/pivolt/releases/latest/download/pivolt_linux_arm64.tar.gz
tar -xzf pivolt_linux_arm64.tar.gz pivolt
chmod +x pivolt
sudo mv pivolt /usr/local/bin/
```

### Build from Source (Rust)

```bash
git clone https://github.com/picogeeks/pivolt.git
cd pivolt
cargo build --release
sudo mv target/release/pivolt /usr/local/bin/
```

## Usage & Flags

### TUI Mode (Default)
```bash
# Run natively on Raspberry Pi 5, Linux, or macOS (use sudo on Pi 5/Linux for PWM & governor writes)
pivolt
sudo pivolt

# Preview full simulated Pi 5 telemetry (or 3A PSU cap & throttle warnings)
pivolt --demo
pivolt --demo --demo-warn

# Custom polling interval (minimum 100ms)
pivolt --interval 250ms

# One-shot JSON snapshot or live CSV telemetry stream
pivolt --json
pivolt --log telemetry.csv

# Disable the 24h-cached startup update check (or set PIVOLT_NO_UPDATE_CHECK=1)
pivolt --no-update-check
```

### Unified CLI Mode (No TUI Overhead)
Run targeted telemetry checks or persistent hardware controls directly from the command line:

```bash
# One-shot status, power, rails, temps, clocks, and strict health checks
pivolt status
pivolt power --rails
pivolt rails --sort name
pivolt temp
pivolt clock
pivolt health --strict            # Exits 0=healthy, 1=warning/PSU cap, 2=active critical

# Persistent fan & CPU governor control (prints copy-pasteable restore command)
sudo pivolt fan set 75            # Also prints: Restore default: sudo pivolt fan set auto
sudo pivolt fan set auto
pivolt fan curve
sudo pivolt gov set performance   # Also prints: Restore default: sudo pivolt gov set ondemand

# Headless CSV logging & manual page
pivolt log --out telemetry.csv --interval 500ms --count 60
man pivolt                        # Installed by install.sh, or run `pivolt man`

# Continuous monitoring with `watch` (ANSI colors auto-disable when piped)
watch -n 1 pivolt status
```

All CLI commands support `--json`, `--no-color` (and `NO_COLOR`), `--demo`, and `--demo-warn` placed before or after the subcommand. Run `pivolt --help` or `pivolt <command> --help` for full details.

### Running Without `sudo` on Raspberry Pi 5

- **Raspberry Pi OS:** Users in the `video` group (`sudo usermod -aG video $USER`, then log out and back in) can run `pivolt` for read-only telemetry without `sudo`.
- **Armbian / Ubuntu:** `/dev/vcio` often defaults to `0600 root:root`. Grant the `video` group access with a udev rule:

  ```bash
  sudo usermod -aG video $USER
  echo 'KERNEL=="vcio", GROUP="video", MODE="0660"' | sudo tee /etc/udev/rules.d/99-vcio.rules
  sudo udevadm control --reload-rules && sudo udevadm trigger /dev/vcio
  ```

*(Interactive manual fan PWM (`M`/`+`/`-`) and CPU governor switching (`G`) still require write access to `/sys`, typically via `sudo pivolt`.)*

## Keybindings
Only controls supported on the current host are shown and enabled:

| Key | Action |
| --- | --- |
| `Q` / `Ctrl+C` | Quit (prompts to restore/reset when writable `MANUAL` fan or modified governor is active) |
| `M` | Toggle fan mode (`AUTO` / `MANUAL`) |
| `+` / `-` | Adjust manual fan PWM duty cycle by ±5% |
| `B` | Toggle built-in multi-core CPU stress test |
| `G` | Cycle CPU scaling governor |
| `T` | Cycle color theme (6 built-in themes) |
| `S` | Toggle power rail sort order (`Watts` / `Name`) |
| `V` | Toggle power rails between Power (`W`/`%`) and Voltage/Current (`V`/`A`) (wide terminals show both) |
| `R` | Reset session statistics |
| `P` | Pause / resume telemetry polling |
| `U` | Open update dialog when a newer release is available |
| `?` | Toggle in-app keybindings help overlay |

## Testing & Linting

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```
