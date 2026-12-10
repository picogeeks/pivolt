# AGENTS.md — PiVOLT (`pivolt`)

## Project Overview
`pivolt` is a standalone, single-binary Terminal User Interface (TUI) written in Go for real-time **Raspberry Pi 5** power telemetry and PWM active-cooler fan control.

- **Brand / Attribution:** `PiVOLT v0.1.0` • `picogeeks.com`
- **Core Stack:** Go (standard library) + Charmbracelet `bubbletea` & `lipgloss`
- **Entrypoint:** `pivolt.go` (single-file architecture by design for zero-friction cross-compilation and deployment)
- **Target Hardware:** Raspberry Pi 5 (`bcm2712` / `raspberrypi,500`) running Raspberry Pi OS, Armbian, or DietPi, with automatic fallback/CLI override (`--demo`) for macOS/Linux development workstations.

---

## Build, Run & Verification Commands

```bash
# Initialize / tidy dependencies (if needed)
go mod init pivolt
go get [github.com/charmbracelet/bubbletea](https://github.com/charmbracelet/bubbletea) [github.com/charmbracelet/lipgloss](https://github.com/charmbracelet/lipgloss)
go mod tidy

# Run locally on non-Pi hardware (macOS/Linux dev) using simulated Pi 5 telemetry
go run pivolt.go --demo

# Run with custom polling interval
go run pivolt.go --demo --interval 250ms

# Build standalone ARM64 binary for Raspberry Pi 5
GOOS=linux GOARCH=arm64 CGO_ENABLED=0 go build -ldflags="-s -w" -o pivolt pivolt.go

# Run on Raspberry Pi 5 (sudo required only if writing to /sys/class/hwmon/hwmon*/pwm1)
sudo ./pivolt

