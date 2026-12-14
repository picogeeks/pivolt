<div align="center">

<img src="assets/pivolt-logo.png" alt="PiVOLT" width="430" />

[![Release](https://img.shields.io/github/v/release/picogeeks/pivolt?style=flat-square&color=89b4fa)](https://github.com/picogeeks/pivolt/releases/latest)
[![Release CI](https://img.shields.io/github/actions/workflow/status/picogeeks/pivolt/release.yml?label=release%20ci&style=flat-square)](https://github.com/picogeeks/pivolt/actions/workflows/release.yml)
[![Go Version](https://img.shields.io/github/go-mod/go-version/picogeeks/pivolt?style=flat-square&color=00ADD8)](go.mod)
[![Raspberry Pi 5](https://img.shields.io/badge/Raspberry%20Pi%205-BCM2712-c51a4a?style=flat-square&logo=raspberrypi&logoColor=white)](#installation)
[![License](https://img.shields.io/github/license/picogeeks/pivolt?style=flat-square&color=a6e3a1)](LICENSE)

Real-time power telemetry, thermal diagnostics, and PWM fan control for **Raspberry Pi 5** — packaged in a standalone Go terminal UI.

</div>

## Quick Start

```bash
curl -fsSL https://raw.githubusercontent.com/picogeeks/pivolt/main/install.sh | sh
```

```bash
sudo pivolt        # Live Pi 5 telemetry + fan & governor control
pivolt --demo      # Preview with simulated Pi 5 telemetry anywhere
```

### Normal View
![PiVOLT Normal View](assets/pivolt_full.gif)

### Compact View
![PiVOLT Compact View](assets/pivolt_compact.gif)

### CLI Mode
![PiVOLT CLI Mode](assets/pivolt_cli.gif)

## Features
- ⚡ **Real-Time Power & Clocks:** Live board wattage, cumulative energy (`mWh`), rolling 60s Braille sparklines, and real-time ARM CPU & V3D GPU frequencies.
- 📊 **Per-Rail PMIC Breakdown:** Individual power rail telemetry (`VDD_CORE`, `DDR_VDD2`, `3V3_SYS`, etc.) with a one-key toggle (`V`) between Watts/Share `%` and Volts/Amps.
- 🔌 **USB-PD Input Diagnostics:** Instantly verifies whether your power supply negotiated full `5A PD` (25W) or fell back to a `3A Cap`, alongside live `EXT5V` rail voltage monitoring.
- 🩺 **Live & Historical Health Alerts:** Plain-English decoder for active and past-since-boot under-voltage, frequency cap, and thermal throttling flags.
- ❄️ **Interactive PWM Fan Control:** Switch between `AUTO` and `MANUAL` (`M`), dial in exact duty cycles (`+`/`-`), view the active thermal curve, and exit safely with automatic restoration prompts.
- ⚙️ **On-the-Fly CPU Governor Tuning:** Cycle CPU governors (`ondemand`, `schedutil`, `powersave`, `performance`) with `G` to balance idle power draw against peak throughput.
- 💾 **NVMe Thermals & PCIe Link Speed:** Auto-detects attached NVMe SSDs to report controller temperature and negotiated PCIe link generation (`Gen 2` vs. `Gen 3`).
- 🔥 **Built-In Stress Test:** Load all Cortex-A76 cores (`B`) to test cooling curves and power stability without needing `stress-ng`.
- 📐 **Fully Responsive TUI:** Adapts seamlessly from wide multi-column dashboards down to compact `80×24` SSH windows.
- 🎨 **Prebuilt Color Themes:** Cycle instantly with `T` across built-in themes including **Tokyo Night**, **Catppuccin Mocha**, **Raspberry Pi**, **Dracula**, **Nord**, **Gruvbox Dark**, and more.
- 🚀 **Zero External Dependencies:** Ships as a single static binary with no runtime dependencies — complete with `--json`, `--log` CSV export, and `--demo` flags.

## Installation

### Quick Install (Linux / macOS)

```bash
curl -fsSL https://raw.githubusercontent.com/picogeeks/pivolt/main/install.sh | sh
```

Optional environment variables:
- `PIVOLT_VERSION=v0.3.1` — install a specific release tag
- `INSTALL_DIR=$HOME/.local/bin` — install without `sudo`

### Prebuilt Binary

Download the archive for your platform from [GitHub Releases](https://github.com/picogeeks/pivolt/releases/latest) (e.g. `pivolt_linux_arm64.tar.gz` for Raspberry Pi 5):

```bash
curl -fsSLO https://github.com/picogeeks/pivolt/releases/latest/download/pivolt_linux_arm64.tar.gz
tar -xzf pivolt_linux_arm64.tar.gz pivolt
chmod +x pivolt
sudo mv pivolt /usr/local/bin/
```

### `go install`

Requires Go `1.26+`:

```bash
go install github.com/picogeeks/pivolt@latest
```

Ensure `$(go env GOPATH)/bin` is in your `PATH`. On Raspberry Pi 5, run with `sudo "$(command -v pivolt)"` when controlling fan PWM or CPU governors.

### Build from Source

```bash
git clone https://github.com/picogeeks/pivolt.git
cd pivolt
CGO_ENABLED=0 go build -ldflags="-s -w" -o pivolt pivolt.go
sudo mv pivolt /usr/local/bin/
```

## Usage & Flags

### TUI Mode (Default)
```bash
# Run on Raspberry Pi 5 (sudo required for manual PWM & CPU governor writes)
sudo pivolt

# Run with simulated Pi 5 telemetry (or preview 3A PSU cap & throttle warnings)
pivolt --demo
pivolt --demo --demo-warn

# Custom polling interval (minimum 100ms)
pivolt --demo --interval 250ms

# One-shot JSON snapshot or live CSV telemetry stream
pivolt --demo --json
pivolt --demo --log telemetry.csv

# Disable the non-blocking startup update check (or set PIVOLT_NO_UPDATE_CHECK=1)
pivolt --no-update-check
```

### Unified CLI Mode (No TUI Overhead)
Run targeted telemetry checks or persistent hardware controls directly from the command line without starting the TUI:

```bash
# One-shot status, power, rails, temps, clocks, and strict health checks
pivolt status
pivolt power --rails
pivolt temp
pivolt clock
pivolt health --strict            # Exits 0=healthy, 1=past warning, 2=active issue

# Persistent fan & CPU governor control (prints copy-pasteable restore command)
sudo pivolt fan set 75            # Also prints: Restore default: sudo pivolt fan set auto
sudo pivolt fan set auto
sudo pivolt gov set performance   # Also prints: Restore default: sudo pivolt gov set ondemand

# Headless CSV logging & man page
pivolt log --out telemetry.csv --interval 500ms --count 60
man pivolt                        # Installed by install.sh, or run `pivolt man`

# Continuous CLI monitoring with `watch` (ANSI colors auto-disable when piped)
watch -n 1 pivolt temp            # Or `watch -n 1 sudo pivolt status`
```

All CLI commands support `--json`, `--no-color` (and `NO_COLOR`), `--demo`, and `--demo-warn` (placed either before or after the subcommand). Run `pivolt help` or `pivolt <command> --help` for full details.

### Running Without `sudo`

- **Raspberry Pi OS:** Users in the `video` group (`sudo usermod -aG video $USER`, then log out and back in) can run `pivolt` for read-only telemetry without `sudo`.
- **Armbian / Ubuntu:** `/dev/vcio` often defaults to `0600 root:root` (`Can't open device file: /dev/vcio`). Grant the `video` group access with a udev rule:

  ```bash
  sudo usermod -aG video $USER
  echo 'KERNEL=="vcio", GROUP="video", MODE="0660"' | sudo tee /etc/udev/rules.d/99-vcio.rules
  sudo udevadm control --reload-rules && sudo udevadm trigger /dev/vcio
  ```

*(Interactive manual fan PWM (`M`/`+`/`-`) and CPU governor switching (`G`) still require `sudo pivolt` to write to `/sys`.)*

## Keybindings
| Key | Action |
| --- | --- |
| `Q` / `Ctrl+C` | Quit (prompts to restore/reset when `MANUAL` fan or non-default CPU governor is active) |
| `M` | Toggle fan mode (`AUTO` / `MANUAL`) |
| `+` / `-` | Adjust manual fan PWM duty cycle by ±5% |
| `B` | Toggle built-in multi-core CPU stress test |
| `G` | Cycle CPU governor (`ondemand` → `schedutil` → `powersave` → `performance`) |
| `T` | Cycle color theme |
| `S` | Toggle PMIC rail sort order (`Watts` / `Name`) |
| `V` | Toggle PMIC rails between Power (`W`/`%`) and Voltage/Current (`V`/`A`) (wide terminals show both) |
| `R` | Reset session statistics |
| `P` | Pause / resume telemetry polling |
| `U` | Open update dialog when a newer release is available (copy command, open release page, or dismiss) |

## Testing

```bash
go test -v -race ./...
go vet ./...
```
