# PiVOLT (`pivolt`)

Real-time **Raspberry Pi 5** power telemetry and PWM active-cooler fan control in a standalone Go Terminal User Interface (TUI).

## Features
- **Live PMIC Rail Telemetry:** Per-rail voltage, current, wattage, share percentage, and load bars via `vcgencmd pmic_read_adc`.
- **Power Consumption & Sparkline:** 60-second multi-row sparkline plus Peak, Average, and Energy (`mWh`) metrics for both the last 60 seconds and the full session.
- **Active Cooler PWM Control:** Displays the Pi 5 thermal trip-point curve and allows switching between `AUTO` and `MANUAL` PWM duty cycle (`0–100%`).
- **System Vitals & Health:** CPU/PMIC temperatures, 5V input rail monitoring, and `vcgencmd get_throttled` flag decoding.
- **Responsive Layout & Themes:** Automatically adapts between wide (2x2 grid, `>=100` cols) and stacked (`80–99` cols) layouts with 6 built-in color themes.
- **Demo Mode:** Automatic fallback (or `--demo` flag) with simulated Pi 5 telemetry for macOS/Linux development workstations.

## Build & Run

```bash
# Run locally with simulated telemetry
go run pivolt.go --demo

# Run with a custom polling interval (minimum 100ms)
go run pivolt.go --demo --interval 250ms

# Cross-compile a standalone ARM64 binary for Raspberry Pi 5
GOOS=linux GOARCH=arm64 CGO_ENABLED=0 go build -ldflags="-s -w" -o pivolt pivolt.go

# Run on Raspberry Pi 5 (sudo required for manual PWM writes to sysfs)
sudo ./pivolt
```

## Keybindings
| Key | Action |
| --- | --- |
| `Q` / `Ctrl+C` | Quit (restores `AUTO` fan mode if `MANUAL` was used) |
| `M` | Toggle fan mode (`AUTO` / `MANUAL`) |
| `+` / `-` | Adjust manual fan PWM duty cycle by ±5% |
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
