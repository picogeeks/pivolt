# PiVOLT (`pivolt`)

Real-time **Raspberry Pi 5** power telemetry and PWM active-cooler fan control in a standalone Go Terminal User Interface (TUI).

### Noraml View
![PiVOLT Normal View](assets/pivolt_full.gif)

### Compact View
![PiVOLT Compact View](assets/pivolt_compact.gif)

## Features
- **Live PMIC Rail Telemetry:** Per-rail voltage, current, wattage, share percentage, and load bars via `vcgencmd pmic_read_adc`.
- **Power Consumption & Sparkline:** 60-second high-resolution Braille power graph plus Peak, Average, and Energy (`mWh`) metrics for both the last 60 seconds and the full session.
- **Active Cooler PWM Control:** Displays the Pi 5 thermal trip-point curve and allows switching between `AUTO` and `MANUAL` PWM duty cycle (`0–100%`).
- **System Vitals & Health:** CPU, PMIC, and NVMe SSD temperatures, PCIe link speed (`Gen 2` / `Gen 3`), live CPU (`ARM`) and GPU (`V3D`) frequencies, 5V input rail with USB-PD negotiated current (`5A PD` / `⚠ 3A Cap`), and active + historical `vcgencmd get_throttled` flag decoding.
- **Built-in Stress Test (`B`) & Governor Switcher (`G`):** Spawns multi-core floating-point load workers (`runtime.NumCPU()`) with a blinking `🔥 STRESS TEST` badge and red panel borders, and cycles the Linux CPU governor (`ondemand` → `schedutil` → `powersave` → `performance`).
- **Headless & Scripting Export:** One-shot JSON output (`--json`) and live CSV telemetry streaming (`--log`).
- **Responsive Layout & Themes:** Automatically adapts between wide (2x2 grid, `>=100` cols) and stacked (`80–99` cols) layouts with 6 built-in color themes.
- **Demo Mode:** Automatic fallback (or `--demo` flag) with simulated Pi 5 telemetry for macOS/Linux development workstations.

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

Make sure `$(go env GOPATH)/bin` is in your `PATH`. On Raspberry Pi 5, run with `sudo "$(command -v pivolt)"` when controlling fan PWM or CPU governors.

### Build from Source

```bash
git clone https://github.com/picogeeks/pivolt.git
cd pivolt
CGO_ENABLED=0 go build -ldflags="-s -w" -o pivolt pivolt.go
sudo mv pivolt /usr/local/bin/
```

## Build & Run

```bash
# Run locally with simulated telemetry
go run pivolt.go --demo

# Preview 3A PSU cap and historical throttle warnings in demo mode
go run pivolt.go --demo --demo-warn

# Run with a custom polling interval (minimum 100ms)
go run pivolt.go --demo --interval 250ms

# Print a single telemetry snapshot as JSON and exit
go run pivolt.go --demo --json

# Stream timestamped telemetry & rail wattage to CSV during a run
go run pivolt.go --demo --log telemetry.csv

# Cross-compile a standalone ARM64 binary for Raspberry Pi 5
GOOS=linux GOARCH=arm64 CGO_ENABLED=0 go build -ldflags="-s -w" -o pivolt pivolt.go

# Run on Raspberry Pi 5 (sudo required for manual PWM & CPU governor writes to sysfs)
sudo ./pivolt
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
