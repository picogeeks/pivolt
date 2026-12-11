# PiVOLT (`pivolt`)

[![Release](https://img.shields.io/github/v/release/picogeeks/pivolt?style=flat-square&color=89b4fa)](https://github.com/picogeeks/pivolt/releases/latest)
[![Release CI](https://img.shields.io/github/actions/workflow/status/picogeeks/pivolt/release.yml?branch=main&label=release%20ci&style=flat-square)](https://github.com/picogeeks/pivolt/actions/workflows/release.yml)
[![Go Version](https://img.shields.io/github/go-mod/go-version/picogeeks/pivolt?style=flat-square&color=00ADD8)](go.mod)
[![Raspberry Pi 5](https://img.shields.io/badge/Raspberry%20Pi%205-BCM2712-c51a4a?style=flat-square&logo=raspberrypi&logoColor=white)](#installation)
[![License](https://img.shields.io/github/license/picogeeks/pivolt?style=flat-square&color=a6e3a1)](LICENSE)

Real-time power telemetry, thermal diagnostics, and PWM fan control for **Raspberry Pi 5** — packaged in a standalone Go terminal UI.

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

## Features
- **Every Power Rail, Live:** Watch real-time voltage, current, wattage, and load share across all 12 PMIC rails at a glance.
- **Power History & Energy Tracking:** Spot spikes instantly with a 60-second high-resolution Braille graph alongside Peak, Average, and `mWh` energy metrics.
- **Active Cooler Fan Control:** See where your Pi sits on its thermal fan curve and switch between `AUTO` and `MANUAL` PWM (`0–100%`) from the keyboard.
- **Thermal, Clock & PSU Diagnostics:** Monitor CPU, PMIC, and NVMe SSD temperatures, PCIe link speed (`Gen 2` / `Gen 3`), live ARM/GPU clocks, USB-PD headroom (`5A PD` vs `⚠ 3A Cap`), and decoded throttling flags.
- **Built-in Stress Test & Governor Switcher:** Push all CPU cores with `B` to test cooling under load, or cycle Linux CPU governors (`ondemand`, `schedutil`, `powersave`, `performance`) with `G`.
- **Script-Ready Exports:** Grab a one-shot JSON snapshot (`--json`) or stream timestamped CSV logs (`--log`) for benchmarks and automation.
- **Adapts to Any Terminal:** Automatically switches between a wide 2×2 dashboard (`≥100` cols) and a dense stacked layout (`80–99` cols), with 6 built-in color themes.
- **Works Anywhere in Demo Mode:** Automatically simulates Pi 5 telemetry on non-Pi machines (or pass `--demo`) for effortless testing on macOS and Linux.

## Installation

### Quick Install (Linux / macOS)

```bash
curl -fsSL https://raw.githubusercontent.com/picogeeks/pivolt/main/install.sh | sh
```

Optional environment variables:
- `PIVOLT_VERSION=v0.3.0` — install a specific release tag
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
```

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

## Testing

```bash
go test -v -race ./...
go vet ./...
```
