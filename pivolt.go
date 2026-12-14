package main

import (
	"bytes"
	"context"
	_ "embed"
	"encoding/base64"
	"encoding/binary"
	"encoding/csv"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"math"
	"math/rand"
	"net/http"
	"os"
	"os/exec"
	"os/signal"
	"path/filepath"
	"regexp"
	"runtime"
	"sort"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"time"

	tea "github.com/charmbracelet/bubbletea"
	"github.com/charmbracelet/lipgloss"
	"github.com/charmbracelet/x/ansi"
)

const appVersion = "v0.6.0"

const (
	githubLatestReleaseAPI = "https://api.github.com/repos/picogeeks/pivolt/releases/latest"
	githubReleasesPageURL  = "https://github.com/picogeeks/pivolt/releases/latest"
	pivoltInstallCmd       = "curl -fsSL https://raw.githubusercontent.com/picogeeks/pivolt/main/install.sh | sh"
	updateCheckTimeout     = 4 * time.Second
)

//go:embed pivolt.1
var embeddedManPage string

// --- Color Themes ---

type Theme struct {
	Name    string
	Bg      lipgloss.Color
	Surface lipgloss.Color
	Border  lipgloss.Color
	Text    lipgloss.Color
	Muted   lipgloss.Color
	Primary lipgloss.Color
	Accent  lipgloss.Color
	Cyan    lipgloss.Color
	Green   lipgloss.Color
	Yellow  lipgloss.Color
	Peach   lipgloss.Color
	Red     lipgloss.Color
}

var themes = []Theme{
	{
		Name:    "Tokyo Night",
		Bg:      lipgloss.Color("#1a1b26"),
		Surface: lipgloss.Color("#24283b"),
		Border:  lipgloss.Color("#414868"),
		Text:    lipgloss.Color("#c0caf5"),
		Muted:   lipgloss.Color("#565f89"),
		Primary: lipgloss.Color("#7aa2f7"),
		Accent:  lipgloss.Color("#bb9af7"),
		Cyan:    lipgloss.Color("#7dcfff"),
		Green:   lipgloss.Color("#9ece6a"),
		Yellow:  lipgloss.Color("#e0af68"),
		Peach:   lipgloss.Color("#ff9e64"),
		Red:     lipgloss.Color("#f7768e"),
	},
	{
		Name:    "Catppuccin Mocha",
		Bg:      lipgloss.Color("#1e1e2e"),
		Surface: lipgloss.Color("#313244"),
		Border:  lipgloss.Color("#45475a"),
		Text:    lipgloss.Color("#cdd6f4"),
		Muted:   lipgloss.Color("#6c7086"),
		Primary: lipgloss.Color("#89b4fa"),
		Accent:  lipgloss.Color("#cba6f7"),
		Cyan:    lipgloss.Color("#94e2d5"),
		Green:   lipgloss.Color("#a6e3a1"),
		Yellow:  lipgloss.Color("#f9e2af"),
		Peach:   lipgloss.Color("#fab387"),
		Red:     lipgloss.Color("#f38ba8"),
	},
	{
		Name:    "Raspberry Pi",
		Bg:      lipgloss.Color("#191318"),
		Surface: lipgloss.Color("#271d24"),
		Border:  lipgloss.Color("#4d3344"),
		Text:    lipgloss.Color("#f5e9f0"),
		Muted:   lipgloss.Color("#8f7384"),
		Primary: lipgloss.Color("#d62857"),
		Accent:  lipgloss.Color("#ff6b95"),
		Cyan:    lipgloss.Color("#56cfe1"),
		Green:   lipgloss.Color("#6cc04a"),
		Yellow:  lipgloss.Color("#ffd166"),
		Peach:   lipgloss.Color("#f78c6b"),
		Red:     lipgloss.Color("#ff4d6d"),
	},
	{
		Name:    "Dracula",
		Bg:      lipgloss.Color("#282a36"),
		Surface: lipgloss.Color("#343746"),
		Border:  lipgloss.Color("#6272a4"),
		Text:    lipgloss.Color("#f8f8f2"),
		Muted:   lipgloss.Color("#6272a4"),
		Primary: lipgloss.Color("#bd93f9"),
		Accent:  lipgloss.Color("#ff79c6"),
		Cyan:    lipgloss.Color("#8be9fd"),
		Green:   lipgloss.Color("#50fa7b"),
		Yellow:  lipgloss.Color("#f1fa8c"),
		Peach:   lipgloss.Color("#ffb86c"),
		Red:     lipgloss.Color("#ff5555"),
	},
	{
		Name:    "Nord",
		Bg:      lipgloss.Color("#2e3440"),
		Surface: lipgloss.Color("#3b4252"),
		Border:  lipgloss.Color("#4c566a"),
		Text:    lipgloss.Color("#eceff4"),
		Muted:   lipgloss.Color("#7b88a1"),
		Primary: lipgloss.Color("#88c0d0"),
		Accent:  lipgloss.Color("#b48ead"),
		Cyan:    lipgloss.Color("#8fbcbb"),
		Green:   lipgloss.Color("#a3be8c"),
		Yellow:  lipgloss.Color("#ebcb8b"),
		Peach:   lipgloss.Color("#d08770"),
		Red:     lipgloss.Color("#bf616a"),
	},
	{
		Name:    "Gruvbox Dark",
		Bg:      lipgloss.Color("#282828"),
		Surface: lipgloss.Color("#3c3836"),
		Border:  lipgloss.Color("#504945"),
		Text:    lipgloss.Color("#ebdbb2"),
		Muted:   lipgloss.Color("#928374"),
		Primary: lipgloss.Color("#83a598"),
		Accent:  lipgloss.Color("#d3869b"),
		Cyan:    lipgloss.Color("#8ec07c"),
		Green:   lipgloss.Color("#b8bb26"),
		Yellow:  lipgloss.Color("#fabd2f"),
		Peach:   lipgloss.Color("#fe8019"),
		Red:     lipgloss.Color("#fb4934"),
	},
}

var railLabels = map[string]string{
	"VDD_CORE":  "CPU & GPU",
	"DDR_VDD2":  "LPDDR4X RAM",
	"DDR_VDDQ":  "Memory I/O",
	"3V3_SYS":   "3.3V System",
	"1V8_SYS":   "1.8V System",
	"1V1_SYS":   "1.1V Core",
	"0V8_SW":    "0.8V Switcher",
	"0V8_AON":   "0.8V Always-On",
	"3V7_WL_SW": "Wi-Fi & BT",
	"HDMI":      "HDMI Output",
	"3V3_DAC":   "Analog DAC",
	"3V3_ADC":   "Analog ADC",
}

// --- Telemetry & Curve Models ---

type CurveStep struct {
	MinTemp float64
	Label   string
	DutyPct int
}

type RailReading struct {
	Name  string
	Label string
	Volts float64
	Amps  float64
}

func (r RailReading) Watts() float64 {
	return r.Volts * r.Amps
}

type TimedSample struct {
	Timestamp time.Time
	Watts     float64
}

type Snapshot struct {
	Timestamp    time.Time
	BoardModel   string
	IsDemo       bool
	Rails        []RailReading
	Ext5V        float64
	MaxCurrentMA int
	ARMFreqHz    uint64
	V3DFreqHz    uint64
	CPUGovernor  string
	CPUTemp      float64
	CPUTempOK    bool
	PMICTemp     float64
	PMICTempOK   bool
	NVMeTemp     float64
	NVMeTempOK   bool
	PCIeGen      string
	ThrottledRaw uint64
	FanRPM       int
	FanPWMPct    int
	FanMode      string
	HasFanPWM    bool
	HasFanRPM    bool
	CurveSteps   []CurveStep
}

func (s Snapshot) TotalWatts() float64 {
	var total float64
	for _, r := range s.Rails {
		total += r.Watts()
	}
	return total
}

// --- Hardware Reader ---

type HardwareReader struct {
	mu             sync.Mutex
	IsPi5          bool
	BoardModel     string
	MaxCurrentMA   int
	DemoMode       bool
	VcgencmdPath   string
	FanPWMPath     string
	FanRPMPath     string
	CoolingDevPath string
	NVMeTempPath   string
	PCIeGen        string
	GovPath        string
	AvailGovs      []string
	InitialGov     string
	CurrentGov     string
	govTouched     bool
	govExitMode    string
	DemoGov        string
	DemoWarn       bool
	FanMode        string
	ManualPWMPct     int
	fanTouched       bool
	keepManualOnExit bool
	CurveSteps       []CurveStep
	StartTime      time.Time
}

var (
	adcRegex      = regexp.MustCompile(`^\s*([A-Z0-9_]+)_([AV])\s+(?:current|volt)\(\d+\)=([0-9.]+)[AV]`)
	tempRegex     = regexp.MustCompile(`temp=([0-9.]+)`)
	throttleRegex = regexp.MustCompile(`throttled=0x([0-9a-fA-F]+)`)
	clockRegex    = regexp.MustCompile(`frequency\(\d+\)=([0-9]+)`)
)

func detectPi5() (bool, string) {
	modelBytes, err1 := os.ReadFile("/proc/device-tree/model")
	compatBytes, err2 := os.ReadFile("/proc/device-tree/compatible")
	if err1 != nil || err2 != nil {
		return false, "Raspberry Pi 5 (Simulated)"
	}
	model := string(bytes.TrimRight(modelBytes, "\x00"))
	compat := string(compatBytes)
	isPi5 := strings.Contains(compat, "bcm2712") ||
		strings.Contains(compat, "5-model-b") ||
		strings.Contains(compat, "raspberrypi,500")
	return isPi5, model
}

func readPi5ThermalCurve() []CurveStep {
	fallback := []CurveStep{
		{MinTemp: 0, Label: "<50°C", DutyPct: 0},
		{MinTemp: 50, Label: "50°C", DutyPct: 30},
		{MinTemp: 60, Label: "60°C", DutyPct: 50},
		{MinTemp: 67.5, Label: "67.5°C", DutyPct: 70},
		{MinTemp: 75, Label: "75°C+", DutyPct: 100},
	}

	typeFiles, err := filepath.Glob("/sys/class/thermal/thermal_zone0/trip_point_*_type")
	if err != nil || len(typeFiles) == 0 {
		return fallback
	}

	var activeTrips []float64
	for _, tf := range typeFiles {
		tb, err := os.ReadFile(tf)
		if err != nil || strings.TrimSpace(string(tb)) != "active" {
			continue
		}
		tempFile := strings.TrimSuffix(tf, "_type") + "_temp"
		valBytes, err := os.ReadFile(tempFile)
		if err != nil {
			continue
		}
		milliC, err := strconv.Atoi(strings.TrimSpace(string(valBytes)))
		if err == nil && milliC > 0 && milliC < 100000 {
			activeTrips = append(activeTrips, float64(milliC)/1000.0)
		}
	}

	if len(activeTrips) != 4 {
		return fallback
	}

	sort.Float64s(activeTrips)
	speeds := []int{30, 50, 70, 100}

	formatDeg := func(v float64) string {
		if v == math.Trunc(v) {
			return fmt.Sprintf("%.0f°C", v)
		}
		return fmt.Sprintf("%.1f°C", v)
	}

	steps := []CurveStep{
		{MinTemp: 0, Label: "<" + formatDeg(activeTrips[0]), DutyPct: 0},
	}
	for i, t := range activeTrips {
		lbl := formatDeg(t)
		if i == len(activeTrips)-1 {
			lbl += "+"
		}
		steps = append(steps, CurveStep{
			MinTemp: t,
			Label:   lbl,
			DutyPct: speeds[i],
		})
	}
	return steps
}

// parseUSBPDMaxCurrent decodes a big-endian uint32 milliamps value from
// /proc/device-tree/chosen/power/max_current.
func parseUSBPDMaxCurrent(b []byte) int {
	if len(b) != 4 {
		return 0
	}
	return int(binary.BigEndian.Uint32(b))
}

func readUSBPDMaxCurrent() int {
	b, err := os.ReadFile("/proc/device-tree/chosen/power/max_current")
	if err != nil {
		return 0
	}
	return parseUSBPDMaxCurrent(b)
}

func parseHwmonTempMilliC(raw string) (float64, bool) {
	mc, err := strconv.ParseFloat(strings.TrimSpace(raw), 64)
	if err != nil {
		return 0, false
	}
	return mc / 1000.0, true
}

func parsePCIeGen(raw string) string {
	s := strings.TrimSpace(raw)
	switch {
	case strings.Contains(s, "16.0 GT/s"):
		return "Gen 4"
	case strings.Contains(s, "8.0 GT/s"):
		return "Gen 3"
	case strings.Contains(s, "5.0 GT/s"):
		return "Gen 2"
	case strings.Contains(s, "2.5 GT/s"):
		return "Gen 1"
	default:
		return ""
	}
}

func readPCIeGen() string {
	matches, _ := filepath.Glob("/sys/bus/pci/devices/*/current_link_speed")
	for _, p := range matches {
		classBytes, err := os.ReadFile(filepath.Join(filepath.Dir(p), "class"))
		if err != nil || !strings.HasPrefix(strings.TrimSpace(string(classBytes)), "0x0108") {
			continue
		}
		b, err := os.ReadFile(p)
		if err != nil {
			continue
		}
		if gen := parsePCIeGen(string(b)); gen != "" {
			return gen
		}
	}
	return ""
}

func NewHardwareReader(forceDemo bool) *HardwareReader {
	isPi5, model := detectPi5()
	vcPath, _ := exec.LookPath("vcgencmd")
	demo := forceDemo || !isPi5 || vcPath == ""

	hr := &HardwareReader{
		IsPi5:        isPi5,
		BoardModel:   model,
		DemoMode:     demo,
		VcgencmdPath: vcPath,
		InitialGov:   "schedutil",
		CurrentGov:   "schedutil",
		DemoGov:      "schedutil",
		FanMode:      "AUTO",
		ManualPWMPct: 45,
		CurveSteps:   readPi5ThermalCurve(),
		StartTime:    time.Now(),
	}

	if isPi5 {
		hr.MaxCurrentMA = readUSBPDMaxCurrent()
		hr.PCIeGen = readPCIeGen()
		govPath := "/sys/devices/system/cpu/cpufreq/policy0/scaling_governor"
		availPath := "/sys/devices/system/cpu/cpufreq/policy0/scaling_available_governors"
		if _, err := os.Stat(govPath); err == nil {
			if ab, err := os.ReadFile(availPath); err == nil {
				if govs := parseAvailableGovernors(string(ab)); len(govs) > 0 {
					hr.GovPath = govPath
					hr.AvailGovs = govs
					if gb, err := os.ReadFile(govPath); err == nil {
						initGov := strings.TrimSpace(string(gb))
						hr.InitialGov = initGov
						hr.CurrentGov = initGov
					}
				}
			}
		}
		matches, _ := filepath.Glob("/sys/class/hwmon/hwmon*")
		for _, dir := range matches {
			nameBytes, err := os.ReadFile(filepath.Join(dir, "name"))
			if err != nil {
				continue
			}
			name := strings.TrimSpace(string(nameBytes))
			if hr.FanPWMPath == "" && hr.FanRPMPath == "" && (strings.Contains(name, "fan") || strings.Contains(name, "pwm")) {
				pwmFile := filepath.Join(dir, "pwm1")
				rpmFile := filepath.Join(dir, "fan1_input")
				if _, err := os.Stat(pwmFile); err == nil {
					hr.FanPWMPath = pwmFile
				}
				if _, err := os.Stat(rpmFile); err == nil {
					hr.FanRPMPath = rpmFile
				}
			}
			if hr.NVMeTempPath == "" && name == "nvme" {
				tempFile := filepath.Join(dir, "temp1_input")
				if _, err := os.Stat(tempFile); err == nil {
					hr.NVMeTempPath = tempFile
				}
			}
		}

		cdevs, _ := filepath.Glob("/sys/class/thermal/cooling_device*")
		for _, cdir := range cdevs {
			tBytes, err := os.ReadFile(filepath.Join(cdir, "type"))
			if err == nil && strings.Contains(strings.TrimSpace(string(tBytes)), "fan") {
				hr.CoolingDevPath = cdir
				break
			}
		}

		if !demo && hr.FanPWMPath != "" {
			if mode, pwmPct, ok := detectFanState(hr.FanPWMPath); ok {
				hr.FanMode = mode
				hr.ManualPWMPct = pwmPct
				hr.fanTouched = true
			}
		}
	}
	return hr
}

// detectFanState reads the current sysfs pwm1_enable and pwm1 state so PiVOLT
// detects MANUAL mode and duty cycle persisted from a previous session.
func detectFanState(pwmPath string) (string, int, bool) {
	enablePath := filepath.Join(filepath.Dir(pwmPath), "pwm1_enable")
	eb, err := os.ReadFile(enablePath)
	if err != nil {
		return "AUTO", 0, false
	}
	if strings.TrimSpace(string(eb)) != "1" {
		return "AUTO", 0, false
	}
	pwmPct := 0
	if pb, err := os.ReadFile(pwmPath); err == nil {
		if raw, err := strconv.Atoi(strings.TrimSpace(string(pb))); err == nil {
			pwmPct = int(math.Round((float64(raw) / 255.0) * 100.0))
			if pwmPct < 0 {
				pwmPct = 0
			} else if pwmPct > 100 {
				pwmPct = 100
			}
		}
	}
	return "MANUAL", pwmPct, true
}

// FanState returns the current fan mode and manual PWM percentage safely.
func (hr *HardwareReader) FanState() (string, int) {
	hr.mu.Lock()
	defer hr.mu.Unlock()
	return hr.FanMode, hr.ManualPWMPct
}

// FanTouched reports whether manual fan control was ever activated.
func (hr *HardwareReader) FanTouched() bool {
	hr.mu.Lock()
	defer hr.mu.Unlock()
	return hr.fanTouched
}

// SetKeepManualOnExit records whether the user chose to keep MANUAL fan mode on exit.
func (hr *HardwareReader) SetKeepManualOnExit(keep bool) {
	hr.mu.Lock()
	defer hr.mu.Unlock()
	hr.keepManualOnExit = keep
}

// KeepManualOnExit reports whether MANUAL fan mode should be preserved on exit.
func (hr *HardwareReader) KeepManualOnExit() bool {
	hr.mu.Lock()
	defer hr.mu.Unlock()
	return hr.keepManualOnExit
}

func (hr *HardwareReader) SetFan(mode string, pwmPct int) error {
	if pwmPct < 0 {
		pwmPct = 0
	} else if pwmPct > 100 {
		pwmPct = 100
	}

	hr.mu.Lock()
	defer hr.mu.Unlock()

	if hr.DemoMode {
		hr.FanMode = mode
		hr.ManualPWMPct = pwmPct
		if mode == "MANUAL" {
			hr.fanTouched = true
		}
		return nil
	}
	if hr.FanPWMPath == "" {
		return fmt.Errorf("no PWM fan detected")
	}

	enablePath := filepath.Join(filepath.Dir(hr.FanPWMPath), "pwm1_enable")

	if mode == "AUTO" {
		if err := os.WriteFile(enablePath, []byte("2\n"), 0644); err != nil {
			return err
		}

		if hr.CoolingDevPath != "" {
			curStatePath := filepath.Join(hr.CoolingDevPath, "cur_state")
			if b, err := os.ReadFile(curStatePath); err == nil {
				// Toggle cur_state through 0 so the pwm-fan driver re-applies
				// the thermal zone's current PWM duty instead of ignoring a no-op write.
				if strings.TrimSpace(string(b)) != "0" {
					_ = os.WriteFile(curStatePath, []byte("0\n"), 0644)
				}
				_ = os.WriteFile(curStatePath, b, 0644)
			}
		}
		hr.FanMode = mode
		hr.ManualPWMPct = pwmPct
		return nil
	}

	if err := os.WriteFile(enablePath, []byte("1\n"), 0644); err != nil {
		return err
	}
	raw255 := int(math.Round((float64(pwmPct) / 100.0) * 255.0))
	if err := os.WriteFile(hr.FanPWMPath, []byte(fmt.Sprintf("%d\n", raw255)), 0644); err != nil {
		return err
	}
	hr.FanMode = mode
	hr.ManualPWMPct = pwmPct
	hr.fanTouched = true
	return nil
}

func (hr *HardwareReader) runVcgencmd(args ...string) (string, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	cmd := exec.CommandContext(ctx, hr.VcgencmdPath, args...)
	var stderr bytes.Buffer
	cmd.Stderr = &stderr
	out, err := cmd.Output()
	if err != nil {
		msg := strings.TrimSpace(stderr.String())
		if msg == "" {
			msg = strings.TrimSpace(string(out))
		}
		if firstLine, _, ok := strings.Cut(msg, "\n"); ok {
			msg = strings.TrimSpace(firstLine)
		}
		if strings.Contains(msg, "/dev/vcio") || strings.Contains(strings.ToLower(msg), "permission") {
			return string(out), fmt.Errorf("%w: %s", os.ErrPermission, msg)
		}
		if msg != "" {
			return string(out), fmt.Errorf("%w: %s", err, msg)
		}
	}
	return string(out), err
}

// parseADC parses `vcgencmd pmic_read_adc` output into rail readings and EXT5V voltage.
func parseADC(adcOut string) ([]RailReading, float64) {
	volts := make(map[string]float64)
	amps := make(map[string]float64)

	for _, line := range strings.Split(adcOut, "\n") {
		m := adcRegex.FindStringSubmatch(line)
		if len(m) != 4 {
			continue
		}
		val, err := strconv.ParseFloat(m[3], 64)
		if err != nil {
			continue
		}
		if m[2] == "V" {
			volts[m[1]] = val
		} else {
			amps[m[1]] = val
		}
	}

	var rails []RailReading
	for name, v := range volts {
		if a, ok := amps[name]; ok {
			lbl, exists := railLabels[name]
			if !exists {
				lbl = name
			}
			rails = append(rails, RailReading{Name: name, Label: lbl, Volts: v, Amps: a})
		}
	}
	return rails, volts["EXT5V"]
}

func parseCPUFreqKHz(raw string) uint64 {
	khz, err := strconv.ParseUint(strings.TrimSpace(raw), 10, 64)
	if err != nil {
		return 0
	}
	return khz * 1000
}

func parseClockHz(out string) uint64 {
	m := clockRegex.FindStringSubmatch(out)
	if len(m) != 2 {
		return 0
	}
	hz, err := strconv.ParseUint(m[1], 10, 64)
	if err != nil {
		return 0
	}
	return hz
}

func readARMFreqHz() uint64 {
	b, err := os.ReadFile("/sys/devices/system/cpu/cpufreq/policy0/scaling_cur_freq")
	if err != nil {
		return 0
	}
	return parseCPUFreqKHz(string(b))
}

var preferredGovernors = []string{"ondemand", "schedutil", "powersave", "performance"}

func parseAvailableGovernors(raw string) []string {
	fields := strings.Fields(raw)
	if len(fields) == 0 {
		return nil
	}
	avail := make(map[string]bool, len(fields))
	for _, f := range fields {
		avail[f] = true
	}
	var out []string
	for _, g := range preferredGovernors {
		if avail[g] {
			out = append(out, g)
		}
	}
	if len(out) > 0 {
		return out
	}
	return fields
}

func nextGovernor(current string, avail []string) string {
	if len(avail) == 0 {
		return ""
	}
	for i, g := range avail {
		if g == current {
			return avail[(i+1)%len(avail)]
		}
	}
	return avail[0]
}

func (hr *HardwareReader) CycleGovernor(current string) (string, error) {
	hr.mu.Lock()
	defer hr.mu.Unlock()

	if hr.DemoMode {
		next := nextGovernor(hr.DemoGov, preferredGovernors)
		hr.DemoGov = next
		hr.CurrentGov = next
		hr.govTouched = next != hr.InitialGov
		return next, nil
	}
	if hr.GovPath == "" || len(hr.AvailGovs) == 0 {
		return "", fmt.Errorf("CPU governor control unavailable")
	}
	next := nextGovernor(current, hr.AvailGovs)
	if next == "" {
		return "", fmt.Errorf("no available CPU governors")
	}
	if err := os.WriteFile(hr.GovPath, []byte(next), 0644); err != nil {
		return "", err
	}
	hr.CurrentGov = next
	hr.govTouched = next != hr.InitialGov
	return next, nil
}

func (hr *HardwareReader) DefaultGovernor() string {
	if hr.DemoMode {
		if hr.InitialGov != "" {
			return hr.InitialGov
		}
		return "schedutil"
	}
	if hr.HasGovernor("ondemand") {
		return "ondemand"
	}
	if hr.HasGovernor("schedutil") {
		return "schedutil"
	}
	return hr.InitialGov
}

func (hr *HardwareReader) GovernorModified() (bool, string, string) {
	hr.mu.Lock()
	defer hr.mu.Unlock()
	if hr.CurrentGov == "" {
		return false, hr.InitialGov, hr.CurrentGov
	}
	if !hr.DemoMode {
		def := "schedutil"
		for _, g := range hr.AvailGovs {
			if g == "ondemand" {
				def = "ondemand"
				break
			}
		}
		if hr.CurrentGov == def {
			return false, hr.InitialGov, hr.CurrentGov
		}
		return true, hr.InitialGov, hr.CurrentGov
	}
	if hr.govTouched && hr.InitialGov != "" && hr.CurrentGov != hr.InitialGov {
		return true, hr.InitialGov, hr.CurrentGov
	}
	return false, hr.InitialGov, hr.CurrentGov
}

func (hr *HardwareReader) SetGovExitMode(mode string) {
	hr.mu.Lock()
	hr.govExitMode = mode
	hr.mu.Unlock()
}

func (hr *HardwareReader) GovExitMode() string {
	hr.mu.Lock()
	defer hr.mu.Unlock()
	if hr.govExitMode == "" {
		return "restore"
	}
	return hr.govExitMode
}

func (hr *HardwareReader) HasGovernor(name string) bool {
	hr.mu.Lock()
	defer hr.mu.Unlock()
	list := hr.AvailGovs
	if hr.DemoMode {
		list = preferredGovernors
	}
	for _, g := range list {
		if g == name {
			return true
		}
	}
	return false
}

func (hr *HardwareReader) SetGovernor(name string) error {
	hr.mu.Lock()
	defer hr.mu.Unlock()
	if name == "" {
		return nil
	}
	if hr.DemoMode {
		hr.DemoGov = name
		hr.CurrentGov = name
		return nil
	}
	if hr.GovPath == "" {
		return nil
	}
	if err := os.WriteFile(hr.GovPath, []byte(name), 0644); err != nil {
		return err
	}
	hr.CurrentGov = name
	return nil
}

func (hr *HardwareReader) RestoreGovernor() error {
	hr.mu.Lock()
	initGov := hr.InitialGov
	hr.mu.Unlock()
	return hr.SetGovernor(initGov)
}

func (hr *HardwareReader) Read() (Snapshot, error) {
	fanMode, manualPWM := hr.FanState()

	if hr.DemoMode {
		return hr.readSimulated(fanMode, manualPWM), nil
	}

	// Sample the CPU clock before spawning vcgencmd subprocesses so our own
	// child-process fork/exec does not trigger an ondemand/schedutil boost.
	armFreqHz := readARMFreqHz()

	adcOut, err := hr.runVcgencmd("pmic_read_adc")
	if err != nil {
		return Snapshot{}, fmt.Errorf("vcgencmd pmic_read_adc failed: %w", err)
	}

	rails, ext5V := parseADC(adcOut)

	var cpuTemp float64
	var cpuTempOK bool
	if b, err := os.ReadFile("/sys/class/thermal/thermal_zone0/temp"); err == nil {
		cpuTemp, cpuTempOK = parseHwmonTempMilliC(string(b))
	}
	if !cpuTempOK {
		cpuTemp, cpuTempOK = parseTemp(hr.runVcgencmd("measure_temp"))
	}
	pmicTemp, pmicTempOK := parseTemp(hr.runVcgencmd("measure_temp", "pmic"))

	var throttled uint64
	if tOut, err := hr.runVcgencmd("get_throttled"); err == nil {
		if tm := throttleRegex.FindStringSubmatch(tOut); len(tm) == 2 {
			throttled, _ = strconv.ParseUint(tm[1], 16, 64)
		}
	}
	var cpuGov string
	if hr.GovPath != "" {
		if gb, err := os.ReadFile(hr.GovPath); err == nil {
			cpuGov = strings.TrimSpace(string(gb))
			hr.mu.Lock()
			hr.CurrentGov = cpuGov
			hr.mu.Unlock()
		}
	}
	var v3dFreqHz uint64
	if vOut, err := hr.runVcgencmd("measure_clock", "v3d"); err == nil {
		v3dFreqHz = parseClockHz(vOut)
	}

	var nvmeTemp float64
	var nvmeTempOK bool
	if hr.NVMeTempPath != "" {
		if b, err := os.ReadFile(hr.NVMeTempPath); err == nil {
			nvmeTemp, nvmeTempOK = parseHwmonTempMilliC(string(b))
		}
	}

	fanRPM := 0
	if hr.FanRPMPath != "" {
		if b, err := os.ReadFile(hr.FanRPMPath); err == nil {
			fanRPM, _ = strconv.Atoi(strings.TrimSpace(string(b)))
		}
	}

	fanPWMPct := 0
	if fanMode == "MANUAL" {
		fanPWMPct = manualPWM
	} else if hr.FanPWMPath != "" {
		if b, err := os.ReadFile(hr.FanPWMPath); err == nil {
			if raw, err := strconv.Atoi(strings.TrimSpace(string(b))); err == nil {
				fanPWMPct = int(math.Round((float64(raw) / 255.0) * 100.0))
			}
		}
	}

	return Snapshot{
		Timestamp:    time.Now(),
		BoardModel:   hr.BoardModel,
		IsDemo:       false,
		Rails:        rails,
		Ext5V:        ext5V,
		MaxCurrentMA: hr.MaxCurrentMA,
		ARMFreqHz:    armFreqHz,
		V3DFreqHz:    v3dFreqHz,
		CPUGovernor:  cpuGov,
		CPUTemp:      cpuTemp,
		CPUTempOK:    cpuTempOK,
		PMICTemp:     pmicTemp,
		PMICTempOK:   pmicTempOK,
		NVMeTemp:     nvmeTemp,
		NVMeTempOK:   nvmeTempOK,
		PCIeGen:      hr.PCIeGen,
		ThrottledRaw: throttled,
		FanRPM:       fanRPM,
		FanPWMPct:    fanPWMPct,
		FanMode:      fanMode,
		HasFanPWM:    hr.FanPWMPath != "",
		HasFanRPM:    hr.FanRPMPath != "",
		CurveSteps:   hr.CurveSteps,
	}, nil
}

func parseTemp(out string, err error) (float64, bool) {
	if err != nil {
		return 0, false
	}
	if m := tempRegex.FindStringSubmatch(out); len(m) == 2 {
		v, err := strconv.ParseFloat(m[1], 64)
		if err == nil {
			return v, true
		}
	}
	return 0, false
}

func (hr *HardwareReader) readSimulated(fanMode string, manualPWM int) Snapshot {
	t := time.Since(hr.StartTime).Seconds()
	load := 0.34 + 0.32*math.Sin(t*0.4) + 0.16*math.Sin(t*1.6) + (rand.Float64()-0.5)*0.06
	load = math.Max(0.05, math.Min(1.0, load))

	hr.mu.Lock()
	demoGov := hr.DemoGov
	hr.mu.Unlock()
	if demoGov == "" {
		demoGov = "schedutil"
	}
	simARMFreq := uint64((1.5 + 0.9*load) * 1e9)
	switch demoGov {
	case "powersave":
		simARMFreq = 1_500_000_000
		load *= 0.65
	case "performance":
		simARMFreq = 2_400_000_000
		load = math.Min(1.0, load*1.15+0.15)
	}

	cpuTemp := 43.0 + 27.0*load
	fanPWM := manualPWM
	if fanMode == "AUTO" {
		for _, step := range hr.CurveSteps {
			if cpuTemp >= step.MinTemp {
				fanPWM = step.DutyPct
			}
		}
	}
	fanRPM := 0
	if fanPWM > 0 {
		fanRPM = int(float64(fanPWM)*44.0) + rand.Intn(40) - 20
	}

	specs := []struct {
		name string
		v, a float64
	}{
		{"VDD_CORE", 0.72 + 0.16*load, 0.85 + 5.10*load},
		{"DDR_VDD2", 1.10, 0.36 + 0.62*load},
		{"3V3_SYS", 3.31, 0.22 + 0.18*load},
		{"1V1_SYS", 1.10, 0.33 + 0.26*load},
		{"0V8_SW", 0.80, 0.39 + 0.31*load},
		{"1V8_SYS", 1.80, 0.17 + 0.09*load},
		{"3V7_WL_SW", 3.70, 0.05 + 0.14*math.Abs(math.Sin(t*0.85))},
		{"DDR_VDDQ", 0.60, 0.07 + 0.11*load},
		{"HDMI", 5.01, 0.035},
		{"0V8_AON", 0.80, 0.012},
		{"3V3_ADC", 3.30, 0.002},
		{"3V3_DAC", 3.30, 0.001},
	}

	rails := make([]RailReading, 0, len(specs))
	for _, sp := range specs {
		rails = append(rails, RailReading{
			Name:  sp.name,
			Label: railLabels[sp.name],
			Volts: sp.v + (rand.Float64()-0.5)*0.004,
			Amps:  math.Max(0, sp.a+(rand.Float64()-0.5)*0.01),
		})
	}

	maxCurrentMA := 5000
	var throttledRaw uint64
	ext5V := 5.12 - 0.14*load + (rand.Float64()-0.5)*0.01
	if hr.DemoWarn {
		maxCurrentMA = 3000
		throttledRaw = 0x50000
		ext5V = 4.92 - 0.14*load + (rand.Float64()-0.5)*0.01
	}

	return Snapshot{
		Timestamp:    time.Now(),
		BoardModel:   hr.BoardModel,
		IsDemo:       true,
		Rails:        rails,
		Ext5V:        ext5V,
		MaxCurrentMA: maxCurrentMA,
		ARMFreqHz:    simARMFreq,
		V3DFreqHz:    uint64((500 + 410*load) * 1e6),
		CPUGovernor:  demoGov,
		CPUTemp:      cpuTemp,
		CPUTempOK:    true,
		PMICTemp:     40.0 + 15.0*load,
		PMICTempOK:   true,
		NVMeTemp:     41.0 + 18.0*load,
		NVMeTempOK:   true,
		PCIeGen:      "Gen 3",
		ThrottledRaw: throttledRaw,
		FanRPM:       fanRPM,
		FanPWMPct:    fanPWM,
		FanMode:      fanMode,
		HasFanPWM:    true, HasFanRPM:    true,
		CurveSteps:   hr.CurveSteps,
	}
}

// --- Bubble Tea Application ---

type tickMsg time.Time

type snapMsg struct {
	snap Snapshot
	err  error
}

type fanSetMsg struct {
	mode   string
	pwmPct int
	err    error
}

type govSetMsg struct {
	gov string
	err error
}

type updateCheckMsg struct {
	available     bool
	latestVersion string
	releaseURL    string
}

type updateCopiedMsg struct{}

func updateCheckDisabledByEnv() bool {
	v := strings.TrimSpace(strings.ToLower(os.Getenv("PIVOLT_NO_UPDATE_CHECK")))
	return v == "1" || v == "true" || v == "yes"
}

func parseSemver(v string) (major, minor, patch int, pre string, ok bool) {
	v = strings.TrimSpace(v)
	v = strings.TrimPrefix(v, "v")
	if v == "" {
		return 0, 0, 0, "", false
	}
	if base, _, hasBuild := strings.Cut(v, "+"); hasBuild {
		v = base
	}
	if base, p, hasPre := strings.Cut(v, "-"); hasPre {
		v = base
		pre = p
	}
	parts := strings.Split(v, ".")
	if len(parts) != 3 {
		return 0, 0, 0, "", false
	}
	var err error
	if major, err = strconv.Atoi(parts[0]); err != nil || major < 0 {
		return 0, 0, 0, "", false
	}
	if minor, err = strconv.Atoi(parts[1]); err != nil || minor < 0 {
		return 0, 0, 0, "", false
	}
	if patch, err = strconv.Atoi(parts[2]); err != nil || patch < 0 {
		return 0, 0, 0, "", false
	}
	return major, minor, patch, pre, true
}

// isNewerVersion returns true if latest represents a strictly newer semver than current.
func isNewerVersion(latest, current string) bool {
	lMaj, lMin, lPat, lPre, lOK := parseSemver(latest)
	cMaj, cMin, cPat, cPre, cOK := parseSemver(current)
	if !lOK || !cOK {
		return false
	}
	if lMaj != cMaj {
		return lMaj > cMaj
	}
	if lMin != cMin {
		return lMin > cMin
	}
	if lPat != cPat {
		return lPat > cPat
	}
	return lPre == "" && cPre != ""
}

func checkUpdateCmd(endpoint, currentVersion string) tea.Cmd {
	return func() tea.Msg {
		ctx, cancel := context.WithTimeout(context.Background(), updateCheckTimeout)
		defer cancel()

		req, err := http.NewRequestWithContext(ctx, http.MethodGet, endpoint, nil)
		if err != nil {
			return updateCheckMsg{}
		}
		req.Header.Set("User-Agent", "pivolt/"+currentVersion)
		req.Header.Set("Accept", "application/vnd.github+json")

		client := &http.Client{Timeout: updateCheckTimeout}
		resp, err := client.Do(req)
		if err != nil {
			return updateCheckMsg{}
		}
		defer resp.Body.Close()

		if resp.StatusCode != http.StatusOK {
			return updateCheckMsg{}
		}

		var payload struct {
			TagName string `json:"tag_name"`
			HTMLURL string `json:"html_url"`
		}
		if err := json.NewDecoder(io.LimitReader(resp.Body, 64*1024)).Decode(&payload); err != nil {
			return updateCheckMsg{}
		}

		tag := strings.TrimSpace(payload.TagName)
		if !isNewerVersion(tag, currentVersion) {
			return updateCheckMsg{}
		}
		url := strings.TrimSpace(payload.HTMLURL)
		if url == "" {
			url = githubReleasesPageURL
		}
		return updateCheckMsg{
			available:     true,
			latestVersion: tag,
			releaseURL:    url,
		}
	}
}

func openBrowserCmd(url string) tea.Cmd {
	return func() tea.Msg {
		if !strings.HasPrefix(url, "https://") {
			return nil
		}
		var bin string
		switch runtime.GOOS {
		case "darwin":
			bin = "open"
		case "linux":
			bin = "xdg-open"
		default:
			return nil
		}
		cmd := exec.Command(bin, url)
		if err := cmd.Start(); err == nil {
			go func() { _ = cmd.Wait() }()
		}
		return nil
	}
}

func copyToClipboardCmd(text string) tea.Cmd {
	return func() tea.Msg {
		// Emit OSC 52 so clipboard copy works over SSH as well as local terminals.
		encoded := base64.StdEncoding.EncodeToString([]byte(text))
		_, _ = fmt.Fprintf(os.Stdout, "\x1b]52;c;%s\x07", encoded)

		// Also try native OS clipboard utilities for local desktop sessions.
		type clipTool struct {
			name string
			args []string
		}
		var tools []clipTool
		switch runtime.GOOS {
		case "darwin":
			tools = []clipTool{{name: "pbcopy"}}
		case "linux":
			tools = []clipTool{
				{name: "wl-copy"},
				{name: "xclip", args: []string{"-selection", "clipboard"}},
				{name: "xsel", args: []string{"--clipboard", "--input"}},
			}
		}
		for _, t := range tools {
			if path, err := exec.LookPath(t.name); err == nil {
				cmd := exec.Command(path, t.args...)
				cmd.Stdin = strings.NewReader(text)
				if err := cmd.Run(); err == nil {
					break
				}
			}
		}
		return updateCopiedMsg{}
	}
}

type stressRunner struct {
	mu     sync.Mutex
	cancel context.CancelFunc
	active bool
}

func (s *stressRunner) Active() bool {
	if s == nil {
		return false
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.active
}

func (s *stressRunner) Toggle() bool {
	if s == nil {
		return false
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.active {
		if s.cancel != nil {
			s.cancel()
			s.cancel = nil
		}
		s.active = false
		return false
	}
	ctx, cancel := context.WithCancel(context.Background())
	s.cancel = cancel
	s.active = true
	workers := runtime.NumCPU()
	if workers < 1 {
		workers = 1
	}
	for i := 0; i < workers; i++ {
		go func() {
			x := 1.000001
			for {
				for j := 0; j < 1024; j++ {
					x = math.Sqrt(x*1.000001 + 1.0)
					if x > 1e12 {
						x = 1.000001
					}
				}
				select {
				case <-ctx.Done():
					return
				default:
				}
			}
		}()
	}
	return true
}

func (s *stressRunner) Stop() {
	if s == nil {
		return
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.cancel != nil {
		s.cancel()
		s.cancel = nil
	}
	s.active = false
}

const maxTrendHistory = 512

type model struct {
	reader         *HardwareReader
	stress         *stressRunner
	logger         *csvLogger
	interval       time.Duration
	snap           Snapshot
	hasSnap        bool
	reading        bool
	err            error
	fanErr         string
	samples60s     []TimedSample
	trendHistory   []float64
	sessionPeakW   float64
	sessionSumW    float64
	sessionSamples int
	sessionEnergyW float64
	sessionStart   time.Time
	sortByWatts     bool
	showRailVA      bool
	paused          bool
	showDemoNotice  bool
	showQuitConfirm bool
	showUpdateModal bool
	updateAvailable bool
	updateDismissed bool
	updateCopied    bool
	noUpdateCheck   bool
	latestVersion   string
	releaseURL      string
	themeIdx        int
	themeToastExp   time.Time
	govToastExp     time.Time
	govErr          string
	tickCount       int
	width          int
	height         int
}

func tickCmd(d time.Duration) tea.Cmd {
	return tea.Tick(d, func(t time.Time) tea.Msg {
		return tickMsg(t)
	})
}

func readSnapCmd(r *HardwareReader) tea.Cmd {
	return func() tea.Msg {
		snap, err := r.Read()
		return snapMsg{snap: snap, err: err}
	}
}

func setFanCmd(r *HardwareReader, mode string, pwmPct int) tea.Cmd {
	return func() tea.Msg {
		err := r.SetFan(mode, pwmPct)
		return fanSetMsg{mode: mode, pwmPct: pwmPct, err: err}
	}
}

func cycleGovCmd(r *HardwareReader, current string) tea.Cmd {
	return func() tea.Msg {
		gov, err := r.CycleGovernor(current)
		return govSetMsg{gov: gov, err: err}
	}
}

func (m model) Init() tea.Cmd {
	cmds := []tea.Cmd{readSnapCmd(m.reader), tickCmd(m.interval)}
	if !m.noUpdateCheck && !updateCheckDisabledByEnv() {
		cmds = append(cmds, checkUpdateCmd(githubLatestReleaseAPI, appVersion))
	}
	return tea.Batch(cmds...)
}

func (m model) Update(msg tea.Msg) (tea.Model, tea.Cmd) {
	switch msg := msg.(type) {
	case tea.WindowSizeMsg:
		m.width = msg.Width
		m.height = msg.Height
		return m, nil

	case tickMsg:
		m.tickCount++
		if !m.paused && !m.reading && m.reader != nil {
			m.reading = true
			return m, tea.Batch(readSnapCmd(m.reader), tickCmd(m.interval))
		}
		return m, tickCmd(m.interval)

	case snapMsg:
		m.reading = false
		if msg.err != nil {
			m.err = msg.err
			return m, nil
		}
		m.err = nil
		newSnap := msg.snap
		w := newSnap.TotalWatts()
		if m.hasSnap {
			dtHours := newSnap.Timestamp.Sub(m.snap.Timestamp).Hours()
			if dtHours > 0 && dtHours < 1 {
				m.sessionEnergyW += w * dtHours
			}
		}
		m.snap = newSnap
		m.hasSnap = true

		m.samples60s = append(m.samples60s, TimedSample{
			Timestamp: newSnap.Timestamp,
			Watts:     w,
		})
		cutoff := newSnap.Timestamp.Add(-60 * time.Second)
		trimIdx := 0
		for trimIdx < len(m.samples60s) && m.samples60s[trimIdx].Timestamp.Before(cutoff) {
			trimIdx++
		}
		if trimIdx > 0 {
			n := copy(m.samples60s, m.samples60s[trimIdx:])
			m.samples60s = m.samples60s[:n]
		}
		m.trendHistory = append(m.trendHistory, w)
		if len(m.trendHistory) > maxTrendHistory {
			n := copy(m.trendHistory, m.trendHistory[len(m.trendHistory)-maxTrendHistory:])
			m.trendHistory = m.trendHistory[:n]
		}

		if w > m.sessionPeakW {
			m.sessionPeakW = w
		}
		m.sessionSumW += w
		m.sessionSamples++
		if m.logger != nil {
			_ = m.logger.Write(newSnap)
		}
		return m, nil

	case fanSetMsg:
		if msg.err != nil {
			if strings.Contains(msg.err.Error(), "no PWM fan") {
				m.fanErr = "No PWM Fan detected"
			} else {
				m.fanErr = "Fan write denied (run with sudo)"
			}
		} else {
			m.fanErr = ""
			m.snap.FanMode = msg.mode
			if msg.mode == "MANUAL" {
				m.snap.FanPWMPct = msg.pwmPct
			}
		}
		return m, nil

	case govSetMsg:
		if msg.err != nil {
			m.govErr = "Gov write denied (sudo)"
		} else {
			m.govErr = ""
			m.snap.CPUGovernor = msg.gov
		}
		m.govToastExp = time.Now().Add(2500 * time.Millisecond)
		return m, nil

	case updateCheckMsg:
		if msg.available {
			m.updateAvailable = true
			m.latestVersion = msg.latestVersion
			m.releaseURL = msg.releaseURL
		}
		return m, nil

	case updateCopiedMsg:
		m.updateCopied = true
		return m, nil

	case tea.KeyMsg:
		key := strings.ToLower(msg.String())
		if m.showQuitConfirm {
			switch key {
			case "a", "enter":
				m.stress.Stop()
				if m.reader != nil {
					m.reader.SetKeepManualOnExit(false)
					m.reader.SetGovExitMode("restore")
				}
				return m, tea.Quit
			case "o":
				if m.reader != nil && m.reader.HasGovernor("ondemand") {
					m.stress.Stop()
					m.reader.SetKeepManualOnExit(false)
					m.reader.SetGovExitMode("ondemand")
					return m, tea.Quit
				}
			case "m", "k":
				m.stress.Stop()
				if m.reader != nil {
					m.reader.SetKeepManualOnExit(true)
					m.reader.SetGovExitMode("keep")
				}
				return m, tea.Quit
			case "esc", "c":
				m.showQuitConfirm = false
			case "ctrl+c":
				m.stress.Stop()
				if m.reader != nil {
					m.reader.SetKeepManualOnExit(false)
					m.reader.SetGovExitMode("restore")
				}
				return m, tea.Quit
			}
			return m, nil
		}
		if m.showDemoNotice {
			switch key {
			case "q", "ctrl+c":
				m.stress.Stop()
				return m, tea.Quit
			case "enter", " ", "esc":
				m.showDemoNotice = false
			}
			return m, nil
		}
		if m.showUpdateModal {
			switch key {
			case "esc", "enter", " ", "u":
				m.showUpdateModal = false
				m.updateCopied = false
			case "d":
				m.showUpdateModal = false
				m.updateCopied = false
				m.updateDismissed = true
			case "c":
				return m, copyToClipboardCmd(pivoltInstallCmd)
			case "o":
				if m.releaseURL != "" {
					return m, openBrowserCmd(m.releaseURL)
				}
			case "q":
				m.showUpdateModal = false
				if m.reader != nil {
					fanMode, _ := m.reader.FanState()
					govMod, _, _ := m.reader.GovernorModified()
					if fanMode == "MANUAL" || govMod {
						m.showQuitConfirm = true
						return m, nil
					}
				}
				m.stress.Stop()
				return m, tea.Quit
			case "ctrl+c":
				m.stress.Stop()
				if m.reader != nil {
					m.reader.SetKeepManualOnExit(false)
					m.reader.SetGovExitMode("restore")
				}
				return m, tea.Quit
			}
			return m, nil
		}
		switch key {
		case "q":
			if m.err == nil && m.hasSnap && m.reader != nil {
				fanMode, _ := m.reader.FanState()
				govMod, _, _ := m.reader.GovernorModified()
				if fanMode == "MANUAL" || govMod {
					m.showQuitConfirm = true
					return m, nil
				}
			}
			m.stress.Stop()
			return m, tea.Quit
		case "ctrl+c":
			m.stress.Stop()
			if m.reader != nil {
				m.reader.SetKeepManualOnExit(false)
				m.reader.SetGovExitMode("restore")
			}
			return m, tea.Quit
		case "b":
			if m.stress != nil {
				m.stress.Toggle()
			}
		case "g":
			if m.reader != nil {
				return m, cycleGovCmd(m.reader, m.snap.CPUGovernor)
			}
		case "p":
			m.paused = !m.paused
		case "u":
			if m.hasVisibleUpdate() {
				m.showUpdateModal = true
			}
		case "s":
			m.sortByWatts = !m.sortByWatts
		case "v":
			m.showRailVA = !m.showRailVA
		case "t":
			m.themeIdx = (m.themeIdx + 1) % len(themes)
			m.themeToastExp = time.Now().Add(2500 * time.Millisecond)
		case "r":
			m.sessionPeakW = 0
			m.sessionSumW = 0
			m.sessionSamples = 0
			m.sessionEnergyW = 0
			m.samples60s = nil
			m.trendHistory = nil
			m.sessionStart = time.Now()
		case "m":
			if m.reader != nil && !m.reader.DemoMode && m.reader.FanPWMPath == "" {
				m.fanErr = "No PWM Fan detected"
				return m, nil
			}
			fanMode, manualPWM := m.reader.FanState()
			nextMode := "MANUAL"
			if fanMode == "MANUAL" {
				nextMode = "AUTO"
			}
			m.fanErr = ""
			return m, setFanCmd(m.reader, nextMode, manualPWM)
		case "+", "=":
			if m.reader != nil && !m.reader.DemoMode && m.reader.FanPWMPath == "" {
				m.fanErr = "No PWM Fan detected"
				return m, nil
			}
			fanMode, manualPWM := m.reader.FanState()
			if fanMode != "MANUAL" {
				m.fanErr = "Switch to MANUAL [M] to adjust PWM"
				return m, nil
			}
			return m, setFanCmd(m.reader, "MANUAL", manualPWM+5)
		case "-", "_":
			if m.reader != nil && !m.reader.DemoMode && m.reader.FanPWMPath == "" {
				m.fanErr = "No PWM Fan detected"
				return m, nil
			}
			fanMode, manualPWM := m.reader.FanState()
			if fanMode != "MANUAL" {
				m.fanErr = "Switch to MANUAL [M] to adjust PWM"
				return m, nil
			}
			return m, setFanCmd(m.reader, "MANUAL", manualPWM-5)
		}
	}
	return m, nil
}

func (m model) hasVisibleUpdate() bool {
	return m.updateAvailable && !m.updateDismissed && m.latestVersion != ""
}

func (m model) calc60sStats() (peak, avg, energyWh float64, history []float64) {
	if len(m.samples60s) == 0 {
		return 0, 0, 0, nil
	}
	var sum float64
	peak = m.samples60s[0].Watts
	history = make([]float64, len(m.samples60s))

	for i, s := range m.samples60s {
		history[i] = s.Watts
		sum += s.Watts
		if s.Watts > peak {
			peak = s.Watts
		}
		if i > 0 {
			dtHours := s.Timestamp.Sub(m.samples60s[i-1].Timestamp).Hours()
			if dtHours > 0 && dtHours < 1 {
				energyWh += s.Watts * dtHours
			}
		}
	}
	avg = sum / float64(len(m.samples60s))
	return peak, avg, energyWh, history
}

// --- Responsive Layout ---

const (
	// Matches btop's default minimum terminal size (80x24).
	minDashboardW = 80
	minDashboardH = 24
)

func (m model) View() string {
	th := themes[m.themeIdx]

	W, H := m.width, m.height
	if W <= 0 || H <= 0 {
		W, H = 116, 26
	}

	if W < minDashboardW || H < minDashboardH {
		return renderSizeNotice(W, H, minDashboardW, minDashboardH, th)
	}
	if m.err != nil {
		return renderNotice(W, H,
			fmt.Sprintf("Telemetry Error: %v\nEnsure vcgencmd is installed and user is in the 'video' group.\nPress [Q] to quit.", m.err),
			th.Red)
	}
	if !m.hasSnap {
		if m.showDemoNotice {
			return fitBlock(lipgloss.Place(W, H, lipgloss.Center, lipgloss.Center, renderUnsupportedBox(W, th)), W, H)
		}
		return renderNotice(W, H, "Initializing PiVOLT telemetry...", th.Cyan)
	}

	var base string
	if W >= 100 {
		base = m.viewWide(W, H, th)
	} else {
		base = m.viewStacked(W, H, th)
	}

	if m.showDemoNotice {
		return overlayCentered(base, renderUnsupportedBox(W, th), W, H)
	}
	if m.showQuitConfirm {
		fanMode, manualPWM := m.reader.FanState()
		govMod, initGov, curGov := m.reader.GovernorModified()
		if curGov == "" {
			curGov = m.snap.CPUGovernor
		}
		hasOndemand := m.reader.HasGovernor("ondemand")
		return overlayCentered(base, renderQuitConfirmBox(W, fanMode == "MANUAL", manualPWM, govMod, initGov, curGov, hasOndemand, th), W, H)
	}
	if m.showUpdateModal {
		return overlayCentered(base, renderUpdateBox(W, appVersion, m.latestVersion, m.releaseURL, m.updateCopied, th), W, H)
	}
	return base
}

func (m model) viewWide(W, H int, th Theme) string {
	usableW, usableH := W-4, H-2
	topMin, bottomMin := 5, 7

	// The big wordmark needs a little more height when the vitals have to sit
	// underneath it instead of beside it.
	logoRows, logoW := buildLogoRows(m.tickCount, th)
	brandW := logoW
	if badges := m.badgePills(th); len(badges) > 0 {
		badgeRowW := ansi.StringWidth(strings.Join(badges, " ")) + 1 + len(appVersion)
		if badgeRowW > brandW {
			brandW = badgeRowW
		}
	}
	topWant := 6
	sideWant := len(logoRows) + 3
	if sideWant < 7 {
		sideWant = 7
	}
	if width := usableW * 55 / 100; width-4 >= brandW+3+18 {
		topWant = sideWant
	} else if width-4 >= logoW {
		topWant = len(logoRows) + 4
	}

	// Leave a blank row between the dashboard body and the keybind footer
	// whenever the panels still fit at their minimum heights.
	gap := 0
	if usableH-2 >= topMin+bottomMin {
		gap = 1
	}
	avail := usableH - 1 - gap

	top := avail - bottomMin
	if top > topWant {
		top = topWant
	}
	if top < topMin {
		top = topMin
	}
	bottom := avail - top

	leftW := usableW * 55 / 100
	if leftW < 46 {
		leftW = 46
	}
	if leftW > usableW-41 {
		leftW = usableW - 41
	}
	rightW := usableW - leftW - 1

	border := func(c lipgloss.Color) lipgloss.Color {
		if m.stress.Active() {
			return th.Red
		}
		return c
	}
	header := panel(m.headerContent(leftW-4, top-2, th), leftW, top, border(th.Border))
	fan := panel(m.fanContent(rightW-4, top-2, th), rightW, top, border(th.Cyan))
	power := panel(m.powerContent(leftW-4, bottom-2, th), leftW, bottom, border(th.Accent))
	rails := panel(m.renderRailsContent(rightW-4, bottom-2, th), rightW, bottom, border(th.Primary))
	defaultGov := ""
	if m.reader != nil {
		defaultGov = m.reader.DefaultGovernor()
	}
	footer := renderFooterWithUpdate(usableW, m.sortByWatts, m.showRailVA, m.hasVisibleUpdate(), m.snap.CPUGovernor, defaultGov, th)

	topRow := lipgloss.JoinHorizontal(lipgloss.Top, header, " ", fan)
	bottomRow := lipgloss.JoinHorizontal(lipgloss.Top, power, " ", rails)
	blocks := []string{topRow, bottomRow}
	if gap > 0 {
		blocks = append(blocks, strings.Repeat(" ", usableW))
	}
	blocks = append(blocks, footer)
	body := lipgloss.JoinVertical(lipgloss.Left, blocks...)

	return panel(body, W, H, border(th.Border))
}

// stripTitleGap removes the blank spacer row that directly follows a panel's
// title line, so compact layouts can spend that row on data instead.
func stripTitleGap(s string) string {
	lines := strings.Split(s, "\n")
	if len(lines) > 1 && strings.TrimSpace(lines[1]) == "" {
		out := make([]string, 0, len(lines)-1)
		out = append(out, lines[0])
		out = append(out, lines[2:]...)
		return strings.Join(out, "\n")
	}
	return s
}

func (m model) viewStacked(W, H int, th Theme) string {
	// Individual cells, stacked directly against each other: the gap between
	// them is only the two adjacent borders, with no blank rows.
	mins := []int{4, 6, 6, 6} // outer heights
	sumMin := 0
	for _, v := range mins {
		sumMin += v
	}

	avail := H - 1 // reserve the footer row
	gap := 0
	if avail-sumMin >= 5 {
		gap = 1
		avail--
	}

	heights := distributeRows(avail,
		mins,
		[]int{4, 6, 10, 10},
		[]float64{0.10, 0.15, 0.40, 0.35},
	)

	border := func(c lipgloss.Color) lipgloss.Color {
		if m.stress.Active() {
			return th.Red
		}
		return c
	}
	header := panel(m.headerContent(W-4, heights[0]-2, th), W, heights[0], border(th.Border))
	// Dense stacked layout: drop the title spacer row and let the same panel use
	// that row for telemetry instead (this is what gives the rails an extra row).
	fan := panel(stripTitleGap(m.fanContent(W-4, heights[1]-1, th)), W, heights[1], border(th.Cyan))
	power := panel(stripTitleGap(m.powerContent(W-4, heights[2]-1, th)), W, heights[2], border(th.Accent))
	rails := panel(stripTitleGap(m.renderRailsContent(W-4, heights[3]-1, th)), W, heights[3], border(th.Primary))

	// Keep the keybind row aligned with the panel content (border + padding).
	defaultGov := ""
	if m.reader != nil {
		defaultGov = m.reader.DefaultGovernor()
	}
	footer := "  " + renderFooterWithUpdate(W-2, m.sortByWatts, m.showRailVA, m.hasVisibleUpdate(), m.snap.CPUGovernor, defaultGov, th)

	blocks := []string{header, fan, power, rails}
	if gap > 0 {
		blocks = append(blocks, strings.Repeat(" ", W))
	}
	blocks = append(blocks, footer)
	body := lipgloss.JoinVertical(lipgloss.Left, blocks...)
	return fitBlock(body, W, H)
}

// --- Fit & Budget Helpers ---

func fitLine(s string, w int) string {
	if w <= 0 {
		return ""
	}
	s = truncateWidth(s, w)
	if pad := w - ansi.StringWidth(s); pad > 0 {
		s += strings.Repeat(" ", pad)
	}
	return s
}

func fitBlock(s string, w, h int) string {
	if w <= 0 || h <= 0 {
		return ""
	}
	lines := strings.Split(s, "\n")
	out := make([]string, h)
	for i := 0; i < h; i++ {
		if i < len(lines) {
			out[i] = fitLine(lines[i], w)
		} else {
			out[i] = strings.Repeat(" ", w)
		}
	}
	return strings.Join(out, "\n")
}

func truncateWidth(s string, w int) string {
	if w <= 0 {
		return ""
	}
	if ansi.StringWidth(s) <= w {
		return s
	}
	if w == 1 {
		return "…"
	}
	return ansi.Truncate(s, w, "…")
}

func spreadLine(left, right string, w int) string {
	if w <= 0 {
		return ""
	}
	lw, rw := ansi.StringWidth(left), ansi.StringWidth(right)
	if lw+rw+1 > w {
		if rw > w/2 {
			right = truncateWidth(right, w/2)
			rw = ansi.StringWidth(right)
		}
		if lw+rw+1 > w {
			left = truncateWidth(left, w-rw-1)
			lw = ansi.StringWidth(left)
		}
	}
	gap := w - lw - rw
	if gap < 1 {
		gap = 1
	}
	return left + strings.Repeat(" ", gap) + right
}

// distributeRows backfills each row budget to its minimum first, then grows
// panels towards their wants in weighted order.
func distributeRows(avail int, mins, wants []int, weights []float64) []int {
	out := make([]int, len(mins))
	total := 0
	for i := range out {
		out[i] = mins[i]
		if out[i] < 1 {
			out[i] = 1
		}
		total += out[i]
	}
	if avail < total {
		deficit := total - avail
		for deficit > 0 {
			biggest := 0
			for i := range out {
				if out[i] > 1 && (out[biggest] <= 1 || out[i] > out[biggest]) {
					biggest = i
				}
			}
			if out[biggest] <= 1 {
				break
			}
			out[biggest]--
			deficit--
		}
		return out
	}

	left := avail - total
	for left > 0 {
		best := -1
		bestScore := -1.0
		for i := range out {
			if out[i] >= wants[i] {
				continue
			}
			score := float64(wants[i]-out[i]) * weights[i]
			if score > bestScore {
				bestScore = score
				best = i
			}
		}
		if best < 0 {
			break
		}
		out[best]++
		left--
	}

	// Every panel is at its wanted height but rows remain (very tall window):
	// keep growing in weight order so the body still fills the terminal exactly.
	if left > 0 {
		order := make([]int, len(out))
		for i := range order {
			order[i] = i
		}
		sort.SliceStable(order, func(a, b int) bool {
			return weights[order[a]] > weights[order[b]]
		})
		for k := 0; left > 0; k++ {
			out[order[k%len(order)]]++
			left--
		}
	}
	return out
}

func panel(content string, outerW, outerH int, border lipgloss.Color) string {
	if outerW <= 0 || outerH <= 0 {
		return ""
	}
	if outerW < 4 || outerH < 2 {
		return fitBlock(content, outerW, outerH)
	}
	innerW, innerH := outerW-4, outerH-2
	return lipgloss.NewStyle().
		Border(lipgloss.RoundedBorder()).
		BorderForeground(border).
		Padding(0, 1).
		Width(innerW + 2).
		Height(innerH).
		Render(fitBlock(content, innerW, innerH))
}

func renderNotice(W, H int, msg string, fg lipgloss.Color) string {
	if W < 1 {
		W = 1
	}
	if H < 1 {
		H = 1
	}
	body := lipgloss.NewStyle().
		Foreground(fg).
		Bold(true).
		Align(lipgloss.Center).
		Width(W).
		Render(msg)
	return lipgloss.Place(W, H, lipgloss.Center, lipgloss.Center, body)
}

func overlayCentered(base, modal string, W, H int) string {
	baseLines := strings.Split(fitBlock(base, W, H), "\n")
	modalLines := strings.Split(modal, "\n")
	modalH := len(modalLines)
	modalW := 0
	for _, ml := range modalLines {
		if w := ansi.StringWidth(ml); w > modalW {
			modalW = w
		}
	}

	top := (H - modalH) / 2
	if top < 0 {
		top = 0
	}
	left := (W - modalW) / 2
	if left < 0 {
		left = 0
	}

	for i, mLine := range modalLines {
		row := top + i
		if row < 0 || row >= H {
			continue
		}
		bLine := baseLines[row]
		mw := ansi.StringWidth(mLine)
		prefix := ansi.Cut(bLine, 0, left)
		if pw := ansi.StringWidth(prefix); pw < left {
			prefix += strings.Repeat(" ", left-pw)
		}
		suffix := ""
		if rightStart := left + mw; rightStart < W {
			suffix = ansi.Cut(bLine, rightStart, W)
		}
		baseLines[row] = fitLine(prefix+"\x1b[0m"+mLine+"\x1b[0m"+suffix, W)
	}
	return strings.Join(baseLines, "\n")
}

func renderUnsupportedBox(W int, th Theme) string {
	boxW := 68
	if W-4 < boxW {
		boxW = W - 4
	}
	if boxW < 30 {
		boxW = W
	}

	title := lipgloss.NewStyle().Foreground(th.Yellow).Bold(true).
		Render("⚠ Unsupported Device — Demo Mode")
	body := lipgloss.NewStyle().Foreground(th.Text).Render(
		"This hardware is not supported for live PiVOLT telemetry.\n\n" +
			"Supported devices: Raspberry Pi 5, Pi 500, and Compute Module 5\n" +
			"(BCM2712 SoC with PMIC ADC).\n\n" +
			"You are currently looking at simulated Demo Mode telemetry.")
	prompt := lipgloss.NewStyle().Foreground(th.Cyan).Bold(true).
		Render("Press [Enter] or [Space] to continue, or [Q] to quit.")

	content := title + "\n\n" + body + "\n\n" + prompt
	return lipgloss.NewStyle().
		Border(lipgloss.RoundedBorder()).
		BorderForeground(th.Yellow).
		Padding(1, 2).
		Width(boxW).
		Render(content)
}

func renderQuitConfirmBox(W int, fanManual bool, manualPWM int, govMod bool, initGov, curGov string, hasOndemand bool, th Theme) string {
	boxW := 70
	if W-4 < boxW {
		boxW = W - 4
	}
	if boxW < 30 {
		boxW = W
	}

	govSummary := ""
	if curGov != "" {
		govSummary = fmt.Sprintf("CPU Governor: %s", curGov)
		if govMod && initGov != "" {
			govSummary += fmt.Sprintf(" (started as %s)", initGov)
		}
	}

	var titleText, bodyText, restoreLabel, keepLabel string
	var opts []string
	switch {
	case fanManual && govMod:
		titleText = "⚠ Manual Fan & CPU Governor Active"
		bodyText = fmt.Sprintf(
			"Fan is locked in MANUAL at %d%% PWM.\n%s\n\nHow would you like to exit?",
			manualPWM, govSummary,
		)
		restoreLabel = fmt.Sprintf("[A] / [Enter]  Restore AUTO fan & %s governor & quit (Recommended)", initGov)
		keepLabel = fmt.Sprintf("[K] / [M]      Keep MANUAL (%d%%) & %s governor & quit", manualPWM, curGov)
	case govMod:
		titleText = "⚠ Non-Default CPU Governor Active"
		if initGov != "" && initGov != curGov {
			bodyText = fmt.Sprintf(
				"%s\nKeeping %s will persist after PiVOLT exits.\n\nHow would you like to exit?",
				govSummary, curGov,
			)
			if initGov == "ondemand" {
				restoreLabel = "[A] / [Enter]  Restore ondemand (Pi default) & quit (Recommended)"
			} else {
				restoreLabel = fmt.Sprintf("[A] / [Enter]  Restore %s governor (at startup) & quit (Recommended)", initGov)
			}
		} else {
			bodyText = fmt.Sprintf(
				"CPU Governor: %s (Pi default is ondemand)\nKeeping %s will persist after PiVOLT exits.\n\nHow would you like to exit?",
				curGov, curGov,
			)
			restoreLabel = "[A] / [Enter]  Reset to ondemand (Pi default) & quit (Recommended)"
		}
		keepLabel = fmt.Sprintf("[K] / [M]      Keep current (%s) governor & quit", curGov)
	default:
		titleText = "⚠ Manual Fan Mode Active"
		extra := ""
		if govSummary != "" {
			extra = "\n" + govSummary
		}
		bodyText = fmt.Sprintf(
			"The fan is currently locked in MANUAL mode at %d%% PWM.\n"+
				"Leaving it in MANUAL mode disables automatic thermal fan curve\n"+
				"control after PiVOLT exits.%s\n\n"+
				"How would you like to exit?",
			manualPWM, extra,
		)
		restoreLabel = "[A] / [Enter]  Restore AUTO thermal curve & quit (Recommended)"
		keepLabel = fmt.Sprintf("[M]            Keep MANUAL (%d%% PWM) & quit", manualPWM)
	}

	title := lipgloss.NewStyle().Foreground(th.Peach).Bold(true).Render(titleText)
	body := lipgloss.NewStyle().Foreground(th.Text).Render(bodyText)
	opts = append(opts, lipgloss.NewStyle().Foreground(th.Green).Bold(true).Render(restoreLabel))
	if govMod && hasOndemand && initGov != "ondemand" && initGov != curGov {
		opts = append(opts, lipgloss.NewStyle().Foreground(th.Cyan).Bold(true).
			Render("[O]            Reset to ondemand (Pi default) & quit"))
	}
	opts = append(opts, lipgloss.NewStyle().Foreground(th.Peach).Bold(true).Render(keepLabel))
	opts = append(opts, lipgloss.NewStyle().Foreground(th.Muted).
		Render("[Esc]          Cancel and return to dashboard"))

	content := title + "\n\n" + body + "\n\n" + strings.Join(opts, "\n")
	return lipgloss.NewStyle().
		Border(lipgloss.RoundedBorder()).
		BorderForeground(th.Peach).
		Padding(1, 2).
		Width(boxW).
		Render(content)
}

func renderUpdateBox(W int, currentVer, latestVer, releaseURL string, copied bool, th Theme) string {
	boxW := 88
	if W-4 < boxW {
		boxW = W - 4
	}
	if boxW < 36 {
		boxW = W
	}
	if releaseURL == "" {
		releaseURL = githubReleasesPageURL
	}

	title := lipgloss.NewStyle().Foreground(th.Green).Bold(true).
		Render("⬆ PiVOLT Update Available")

	verLine := lipgloss.NewStyle().Foreground(th.Muted).Render("Current: ") +
		lipgloss.NewStyle().Foreground(th.Text).Bold(true).Render(currentVer) +
		lipgloss.NewStyle().Foreground(th.Muted).Render("  →  Latest: ") +
		lipgloss.NewStyle().Foreground(th.Green).Bold(true).Render(latestVer)

	cmdLabel := lipgloss.NewStyle().Foreground(th.Text).Render("Update using the installer:")
	cmdLine := lipgloss.NewStyle().Foreground(th.Cyan).Bold(true).Render("  " + pivoltInstallCmd)

	urlLabel := lipgloss.NewStyle().Foreground(th.Text).Render("Release notes & downloads:")
	urlLine := lipgloss.NewStyle().Foreground(th.Accent).Underline(true).Render("  " + releaseURL)

	actions := lipgloss.NewStyle().Foreground(th.Green).Bold(true).Render("[C]") +
		lipgloss.NewStyle().Foreground(th.Text).Render(" Copy Command   ") +
		lipgloss.NewStyle().Foreground(th.Cyan).Bold(true).Render("[O]") +
		lipgloss.NewStyle().Foreground(th.Text).Render(" Open Release Page   ") +
		lipgloss.NewStyle().Foreground(th.Yellow).Bold(true).Render("[D]") +
		lipgloss.NewStyle().Foreground(th.Text).Render(" Dismiss   ") +
		lipgloss.NewStyle().Foreground(th.Muted).Bold(true).Render("[Esc/Enter]") +
		lipgloss.NewStyle().Foreground(th.Muted).Render(" Close")

	lines := []string{
		title,
		"",
		verLine,
		"",
		cmdLabel,
		cmdLine,
	}
	if copied {
		lines = append(lines, lipgloss.NewStyle().Foreground(th.Green).Bold(true).Render("  ✓ Copied command to clipboard"))
	}
	lines = append(lines,
		"",
		urlLabel,
		urlLine,
		"",
		actions,
	)

	content := strings.Join(lines, "\n")

	return lipgloss.NewStyle().
		Border(lipgloss.RoundedBorder()).
		BorderForeground(th.Green).
		Padding(1, 2).
		Width(boxW).
		Render(content)
}

// renderSizeNotice mirrors btop's "Terminal size too small" screen: a plain
// background with the current size in red/green depending on which axis is
// below the requirement, followed by the required size.
func renderSizeNotice(W, H, minW, minH int, th Theme) string {
	if W < 1 {
		W = 1
	}
	if H < 1 {
		H = 1
	}

	base := lipgloss.NewStyle().Background(th.Bg).Foreground(th.Text)
	pad := lipgloss.NewStyle().Background(th.Bg)
	val := func(v, min int) string {
		c := th.Green
		if v < min {
			c = th.Red
		}
		return lipgloss.NewStyle().Background(th.Bg).Foreground(c).Bold(true).Render(strconv.Itoa(v))
	}

	lines := []string{
		base.Bold(true).Render("Terminal size too small:"),
		base.Render(" Width = ") + val(W, minW) + base.Render(" Height = ") + val(H, minH),
		base.Render(""),
		base.Render("Needed for current config:"),
		base.Render(fmt.Sprintf("Width = %d Height = %d", minW, minH)),
	}
	for i, line := range lines {
		lines[i] = truncateWidth(line, W)
	}
	if len(lines) > H {
		lines = lines[:H]
	}

	blockW := 0
	for _, line := range lines {
		if w := ansi.StringWidth(line); w > blockW {
			blockW = w
		}
	}
	leftPad := (W - blockW) / 2
	if leftPad < 0 {
		leftPad = 0
	}
	topPad := (H - len(lines)) / 2
	if topPad < 0 {
		topPad = 0
	}

	blank := pad.Render(strings.Repeat(" ", W))
	out := make([]string, 0, H)
	for row := 0; row < H; row++ {
		idx := row - topPad
		if idx < 0 || idx >= len(lines) {
			out = append(out, blank)
			continue
		}
		line := lines[idx]
		right := W - leftPad - ansi.StringWidth(line)
		if right < 0 {
			right = 0
		}
		out = append(out,
			pad.Render(strings.Repeat(" ", leftPad))+line+pad.Render(strings.Repeat(" ", right)))
	}
	return strings.Join(out, "\n")
}

func joinColumns(left []string, leftW int, right []string, rightW int, divider string, rows int) string {
	if rows < 1 {
		rows = 1
	}
	out := make([]string, rows)
	for i := 0; i < rows; i++ {
		l, r := "", ""
		if i < len(left) {
			l = fitLine(left[i], leftW)
		}
		if i < len(right) {
			r = fitLine(right[i], rightW)
		}
		out[i] = l + " " + divider + " " + r
	}
	return strings.Join(out, "\n")
}

// --- Header Panel ---

func (m model) headerContent(w, h int, th Theme) string {
	if h <= 0 {
		return ""
	}
	logoRows, logoW := buildLogoRows(m.tickCount, th)
	badges := strings.Join(m.badgePills(th), " ")
	meta := m.metaLine(th)
	ver := lipgloss.NewStyle().Foreground(th.Muted).Bold(true).Render(appVersion)
	bottomRow := spreadLine(meta, ver, logoW)
	if badges != "" {
		if ansi.StringWidth(badges)+1+ansi.StringWidth(ver) <= logoW {
			bottomRow = spreadLine(badges, ver, logoW)
		} else {
			bottomRow = badges + " " + ver
		}
	}
	appendMeta := func(lines []string) []string {
		if len(lines) >= h {
			return lines
		}
		if bottomRow != "" {
			return append(lines, bottomRow)
		}
		return lines
	}

	if h >= len(logoRows) && w >= logoW+3+18 {
		brand := append([]string{}, logoRows...)
		brandW := logoW

		// Use the row under the logo for attribution + version, or badges + version
		// when any badge is active so the separator does not shift right.
		tryAppend := func(candidate string) bool {
			if candidate == "" || len(brand) >= h {
				return false
			}
			cw := ansi.StringWidth(candidate)
			nextW := brandW
			if cw > nextW {
				nextW = cw
			}
			if w < nextW+3+18 {
				return false
			}
			brand = append(brand, candidate)
			brandW = nextW
			return true
		}
		if !tryAppend(bottomRow) && badges != "" {
			tryAppend(badges)
		}

		if w >= brandW+3+18 {
			vw := w - brandW - 3
			vitals := m.vitalsColumn(vw, th)
			divider := lipgloss.NewStyle().Foreground(th.Border).Render("│")
			return joinColumns(brand, brandW, vitals, vw, divider, h)
		}
	}

	// Wide but too narrow for the side-by-side vitals column: keep the big
	// wordmark and put the live vitals on one line underneath it instead.
	if h >= len(logoRows) && w >= logoW {
		lines := append([]string{}, logoRows...)
		if m.hasVisibleUpdate() && bottomRow != "" && len(lines) < h {
			if len(lines)+1 < h {
				if vitals := m.vitalsInline(w, th); vitals != "" {
					lines = append(lines, vitals)
				}
			}
			lines = append(lines, bottomRow)
			return strings.Join(lines, "\n")
		}
		if len(lines) < h {
			if vitals := m.vitalsInline(w, th); vitals != "" {
				lines = append(lines, vitals)
			}
		}
		return strings.Join(appendMeta(lines), "\n")
	}

	return m.headerCompact(w, h, th)
}

func buildLogoRows(tick int, th Theme) ([]string, int) {
	pinkHex := lipgloss.Color("#D62857")
	greenHex := lipgloss.Color("#6CC04A")

	iColor := pinkHex
	if tick%2 == 1 {
		iColor = greenHex
	}

	piStyle := lipgloss.NewStyle().Foreground(pinkHex).Bold(true)
	iStyle := lipgloss.NewStyle().Foreground(iColor).Bold(true)
	voltStyle := lipgloss.NewStyle().Foreground(greenHex).Bold(true)

	// Heavy display wordmark (figlet "Chunky"). The art is sliced at the exact
	// letter boundaries so "Pi" stays pink and "VOLT" green while the whole i
	// alternates between the two brand colours on every tick.
	art := []string{
		` ______ __ ___ ___ _______ _____  _______ `,
		`|   __ \__|   |   |       |     ||_     _|`,
		`|    __/  |   |   |   -   |       ||   |  `,
		`|___|  |__|\_____/|_______|_______||___|  `,
	}
	spans := []int{0, 8, 11, 19, 27, 35, 42}
	styles := []lipgloss.Style{piStyle, iStyle, voltStyle, voltStyle, voltStyle, voltStyle}

	rows := make([]string, 0, len(art))
	for _, line := range art {
		var row strings.Builder
		for i, st := range styles {
			row.WriteString(st.Render(line[spans[i]:spans[i+1]]))
		}
		rows = append(rows, row.String())
	}

	width := 0
	for _, r := range rows {
		if ww := ansi.StringWidth(r); ww > width {
			width = ww
		}
	}
	return rows, width
}

func (m model) metaLine(th Theme) string {
	pinkHex := lipgloss.Color("#D62857")
	return lipgloss.NewStyle().Foreground(th.Muted).Render("Made with ") +
		lipgloss.NewStyle().Foreground(pinkHex).Bold(true).Render("♡") +
		lipgloss.NewStyle().Foreground(th.Muted).Render(" by ") +
		lipgloss.NewStyle().Foreground(th.Text).Bold(true).Render("picogeeks.com")
}

func (m model) badgePills(th Theme) []string {
	var badges []string
	if m.snap.IsDemo {
		badges = append(badges, lipgloss.NewStyle().
			Background(th.Yellow).
			Foreground(th.Bg).
			Bold(true).
			Padding(0, 1).
			Render("DEMO"))
	}
	if m.stress.Active() {
		stressStyle := lipgloss.NewStyle().
			Background(th.Red).
			Foreground(th.Bg).
			Bold(true).
			Padding(0, 1)
		if m.tickCount%2 == 1 {
			stressStyle = stressStyle.Background(th.Surface).Foreground(th.Red)
		}
		badges = append(badges, stressStyle.Render("🔥 STRESS TEST"))
	}
	if m.paused {
		badges = append(badges, lipgloss.NewStyle().
			Background(th.Red).
			Foreground(th.Bg).
			Bold(true).
			Padding(0, 1).
			Render("PAUSED"))
	}
	if time.Now().Before(m.themeToastExp) {
		badges = append(badges, lipgloss.NewStyle().
			Background(th.Accent).
			Foreground(th.Bg).
			Bold(true).
			Padding(0, 1).
			Render("🎨 "+th.Name))
	}
	if time.Now().Before(m.govToastExp) {
		if m.govErr != "" {
			badges = append(badges, lipgloss.NewStyle().
				Background(th.Red).
				Foreground(th.Bg).
				Bold(true).
				Padding(0, 1).
				Render("⚠ "+m.govErr))
		} else if m.snap.CPUGovernor != "" {
			badges = append(badges, lipgloss.NewStyle().
				Background(governorColor(m.snap.CPUGovernor, th)).
				Foreground(th.Bg).
				Bold(true).
				Padding(0, 1).
				Render("GOV: "+m.snap.CPUGovernor))
		}
	}
	if m.hasVisibleUpdate() {
		badges = append(badges, lipgloss.NewStyle().
			Background(th.Green).
			Foreground(th.Bg).
			Bold(true).
			Padding(0, 1).
			Render("⬆ "+m.latestVersion))
	}
	return badges
}

func governorColor(gov string, th Theme) lipgloss.Color {
	switch gov {
	case "powersave":
		return th.Cyan
	case "performance":
		return th.Peach
	default:
		return th.Green
	}
}

func formatFreqHz(hz uint64) string {
	if hz == 0 {
		return ""
	}
	if hz >= 1_000_000_000 {
		return fmt.Sprintf("%.2f GHz", float64(hz)/1e9)
	}
	return fmt.Sprintf("%d MHz", (hz+500_000)/1_000_000)
}

func (m model) vitalsColumn(w int, th Theme) []string {
	snap := m.snap
	labelW := 7
	if w < 16 {
		labelW = 6
	}
	valW := w - labelW
	if valW < 1 {
		valW = 1
	}

	lbl := lipgloss.NewStyle().Foreground(th.Muted).Width(labelW)
	val := func(s string, c lipgloss.Color) string {
		return lipgloss.NewStyle().Foreground(c).Bold(true).Render(truncateWidth(s, valW))
	}

	muted := func(s string) string { return lipgloss.NewStyle().Foreground(th.Muted).Render(s) }

	boardLine := val(snap.BoardModel, th.Text)
	if snap.PCIeGen != "" {
		pcieTag := " (PCIe " + snap.PCIeGen + ")"
		if valW < 34 {
			pcieTag = " (" + snap.PCIeGen + ")"
		}
		tagW := ansi.StringWidth(pcieTag)
		if valW > tagW+4 {
			boardLine = lipgloss.NewStyle().Foreground(th.Text).Bold(true).Render(truncateWidth(snap.BoardModel, valW-tagW)) +
				muted(pcieTag)
		}
	}

	cpuText, cpuColor := "N/A", th.Muted
	if snap.CPUTempOK {
		cpuText = fmt.Sprintf("%.1f°C", snap.CPUTemp)
		cpuColor = cpuTempColor(snap.CPUTemp, th)
	}
	pmicText, pmicColor := "N/A", th.Muted
	if snap.PMICTempOK {
		pmicText = fmt.Sprintf("%.1f°C", snap.PMICTemp)
		pmicColor = th.Cyan
	}
	var tempsLine string
	if snap.NVMeTempOK && valW < 34 {
		cpuShort := "N/A"
		if snap.CPUTempOK {
			cpuShort = fmt.Sprintf("%.0f°", snap.CPUTemp)
		}
		pmicShort := "N/A"
		if snap.PMICTempOK {
			pmicShort = fmt.Sprintf("%.0f°", snap.PMICTemp)
		}
		nvmeColor := nvmeTempColor(snap.NVMeTemp, th)
		if valW < 20 {
			tempsLine = truncateWidth(
				muted("C")+lipgloss.NewStyle().Foreground(cpuColor).Bold(true).Render(cpuShort)+
					muted(" P")+lipgloss.NewStyle().Foreground(pmicColor).Bold(true).Render(pmicShort)+
					muted(" N")+lipgloss.NewStyle().Foreground(nvmeColor).Bold(true).Render(fmt.Sprintf("%.0f°", snap.NVMeTemp)),
				valW,
			)
		} else {
			tempsLine = truncateWidth(
				lipgloss.NewStyle().Foreground(cpuColor).Bold(true).Render(cpuShort)+
					muted("/")+
					lipgloss.NewStyle().Foreground(pmicColor).Bold(true).Render(pmicShort)+
					muted(" • NVMe ")+
					lipgloss.NewStyle().Foreground(nvmeColor).Bold(true).Render(fmt.Sprintf("%.0f°C", snap.NVMeTemp)),
				valW,
			)
		}
	} else {
		cpuPrefix := "CPU "
		if valW < 24 || (snap.NVMeTempOK && valW < 38) {
			cpuPrefix = ""
		}
		tempsLine = muted(cpuPrefix) +
			lipgloss.NewStyle().Foreground(cpuColor).Bold(true).Render(cpuText) +
			muted(" • PMIC ") +
			lipgloss.NewStyle().Foreground(pmicColor).Bold(true).Render(pmicText)
		if snap.NVMeTempOK {
			nvmeColor := nvmeTempColor(snap.NVMeTemp, th)
			tempsLine += muted(" • NVMe ") + lipgloss.NewStyle().Foreground(nvmeColor).Bold(true).Render(fmt.Sprintf("%.1f°C", snap.NVMeTemp))
		}
		tempsLine = truncateWidth(tempsLine, valW)
	}

	armText, armColor := "N/A", th.Muted
	if armFreq := formatFreqHz(snap.ARMFreqHz); armFreq != "" {
		armText, armColor = strings.ReplaceAll(armFreq, " ", ""), th.Text
		if valW < 24 {
			armText = strings.TrimSuffix(armText, "Hz")
		}
	}
	v3dText, v3dColor := "N/A", th.Muted
	if v3dFreq := formatFreqHz(snap.V3DFreqHz); v3dFreq != "" {
		v3dText, v3dColor = strings.ReplaceAll(v3dFreq, " ", ""), th.Cyan
		if valW < 24 {
			v3dText = strings.TrimSuffix(v3dText, "Hz")
		}
	}
	armSuffix, v3dSuffix := "", ""
	if valW >= 36 {
		if armText != "N/A" {
			armSuffix = " (ARM)"
		}
		if v3dText != "N/A" {
			v3dSuffix = " (V3D)"
		}
	}
	clocksLine := truncateWidth(
		muted("CPU ")+
			lipgloss.NewStyle().Foreground(armColor).Bold(true).Render(armText)+
			muted(armSuffix+" • GPU ")+
			lipgloss.NewStyle().Foreground(v3dColor).Bold(true).Render(v3dText)+
			muted(v3dSuffix),
		valW,
	)

	lines := []string{
		lbl.Render("BOARD") + boardLine,
		lbl.Render("TEMP") + tempsLine,
		lbl.Render("FREQ") + clocksLine,
		lbl.Render("5V IN") + truncateWidth(renderExt5V("", snap.Ext5V, snap.MaxCurrentMA, th), valW),
		lbl.Render("STATUS") + truncateWidth(renderHealth(snap.ThrottledRaw, th), valW),
	}
	for i := range lines {
		lines[i] = fitLine(lines[i], w)
	}
	return lines
}

func (m model) headerCompact(w, h int, th Theme) string {
	if h <= 0 {
		return ""
	}
	lines := []string{m.brandLine(w, th)}
	if h >= 2 {
		lines = append(lines, m.vitalsInline(w, th))
	}
	if h >= 3 {
		if extra := m.secondaryVitalsLine(w, th); extra != "" {
			lines = append(lines, extra)
		}
	}
	if h >= 4 {
		lines = append(lines, m.metaLine(th))
	}
	return strings.Join(lines, "\n")
}

func (m model) brandLine(w int, th Theme) string {
	pinkHex := lipgloss.Color("#D62857")
	greenHex := lipgloss.Color("#6CC04A")
	iColor := pinkHex
	if m.tickCount%2 == 1 {
		iColor = greenHex
	}
	left := lipgloss.NewStyle().Foreground(pinkHex).Bold(true).Render("P") +
		lipgloss.NewStyle().Foreground(iColor).Bold(true).Render("i") +
		lipgloss.NewStyle().Foreground(greenHex).Bold(true).Render("VOLT") +
		lipgloss.NewStyle().Foreground(th.Muted).Render(" "+appVersion)
	for _, b := range m.badgePills(th) {
		left += " " + b
	}
	right := lipgloss.NewStyle().Foreground(powerColorFor(m.snap.TotalWatts(), th)).Bold(true).
		Render(fmt.Sprintf("%.2f W", m.snap.TotalWatts()))
	return spreadLine(left, right, w)
}

type styledItem struct {
	text      string
	style     lipgloss.Style
	preStyled bool
}

func joinItemsFit(items []styledItem, sep string, w int) string {
	var b strings.Builder
	cur := 0
	sepW := ansi.StringWidth(sep)
	renderItem := func(it styledItem, s string) string {
		if it.preStyled {
			return s
		}
		return it.style.Render(s)
	}
	for idx, it := range items {
		tw := ansi.StringWidth(it.text)
		if tw == 0 {
			continue
		}
		need := tw
		if cur > 0 {
			need += sepW
		}
		if cur+need > w {
			// The final item (the health status) is the most important one:
			// keep it by truncating instead of dropping it from the line.
			if idx != len(items)-1 {
				continue
			}
			room := w - cur
			if cur > 0 {
				room -= sepW
			}
			if room < 1 {
				continue
			}
			if cur > 0 {
				b.WriteString(sep)
			}
			b.WriteString(renderItem(it, truncateWidth(it.text, room)))
			return b.String()
		}
		if cur > 0 {
			b.WriteString(sep)
		}
		b.WriteString(renderItem(it, it.text))
		cur += need
	}
	return b.String()
}

func cpuTempColor(temp float64, th Theme) lipgloss.Color {
	if temp >= 75 {
		return th.Red
	}
	if temp >= 60 {
		return th.Yellow
	}
	return th.Green
}

func nvmeTempColor(temp float64, th Theme) lipgloss.Color {
	if temp >= 70 {
		return th.Red
	}
	if temp >= 55 {
		return th.Yellow
	}
	return th.Green
}

func ext5VColor(volts float64, th Theme) lipgloss.Color {
	if volts < 4.80 {
		return th.Red
	}
	if volts < 4.95 {
		return th.Yellow
	}
	return th.Green
}

func formatUSBPDLabel(maxCurrentMA int) string {
	if maxCurrentMA <= 0 {
		return ""
	}
	amps := fmt.Sprintf("%dA", maxCurrentMA/1000)
	if maxCurrentMA%1000 != 0 {
		amps = fmt.Sprintf("%.1fA", float64(maxCurrentMA)/1000)
	}
	if maxCurrentMA >= 5000 {
		return amps + " PD"
	}
	return "⚠ " + amps + " Cap"
}

func renderExt5V(prefix string, ext5V float64, maxCurrentMA int, th Theme) string {
	extColor := ext5VColor(ext5V, th)
	out := lipgloss.NewStyle().Foreground(extColor).Bold(true).Render(fmt.Sprintf("%s%.2fV", prefix, ext5V))
	if pd := formatUSBPDLabel(maxCurrentMA); pd != "" {
		pdColor := th.Muted
		if maxCurrentMA < 5000 {
			pdColor = th.Yellow
		}
		out += lipgloss.NewStyle().Foreground(pdColor).Render(" (" + pd + ")")
	}
	return out
}

func powerColorFor(watts float64, th Theme) lipgloss.Color {
	switch {
	case watts >= 9.0:
		return th.Red
	case watts >= 5.5:
		return th.Yellow
	default:
		return th.Green
	}
}

func (m model) vitalsInline(w int, th Theme) string {
	snap := m.snap
	cpuText, cpuColor := "CPU N/A", th.Muted
	if snap.CPUTempOK {
		cpuText = fmt.Sprintf("CPU %.1f°C", snap.CPUTemp)
		cpuColor = cpuTempColor(snap.CPUTemp, th)
	}
	pmicText, pmicColor := "PMIC N/A", th.Muted
	if snap.PMICTempOK {
		pmicText = fmt.Sprintf("PMIC %.1f°C", snap.PMICTemp)
		pmicColor = th.Cyan
	}
	style := func(c lipgloss.Color) lipgloss.Style {
		return lipgloss.NewStyle().Foreground(c).Bold(true)
	}
	if armFreq := formatFreqHz(snap.ARMFreqHz); armFreq != "" {
		cpuText += " (" + strings.ReplaceAll(armFreq, " ", "") + ")"
	}
	items := []styledItem{
		{text: cpuText, style: style(cpuColor)},
	}
	if v3dFreq := formatFreqHz(snap.V3DFreqHz); v3dFreq != "" {
		items = append(items, styledItem{text: "GPU " + strings.ReplaceAll(v3dFreq, " ", ""), style: style(th.Cyan)})
	}
	items = append(items,
		styledItem{text: renderExt5V("5V ", snap.Ext5V, snap.MaxCurrentMA, th), preStyled: true},
		styledItem{text: pmicText, style: style(pmicColor)},
	)
	if snap.NVMeTempOK {
		nvmeStr := fmt.Sprintf("NVMe %.1f°C", snap.NVMeTemp)
		if snap.PCIeGen != "" {
			nvmeStr += " (" + snap.PCIeGen + ")"
		}
		items = append(items, styledItem{text: nvmeStr, style: style(nvmeTempColor(snap.NVMeTemp, th))})
	}
	items = append(items, styledItem{text: renderHealth(snap.ThrottledRaw, th), preStyled: true})
	return joinItemsFit(items, "  ", w)
}

func (m model) secondaryVitalsLine(w int, th Theme) string {
	label := lipgloss.NewStyle().Foreground(th.Muted).Render("BOARD ")
	room := w - ansi.StringWidth(label)
	if room < 1 {
		return ""
	}
	name := lipgloss.NewStyle().Foreground(th.Text).Bold(true).Render(truncateWidth(m.snap.BoardModel, room))
	return label + name
}

// wrapStyled greedily wraps pre-styled items into at most maxLines lines. When
// items are left over, a "+N" counter is appended to the last line.
func wrapStyled(items []string, sep string, sepW, w, maxLines int) []string {
	if maxLines < 1 || w < 1 {
		return nil
	}
	lines, consumed := wrapOnce(items, sep, sepW, w, maxLines)
	if consumed >= len(items) || len(lines) == 0 {
		return lines
	}

	li := len(lines) - 1
	note := fmt.Sprintf("  +%d", len(items)-consumed)
	noteW := ansi.StringWidth(note)
	if noteW >= w {
		return lines
	}

	last := lines[li]
	if ansi.StringWidth(last)+noteW <= w {
		lines[li] = last + note
		return lines
	}

	if idx := strings.LastIndex(last, sep); idx > 0 {
		base := strings.TrimRight(last[:idx], " ")
		if base != "" {
			lines[li] = truncateWidth(base, w-noteW) + fmt.Sprintf("  +%d", len(items)-consumed+1)
			return lines
		}
	}

	lines[li] = truncateWidth(last, w-noteW) + note
	return lines
}

func wrapOnce(items []string, sep string, sepW, w, maxLines int) ([]string, int) {
	var lines []string
	cur := ""
	curW := 0
	consumed := 0
	for _, it := range items {
		iw := ansi.StringWidth(it)
		if iw > w {
			it = truncateWidth(it, w)
			iw = ansi.StringWidth(it)
		}
		need := iw
		if curW > 0 {
			need += sepW
		}
		if curW+need > w {
			lines = append(lines, cur)
			cur, curW = "", 0
			if len(lines) >= maxLines {
				break
			}
		}
		if curW > 0 {
			cur += sep
			curW += sepW
		}
		cur += it
		curW += iw
		consumed++
	}
	if len(lines) < maxLines && curW > 0 {
		lines = append(lines, cur)
	}
	return lines, consumed
}

func (m model) sortedRails() []RailReading {
	rails := make([]RailReading, len(m.snap.Rails))
	copy(rails, m.snap.Rails)
	sort.Slice(rails, func(i, j int) bool {
		if m.sortByWatts {
			return rails[i].Watts() > rails[j].Watts()
		}
		return rails[i].Label < rails[j].Label
	})
	return rails
}

// --- Fan Panel ---

func (m model) fanContent(w, h int, th Theme) string {
	if h <= 0 {
		return ""
	}
	snap := m.snap

	if !snap.HasFanPWM {
		pill := lipgloss.NewStyle().Background(th.Yellow).Foreground(th.Bg).Bold(true).Padding(0, 1).Render("NO FAN")
		msg := lipgloss.NewStyle().Foreground(th.Yellow).Bold(true).Render("No PWM Fan detected")
		lines := make([]string, 0, h)
		if h >= 3 {
			lines = append(lines, lipgloss.NewStyle().Foreground(th.Cyan).Bold(true).Render("❄️  FAN CONTROL ")+
				lipgloss.NewStyle().Foreground(th.Muted).Render("(PWM)"))
		}
		if h >= 4 {
			lines = append(lines, "")
		}
		lines = append(lines, pill+"  "+msg)
		curveRoom := h - len(lines)
		curve := m.curveLines(w, curveRoom, th)
		if len(curve) > 0 {
			if curveRoom > len(curve) {
				lines = append(lines, "")
			}
			lines = append(lines, curve...)
		}
		return strings.Join(lines, "\n")
	}

	modePill := lipgloss.NewStyle().Background(th.Green).Foreground(th.Bg).Bold(true).Padding(0, 1).Render("AUTO")
	if snap.FanMode == "MANUAL" {
		modePill = lipgloss.NewStyle().Background(th.Peach).Foreground(th.Bg).Bold(true).Padding(0, 1).Render("MANUAL")
	}

	muted := func(s string) string { return lipgloss.NewStyle().Foreground(th.Muted).Render(s) }
	green := func(s string) string { return lipgloss.NewStyle().Foreground(th.Green).Bold(true).Render(s) }
	cyan := func(s string) string { return lipgloss.NewStyle().Foreground(th.Cyan).Bold(true).Render(s) }

	modeLabel := "MODE "
	if h < 3 {
		modeLabel = "FAN MODE "
	}

	prefix := muted(modeLabel) + modePill + "  " + muted("SPEED ") +
		green(fmt.Sprintf("%d RPM", snap.FanRPM)) + "  " + muted("DUTY ")
	suffix := cyan(fmt.Sprintf(" %d%%", snap.FanPWMPct))

	var row1 string
	if barW := w - ansi.StringWidth(prefix) - ansi.StringWidth(suffix); barW >= 3 {
		row1 = prefix + renderThinBar(barW, float64(snap.FanPWMPct)/100.0, th.Cyan, th.Border) + suffix
	} else {
		left := muted(modeLabel) + modePill + " " + green(fmt.Sprintf("%d RPM", snap.FanRPM))
		right := cyan(fmt.Sprintf("%d%%", snap.FanPWMPct))
		compactBarW := w - ansi.StringWidth(left) - ansi.StringWidth(right) - 2
		if compactBarW >= 3 {
			row1 = left + " " + renderThinBar(compactBarW, float64(snap.FanPWMPct)/100.0, th.Cyan, th.Border) + " " + right
		} else {
			left = muted(modeLabel) + modePill + " · " + green(fmt.Sprintf("%d RPM", snap.FanRPM))
			row1 = spreadLine(left, right, w)
		}
	}

	lines := make([]string, 0, h)
	if h >= 3 {
		lines = append(lines, lipgloss.NewStyle().Foreground(th.Cyan).Bold(true).Render("❄️  FAN CONTROL ")+
			lipgloss.NewStyle().Foreground(th.Muted).Render("(PWM)"))
	}
	if h >= 4 {
		lines = append(lines, "")
	}
	lines = append(lines, row1)
	curveRoom := h - len(lines)
	curve := m.curveLines(w, curveRoom, th)
	if len(curve) > 0 {
		if curveRoom > len(curve) {
			lines = append(lines, "")
		}
		lines = append(lines, curve...)
	}
	if m.fanErr != "" && len(lines) < h {
		lines = append(lines, lipgloss.NewStyle().Foreground(th.Red).Bold(true).
			Render("⚠ "+truncateWidth(m.fanErr, w-2)))
	}
	return strings.Join(lines, "\n")
}

func activeCurveStep(snap Snapshot) int {
	if snap.FanMode != "AUTO" {
		return -1
	}
	steps := snap.CurveSteps
	if snap.HasFanPWM || snap.IsDemo {
		bestIdx := -1
		bestDiff := 6 // match within ±5% (e.g. 29% -> 30%, 98% -> 100%)
		for i, st := range steps {
			diff := snap.FanPWMPct - st.DutyPct
			if diff < 0 {
				diff = -diff
			}
			if diff < bestDiff {
				bestDiff = diff
				bestIdx = i
			}
		}
		if bestIdx >= 0 {
			return bestIdx
		}
	}
	if snap.CPUTempOK {
		activeIdx := 0
		for i, st := range steps {
			if snap.CPUTemp >= st.MinTemp {
				activeIdx = i
			}
		}
		return activeIdx
	}
	return -1
}

func (m model) curveLines(w, maxLines int, th Theme) []string {
	if maxLines <= 0 || len(m.snap.CurveSteps) == 0 {
		return nil
	}
	steps := m.snap.CurveSteps
	activeIdx := activeCurveStep(m.snap)
	isAuto := m.snap.FanMode == "AUTO"

	build := func(compact bool) []string {
		cells := make([]string, 0, len(steps))
		for i, st := range steps {
			label := st.Label
			txt := fmt.Sprintf(" %s:%d%% ", label, st.DutyPct)
			if compact {
				label = strings.ReplaceAll(label, "°C", "")
				txt = fmt.Sprintf("%s:%d%%", label, st.DutyPct)
			}
			stl := lipgloss.NewStyle().Background(th.Surface).Foreground(th.Muted)
			if isAuto && i == activeIdx {
				stl = lipgloss.NewStyle().Background(th.Cyan).Foreground(th.Bg).Bold(true)
			}
			cells = append(cells, stl.Render(txt))
		}
		return cells
	}

	full := lipgloss.NewStyle().Foreground(th.Muted).Render("CURVE: ") + strings.Join(build(false), " ")
	if ansi.StringWidth(full) <= w {
		return []string{full}
	}

	compactCells := build(true)
	compact := lipgloss.NewStyle().Foreground(th.Muted).Render("CURVE ") + strings.Join(compactCells, " ")
	if ansi.StringWidth(compact) <= w {
		return []string{compact}
	}

	return wrapStyled(compactCells, " ", 1, w, maxLines)
}

// --- Power Panel ---

func (m model) powerContent(w, h int, th Theme) string {
	if h <= 0 {
		return ""
	}
	snap := m.snap
	watts := snap.TotalWatts()
	powerColor := powerColorFor(watts, th)

	muted := func(s string) string { return lipgloss.NewStyle().Foreground(th.Muted).Render(s) }
	wattsText := lipgloss.NewStyle().Foreground(powerColor).Bold(true).Render(fmt.Sprintf("%.2f W", watts))

	if w < ansi.StringWidth(muted("LIVE DRAW: "))+7 {
		wattsText = lipgloss.NewStyle().Foreground(powerColor).Bold(true).Render(fmt.Sprintf("%.2f W", watts))
	}
	live := lipgloss.NewStyle().Background(th.Surface).Padding(0, 1).
		Render(muted("LIVE DRAW: ") + wattsText)

	title := lipgloss.NewStyle().Foreground(th.Accent).Bold(true).Render("📈 POWER CONSUMPTION")
	if ansi.StringWidth(title)+ansi.StringWidth(live)+1 > w {
		title = lipgloss.NewStyle().Foreground(th.Accent).Bold(true).Render("POWER")
	}
	header := spreadLine(title, live, w)
	if h == 1 {
		return header
	}

	peak60, avg60, energy60, hist := m.calc60sStats()
	sessAvg := watts
	if m.sessionSamples > 0 {
		sessAvg = m.sessionSumW / float64(m.sessionSamples)
	}
	elapsed := formatDuration(time.Since(m.sessionStart))

	lines := []string{header}
	if h >= 3 {
		lines = append(lines, "")
	}
	rem := h - len(lines)
	tableH := 0
	switch {
	case w >= 47 && rem >= 10:
		tableH = 9
	case w >= 43 && rem >= 8:
		tableH = 7
	case rem >= 5:
		tableH = 4
	case rem >= 2:
		tableH = 2
	case rem >= 1:
		tableH = 1
	}
	if tableH > rem {
		tableH = rem
	}
	sparkH := rem - tableH

	if sparkH > 0 {
		trendHist := m.trendHistory
		if len(trendHist) == 0 {
			trendHist = hist
		}
		lines = append(lines, strings.Split(renderMultiRowSparkline(trendHist, w, sparkH, th), "\n")...)
	}
	lines = append(lines, renderMetricsTable(w, elapsed, peak60, m.sessionPeakW, avg60, sessAvg, energy60*1000.0, m.sessionEnergyW*1000.0, tableH, th)...)
	return strings.Join(lines, "\n")
}

// --- Metrics Table ---

func renderMetricsTable(availW int, elapsed string, peak60, peakSess, avg60, avgSess, mwh60, mwhSess float64, lines int, th Theme) []string {
	if lines <= 0 {
		return nil
	}
	if availW < 8 {
		availW = 8
	}

	bdr := lipgloss.NewStyle().Foreground(th.Border)
	cell := func(s string, width int, align lipgloss.Position, st lipgloss.Style) string {
		if width < 3 {
			width = 3
		}
		return st.Width(width).Align(align).Render(" " + truncateWidth(s, width-2) + " ")
	}
	right := func(s string) string { return truncateWidth(s, availW) }

	boxed := func(full bool) []string {
		c1 := 13
		if availW-4 < 30 {
			c1 = 10
		}
		rest := availW - 4 - c1
		if rest < 12 {
			rest = 12
		}
		c2 := rest / 2
		c3 := rest - c2

		top := bdr.Render("┌" + strings.Repeat("─", c1) + "┬" + strings.Repeat("─", c2) + "┬" + strings.Repeat("─", c3) + "┐")
		mid := bdr.Render("├" + strings.Repeat("─", c1) + "┼" + strings.Repeat("─", c2) + "┼" + strings.Repeat("─", c3) + "┤")
		bot := bdr.Render("└" + strings.Repeat("─", c1) + "┴" + strings.Repeat("─", c2) + "┴" + strings.Repeat("─", c3) + "┘")
		v := bdr.Render("│")

		hdr := v +
			cell("METRIC", c1, lipgloss.Left, lipgloss.NewStyle().Foreground(th.Muted).Bold(true)) + v +
			cell("LAST 60s", c2, lipgloss.Right, lipgloss.NewStyle().Foreground(th.Cyan).Bold(true)) + v +
			cell("SESSION "+elapsed, c3, lipgloss.Right, lipgloss.NewStyle().Foreground(th.Accent).Bold(true)) + v

		rowPeak := v +
			cell("Peak Draw", c1, lipgloss.Left, lipgloss.NewStyle().Foreground(th.Text)) + v +
			cell(fmt.Sprintf("%.2f W", peak60), c2, lipgloss.Right, lipgloss.NewStyle().Foreground(th.Red).Bold(true)) + v +
			cell(fmt.Sprintf("%.2f W", peakSess), c3, lipgloss.Right, lipgloss.NewStyle().Foreground(th.Red).Bold(true)) + v

		rowAvg := v +
			cell("Avg Draw", c1, lipgloss.Left, lipgloss.NewStyle().Foreground(th.Text)) + v +
			cell(fmt.Sprintf("%.2f W", avg60), c2, lipgloss.Right, lipgloss.NewStyle().Foreground(th.Text).Bold(true)) + v +
			cell(fmt.Sprintf("%.2f W", avgSess), c3, lipgloss.Right, lipgloss.NewStyle().Foreground(th.Text).Bold(true)) + v

		rowEnergy := v +
			cell("Energy", c1, lipgloss.Left, lipgloss.NewStyle().Foreground(th.Text)) + v +
			cell(fmt.Sprintf("%.2f mWh", mwh60), c2, lipgloss.Right, lipgloss.NewStyle().Foreground(th.Yellow).Bold(true)) + v +
			cell(fmt.Sprintf("%.1f mWh", mwhSess), c3, lipgloss.Right, lipgloss.NewStyle().Foreground(th.Yellow).Bold(true)) + v

		if full {
			return []string{top, hdr, mid, rowPeak, mid, rowAvg, mid, rowEnergy, bot}
		}
		return []string{top, hdr, mid, rowPeak, rowAvg, rowEnergy, bot}
	}

	if lines >= 9 && availW >= 47 {
		return boxed(true)
	}
	if lines >= 7 && availW >= 43 {
		return boxed(false)
	}

	if lines >= 4 {
		c1 := 12
		rest := availW - c1
		if rest < 10 {
			rest = 10
		}
		c2 := rest / 2
		c3 := rest - c2
		hdr := cell("METRIC", c1, lipgloss.Left, lipgloss.NewStyle().Foreground(th.Muted).Bold(true)) +
			cell("LAST 60s", c2, lipgloss.Right, lipgloss.NewStyle().Foreground(th.Cyan).Bold(true)) +
			cell("SESSION", c3, lipgloss.Right, lipgloss.NewStyle().Foreground(th.Accent).Bold(true))
		rowPeak := cell("Peak", c1, lipgloss.Left, lipgloss.NewStyle().Foreground(th.Text)) +
			cell(fmt.Sprintf("%.2f W", peak60), c2, lipgloss.Right, lipgloss.NewStyle().Foreground(th.Red).Bold(true)) +
			cell(fmt.Sprintf("%.2f W", peakSess), c3, lipgloss.Right, lipgloss.NewStyle().Foreground(th.Red).Bold(true))
		rowAvg := cell("Avg", c1, lipgloss.Left, lipgloss.NewStyle().Foreground(th.Text)) +
			cell(fmt.Sprintf("%.2f W", avg60), c2, lipgloss.Right, lipgloss.NewStyle().Foreground(th.Text).Bold(true)) +
			cell(fmt.Sprintf("%.2f W", avgSess), c3, lipgloss.Right, lipgloss.NewStyle().Foreground(th.Text).Bold(true))
		rowEnergy := cell("Energy", c1, lipgloss.Left, lipgloss.NewStyle().Foreground(th.Text)) +
			cell(fmt.Sprintf("%.1f mWh", mwh60), c2, lipgloss.Right, lipgloss.NewStyle().Foreground(th.Yellow).Bold(true)) +
			cell(fmt.Sprintf("%.1f mWh", mwhSess), c3, lipgloss.Right, lipgloss.NewStyle().Foreground(th.Yellow).Bold(true))
		return []string{hdr, rowPeak, rowAvg, rowEnergy}
	}

	if lines >= 2 {
		return []string{
			right(fmt.Sprintf("Peak %.2f / %.2f W · Avg %.2f / %.2f W", peak60, peakSess, avg60, avgSess)),
			right(fmt.Sprintf("Energy %.1f / %.1f mWh · %s", mwh60, mwhSess, elapsed)),
		}
	}

	return []string{right(fmt.Sprintf("P %.2fW · A %.2fW · E %.1f mWh", peak60, avg60, mwh60))}
}

// --- PMIC Power Rails ---

func (m model) renderRailsContent(w, h int, th Theme) string {
	if h <= 0 || w <= 0 {
		return ""
	}
	rails := m.sortedRails()
	total := m.snap.TotalWatts()
	railColors := []lipgloss.Color{th.Cyan, th.Green, th.Yellow, th.Accent, th.Peach, th.Primary}
	title := lipgloss.NewStyle().Foreground(th.Primary).Bold(true).Render("⚡ PMIC POWER RAILS")

	railInlineVal := func(r RailReading) string {
		if m.showRailVA {
			return fmt.Sprintf(" %.2fV/%.2fA", r.Volts, r.Amps)
		}
		return fmt.Sprintf(" %.2fW", r.Watts())
	}

	if h == 1 {
		items := make([]string, 0, len(rails))
		for i, r := range rails {
			c := railColors[i%len(railColors)]
			items = append(items, lipgloss.NewStyle().Foreground(c).Bold(true).Render(r.Label)+
				lipgloss.NewStyle().Foreground(th.Text).Render(railInlineVal(r)))
		}
		lines := wrapStyled(items, "  ", 2, w, 1)
		if len(lines) == 0 {
			return ""
		}
		return fitLine(lines[0], w)
	}

	// Match the fan and power panels: keep one breathing row between the title
	// and the content whenever the panel is tall enough for it.
	pad := h >= 3
	rowsAvail := h - 1
	if pad {
		rowsAvail--
	}
	note := func(hidden int) string {
		if hidden <= 0 {
			return ""
		}
		return lipgloss.NewStyle().Foreground(th.Muted).Render(fmt.Sprintf(" +%d", hidden))
	}
	shareOf := func(r RailReading) float64 {
		if total <= 0 {
			return 0
		}
		return r.Watts() / total
	}

	if rowsAvail == 1 && w < 45 && !pad {
		icon := lipgloss.NewStyle().Foreground(th.Primary).Bold(true).Render("⚡ ")
		items := make([]string, 0, len(rails))
		for i, r := range rails {
			c := railColors[i%len(railColors)]
			items = append(items, lipgloss.NewStyle().Foreground(c).Bold(true).Render(r.Label)+
				lipgloss.NewStyle().Foreground(th.Text).Render(railInlineVal(r)))
		}
		line := wrapStyled(items, "  ", 2, w-ansi.StringWidth(icon), 1)
		if len(line) == 0 {
			return ""
		}
		return icon + line[0]
	}

	if w >= 45 && rowsAvail < 8 {
		colW := (w - 3) / 2
		visible := len(rails)
		if visible > rowsAvail*2 {
			visible = rowsAvail * 2
		}
		half := (visible + 1) / 2
		sep := lipgloss.NewStyle().Foreground(th.Border).Render(" │ ")

		cell := func(idx int) string {
			if idx >= visible {
				return strings.Repeat(" ", colW)
			}
			r := rails[idx]
			c := railColors[idx%len(railColors)]
			valW := 6
			valStr := fmt.Sprintf("%.2fW", r.Watts())
			barThreshold := 30
			barExtra := 15
			if m.showRailVA {
				valW = 12
				valStr = fmt.Sprintf("%.2fV %.2fA", r.Volts, r.Amps)
				barThreshold = 36
				barExtra = 21
			}
			barW := 0
			if colW >= barThreshold {
				barW = colW - barExtra
				if barW > 8 {
					barW = 8
				}
				if barW < 3 {
					barW = 0
				}
			}
			labelW := colW - valW
			if barW > 0 {
				labelW = colW - valW - 1 - barW
			}
			if labelW < 3 {
				labelW = 3
			}
			lbl := lipgloss.NewStyle().Foreground(c).Bold(true).Render(r.Label) +
				lipgloss.NewStyle().Foreground(th.Muted).Render(" "+r.Name)
			lbl = fitLine(truncateWidth(lbl, labelW), labelW)
			val := lipgloss.NewStyle().Foreground(th.Text).Bold(true).Width(valW).Align(lipgloss.Right).
				Render(valStr)
			if barW > 0 {
				return lbl + val + " " + renderThinBar(barW, shareOf(r), c, th.Border)
			}
			return lbl + val
		}

		var grid []string
		for row := 0; row < half; row++ {
			grid = append(grid, cell(row)+sep+cell(row+half))
		}
		body := title + note(len(rails)-visible)
		if pad {
			body += "\n"
		}
		return body + "\n" + strings.Join(grid, "\n")
	}

	full := w >= 44
	showBoth := full && w >= 60
	labelW := 23
	if !full {
		reserved := 10
		if m.showRailVA {
			reserved = 14
		}
		labelW = w - reserved
		if labelW > 23 {
			labelW = 23
		}
		if labelW < 4 {
			labelW = 4
		}
	}

	showShare := full
	showBar := full || w >= 26
	var barW int
	if showBoth {
		barW = w - labelW - 30
	} else if full {
		barW = w - labelW - 16
	} else if showBar {
		if m.showRailVA {
			barW = w - labelW - 15
		} else {
			barW = w - labelW - 9
		}
	}
	if showBar && barW < 2 {
		showBar = false
	}

	headerRows := 0
	if full && rowsAvail >= len(rails)+2 {
		headerRows = 1
	}
	capacity := rowsAvail - headerRows
	if capacity < 1 {
		capacity = 1
	}
	visible := len(rails)
	if visible > capacity {
		visible = capacity
	}
	spaced := visible == len(rails) && rowsAvail-headerRows >= visible*2-1 && visible > 1

	var rows []string
	if headerRows > 0 {
		var hdr string
		switch {
		case showBoth:
			hdr = fmt.Sprintf("%-*s %6s %6s %6s %6s  %s", labelW, "SUBSYSTEM (RAIL)", "WATTS", "SHARE", "VOLTS", "AMPS", "LOAD")
		case m.showRailVA:
			hdr = fmt.Sprintf("%-*s %6s %6s  %s", labelW, "SUBSYSTEM (RAIL)", "VOLTS", "AMPS", "LOAD")
		default:
			hdr = fmt.Sprintf("%-*s %6s %6s  %s", labelW, "SUBSYSTEM (RAIL)", "WATTS", "SHARE", "LOAD")
		}
		rows = append(rows, lipgloss.NewStyle().Foreground(th.Muted).Bold(true).
			Render(truncateWidth(hdr, w)))
	}
	for i := 0; i < visible; i++ {
		r := rails[i]
		c := railColors[i%len(railColors)]
		label := lipgloss.NewStyle().Foreground(c).Bold(true).Render(r.Label) +
			lipgloss.NewStyle().Foreground(th.Muted).Render(" "+r.Name)
		label = fitLine(truncateWidth(label, labelW), labelW)

		var row string
		switch {
		case showBoth:
			row = label + " " +
				lipgloss.NewStyle().Foreground(th.Text).Bold(true).Width(6).Align(lipgloss.Right).Render(fmt.Sprintf("%.2fW", r.Watts())) + " " +
				lipgloss.NewStyle().Foreground(th.Muted).Width(6).Align(lipgloss.Right).Render(fmt.Sprintf("%.1f%%", shareOf(r)*100)) + " " +
				lipgloss.NewStyle().Foreground(th.Cyan).Width(6).Align(lipgloss.Right).Render(fmt.Sprintf("%.2fV", r.Volts)) + " " +
				lipgloss.NewStyle().Foreground(th.Yellow).Width(6).Align(lipgloss.Right).Render(fmt.Sprintf("%.2fA", r.Amps))
		case m.showRailVA:
			if full {
				row = label + " " +
					lipgloss.NewStyle().Foreground(th.Cyan).Bold(true).Width(6).Align(lipgloss.Right).Render(fmt.Sprintf("%.2fV", r.Volts)) + " " +
					lipgloss.NewStyle().Foreground(th.Yellow).Bold(true).Width(6).Align(lipgloss.Right).Render(fmt.Sprintf("%.2fA", r.Amps))
			} else {
				row = label + " " +
					lipgloss.NewStyle().Foreground(th.Text).Bold(true).Width(12).Align(lipgloss.Right).Render(fmt.Sprintf("%.2fV %.2fA", r.Volts, r.Amps))
			}
		default:
			row = label + " " + lipgloss.NewStyle().Foreground(th.Text).Bold(true).
				Width(6).Align(lipgloss.Right).Render(fmt.Sprintf("%.2fW", r.Watts()))
			if showShare {
				row += " " + lipgloss.NewStyle().Foreground(th.Muted).Width(6).Align(lipgloss.Right).
					Render(fmt.Sprintf("%.1f%%", shareOf(r)*100))
			}
		}
		if showBar {
			row += "  " + renderThinBar(barW, shareOf(r), c, th.Border)
		}
		rows = append(rows, row)
	}

	if spaced && len(rows) > headerRows {
		railRows := rows[headerRows:]
		free := rowsAvail - headerRows - len(railRows)
		gaps := len(railRows) - 1
		if free > 0 && gaps > 0 {
			baseGap := free / gaps
			rem := free % gaps
			spacedRows := make([]string, 0, rowsAvail)
			spacedRows = append(spacedRows, rows[:headerRows]...)
			for i, row := range railRows {
				if i > 0 {
					gap := baseGap
					if i-1 < rem {
						gap++
					}
					for j := 0; j < gap; j++ {
						spacedRows = append(spacedRows, "")
					}
				}
				spacedRows = append(spacedRows, row)
			}
			rows = spacedRows
		}
	}

	body := title + note(len(rails)-visible)
	if pad {
		body += "\n"
	}
	if len(rows) > 0 {
		body += "\n" + strings.Join(rows, "\n")
	}
	return body
}

// --- Footer ---

func renderFooter(w int, sortByWatts, showRailVA bool, governor, defaultGov string, th Theme) string {
	return renderFooterWithUpdate(w, sortByWatts, showRailVA, false, governor, defaultGov, th)
}

func renderFooterWithUpdate(w int, sortByWatts, showRailVA, hasUpdate bool, governor, defaultGov string, th Theme) string {
	if w <= 0 {
		return ""
	}
	sortLabel := "Name"
	if sortByWatts {
		sortLabel = "Watts"
	}
	railLabel := "V/A"
	if showRailVA {
		railLabel = "Watts"
	}
	govLabel := "Gov"
	if governor != "" {
		govLabel = "Gov: " + governor
		if defaultGov != "" && governor == defaultGov {
			govLabel += " (default)"
		}
	}
	pill := func(k, desc string, c lipgloss.Color) string {
		return lipgloss.NewStyle().Foreground(c).Bold(true).Render("["+k+"]") +
			lipgloss.NewStyle().Foreground(th.Text).Render(" "+desc+"  ")
	}

	govColor := governorColor(governor, th)

	full := pill("Q", "Quit", th.Red) +
		pill("M", "Fan Mode", th.Green) +
		pill("+/-", "PWM", th.Peach) +
		pill("B", "Stress Test", th.Peach) +
		pill("G", govLabel, govColor) +
		pill("T", "Theme", th.Accent) +
		pill("S", "Sort: "+sortLabel, th.Primary) +
		pill("V", "Rails: "+railLabel, th.Cyan) +
		pill("R", "Reset", th.Cyan) +
		pill("P", "Pause", th.Yellow)
	if hasUpdate {
		full += pill("U", "Update", th.Green)
	}
	if ansi.StringWidth(full) <= w {
		return full
	}

	compact := pill("Q", "quit", th.Red) +
		pill("M", "Fan Mode", th.Green) +
		pill("+/-", "pwm", th.Peach) +
		pill("B", "Stress Test", th.Peach) +
		pill("G", "gov", govColor) +
		pill("T", "theme", th.Accent) +
		pill("S", "sort", th.Primary) +
		pill("V", "V/A", th.Cyan) +
		pill("R", "reset", th.Cyan) +
		pill("P", "pause", th.Yellow)
	if hasUpdate {
		compact += pill("U", "update", th.Green)
	}
	if ansi.StringWidth(compact) <= w {
		return compact
	}

	tiny := pill("Q", "quit", th.Red) +
		pill("M", "Fan Mode", th.Green) +
		pill("B", "Stress Test", th.Peach) +
		pill("G", "gov", govColor) +
		pill("V", "V/A", th.Cyan) +
		pill("T", "theme", th.Accent) +
		pill("P", "pause", th.Yellow)
	if hasUpdate {
		tiny += pill("U", "update", th.Green)
	}
	if ansi.StringWidth(tiny) <= w {
		return tiny
	}

	if hasUpdate {
		tightPill := func(k, desc string, c lipgloss.Color) string {
			return lipgloss.NewStyle().Foreground(c).Bold(true).Render("["+k+"]") +
				lipgloss.NewStyle().Foreground(th.Text).Render(" "+desc)
		}
		micro := tightPill("Q", "quit", th.Red) + " " +
			tightPill("M", "fan", th.Green) + " " +
			tightPill("B", "stress", th.Peach) + " " +
			tightPill("G", "gov", govColor) + " " +
			tightPill("V", "V/A", th.Cyan) + " " +
			tightPill("T", "theme", th.Accent) + " " +
			tightPill("P", "pause", th.Yellow) + " " +
			tightPill("U", "update", th.Green)
		if ansi.StringWidth(micro) <= w {
			return micro
		}
	}

	plainStr := "Q quit  M Fan Mode  B Stress Test  G gov  T theme  P pause"
	if hasUpdate {
		plainStr = "[U] update  " + plainStr
	}
	plain := lipgloss.NewStyle().Foreground(th.Muted).Render(plainStr)
	if ansi.StringWidth(plain) <= w {
		return plain
	}
	return truncateWidth(plain, w)
}

func formatDuration(d time.Duration) string {
	d = d.Round(time.Second)
	h := d / time.Hour
	d -= h * time.Hour
	m := d / time.Minute
	d -= m * time.Minute
	s := d / time.Second
	if h > 0 {
		return fmt.Sprintf("%dh%02dm%02ds", h, m, s)
	}
	return fmt.Sprintf("%02dm%02ds", m, s)
}

func renderThinBar(width int, ratio float64, fillColor, emptyColor lipgloss.Color) string {
	ratio = math.Max(0, math.Min(1, ratio))
	filled := int(math.Round(float64(width) * ratio))
	empty := width - filled
	return lipgloss.NewStyle().Foreground(fillColor).Bold(true).Render(strings.Repeat("━", filled)) +
		lipgloss.NewStyle().Foreground(emptyColor).Render(strings.Repeat("─", empty))
}

func renderMultiRowSparkline(history []float64, width, height int, th Theme) string {
	if width <= 0 || height <= 0 {
		return ""
	}
	muted := func(s string) string { return lipgloss.NewStyle().Foreground(th.Muted).Render(s) }

	showAxis := width >= 22 && height >= 2
	axisW := 0
	if showAxis {
		axisW = 7 // e.g. "12.3W ┤"
	}
	plotW := width - axisW
	if plotW < 1 {
		plotW = width
		showAxis = false
	}

	if len(history) == 0 {
		rows := make([]string, height)
		for r := 0; r < height; r++ {
			prefix := ""
			if showAxis {
				if r == height-1 {
					prefix = muted(" 0.0W ┤")
				} else {
					prefix = muted("      │")
				}
			}
			if r == height-1 {
				rows[r] = prefix + muted(strings.Repeat("─", plotW))
			} else {
				rows[r] = prefix + strings.Repeat(" ", plotW)
			}
		}
		return strings.Join(rows, "\n")
	}

	// Each Braille character is 2 dots wide by 4 dots tall.
	dotW := plotW * 2
	dotH := height * 4

	samples := history
	if len(samples) > dotW {
		samples = samples[len(samples)-dotW:]
	}

	lo, hi := samples[0], samples[0]
	for _, v := range samples {
		if v < lo {
			lo = v
		}
		if v > hi {
			hi = v
		}
	}
	span := math.Max(hi-lo, 0.35)

	// Right-align samples so the live edge is always on the right.
	startX := dotW - len(samples)
	yDots := make([]int, len(samples))
	for i, v := range samples {
		norm := (v - lo) / span
		h := int(math.Round(norm * float64(dotH-1)))
		if h < 0 {
			h = 0
		} else if h >= dotH {
			h = dotH - 1
		}
		yDots[i] = h
	}

	brailleBits := [4][2]rune{
		{0x01, 0x08},
		{0x02, 0x10},
		{0x04, 0x20},
		{0x40, 0x80},
	}

	// Build a dot-height grid for each cell (row, col) and fill from bottom up
	// to the curve, connecting consecutive samples for a smooth area trend.
	cells := make([][]rune, height)
	for r := 0; r < height; r++ {
		cells[r] = make([]rune, plotW)
	}
	setDot := func(x, yFromBottom int) {
		if x < 0 || x >= dotW || yFromBottom < 0 || yFromBottom >= dotH {
			return
		}
		yFromTop := dotH - 1 - yFromBottom
		cellRow := yFromTop / 4
		subRow := yFromTop % 4
		cellCol := x / 2
		subCol := x % 2
		cells[cellRow][cellCol] |= brailleBits[subRow][subCol]
	}

	for i, h := range yDots {
		x := startX + i
		for y := 0; y <= h; y++ {
			setDot(x, y)
		}
		// Connect vertically to previous sample for steep spikes/drops.
		if i > 0 {
			prev := yDots[i-1]
			if prev > h {
				for y := h; y <= prev; y++ {
					setDot(x, y)
				}
			}
		}
	}

	rowColor := func(r int) lipgloss.Color {
		if height == 1 {
			return powerColorFor(samples[len(samples)-1], th)
		}
		frac := float64(height-1-r) / float64(height-1)
		rowWatt := lo + span*frac
		switch {
		case rowWatt >= 9.0 || frac >= 0.85:
			return th.Red
		case rowWatt >= 5.5 || frac >= 0.55:
			return th.Yellow
		case frac >= 0.25:
			return th.Green
		default:
			return th.Cyan
		}
	}

	out := make([]string, height)
	for r := 0; r < height; r++ {
		var line strings.Builder
		if showAxis {
			switch r {
			case 0:
				line.WriteString(muted(fmt.Sprintf("%4.1fW ┤", hi)))
			case height - 1:
				line.WriteString(muted(fmt.Sprintf("%4.1fW ┤", lo)))
			default:
				line.WriteString(muted("      │"))
			}
		}
		st := lipgloss.NewStyle().Foreground(rowColor(r))
		var seg strings.Builder
		flushSeg := func() {
			if seg.Len() > 0 {
				line.WriteString(st.Render(seg.String()))
				seg.Reset()
			}
		}
		for c := 0; c < plotW; c++ {
			if cells[r][c] == 0 {
				flushSeg()
				line.WriteRune(' ')
			} else {
				seg.WriteRune(0x2800 + cells[r][c])
			}
		}
		flushSeg()
		out[r] = line.String()
	}
	return strings.Join(out, "\n")
}

func decodeHealth(flags uint64, th Theme) (string, lipgloss.Color) {
	if flags == 0 {
		return "✔ HEALTHY", th.Green
	}
	flagLabels := []struct {
		mask  uint64
		label string
		past  string
	}{
		{0x1, "UNDERVOLT", "PAST UNDERVOLT"},
		{0x2, "FREQ CAPPED", "PAST FREQ CAP"},
		{0x4, "THROTTLED", "PAST THROTTLED"},
		{0x8, "SOFT TEMP", "PAST SOFT TEMP"},
	}

	var active, past []string
	for _, f := range flagLabels {
		if flags&f.mask != 0 {
			active = append(active, f.label)
		} else if (flags>>16)&f.mask != 0 {
			past = append(past, f.past)
		}
	}

	if len(active) > 0 {
		issues := append(active, past...)
		return "⚠ " + strings.Join(issues, " | "), th.Red
	}
	if len(past) > 0 {
		return strings.Join(past, " | "), th.Yellow
	}
	return "PAST EVENT", th.Yellow
}

// renderHealth formats the decoded health status with the raw hex bitmask
// appended in muted secondary text whenever a non-normal state is present.
func renderHealth(flags uint64, th Theme) string {
	text, color := decodeHealth(flags, th)
	out := lipgloss.NewStyle().Foreground(color).Bold(true).Render(text)
	if flags != 0 {
		out += lipgloss.NewStyle().Foreground(th.Muted).Render(fmt.Sprintf(" (0x%x)", flags))
	}
	return out
}

type jsonRail struct {
	Name  string  `json:"name"`
	Label string  `json:"label"`
	Volts float64 `json:"volts"`
	Amps  float64 `json:"amps"`
	Watts float64 `json:"watts"`
}

type jsonSnapshot struct {
	Timestamp    time.Time  `json:"timestamp"`
	BoardModel   string     `json:"board_model"`
	IsDemo       bool       `json:"is_demo"`
	TotalWatts   float64    `json:"total_watts"`
	Ext5VVolts   float64    `json:"ext5v_volts"`
	MaxCurrentMA int        `json:"max_current_ma"`
	ARMFreqHz    uint64     `json:"arm_freq_hz"`
	V3DFreqHz    uint64     `json:"v3d_freq_hz"`
	CPUGovernor  string     `json:"cpu_governor,omitempty"`
	CPUTempC     *float64   `json:"cpu_temp_c"`
	PMICTempC    *float64   `json:"pmic_temp_c"`
	NVMeTempC    *float64   `json:"nvme_temp_c"`
	PCIeGen      string     `json:"pcie_gen,omitempty"`
	ThrottledRaw uint64     `json:"throttled_raw"`
	ThrottledHex string     `json:"throttled_hex"`
	FanRPM       int        `json:"fan_rpm"`
	FanPWMPct    int        `json:"fan_pwm_pct"`
	FanMode      string     `json:"fan_mode"`
	Rails        []jsonRail `json:"rails"`
}

func snapshotJSON(snap Snapshot) ([]byte, error) {
	optFloat := func(v float64, ok bool) *float64 {
		if !ok {
			return nil
		}
		val := math.Round(v*100) / 100
		return &val
	}
	rails := make([]jsonRail, len(snap.Rails))
	for i, r := range snap.Rails {
		rails[i] = jsonRail{
			Name:  r.Name,
			Label: r.Label,
			Volts: r.Volts,
			Amps:  r.Amps,
			Watts: math.Round(r.Watts()*10000) / 10000,
		}
	}
	sort.Slice(rails, func(i, j int) bool { return rails[i].Name < rails[j].Name })
	payload := jsonSnapshot{
		Timestamp:    snap.Timestamp,
		BoardModel:   snap.BoardModel,
		IsDemo:       snap.IsDemo,
		TotalWatts:   math.Round(snap.TotalWatts()*10000) / 10000,
		Ext5VVolts:   snap.Ext5V,
		MaxCurrentMA: snap.MaxCurrentMA,
		ARMFreqHz:    snap.ARMFreqHz,
		V3DFreqHz:    snap.V3DFreqHz,
		CPUGovernor:  snap.CPUGovernor,
		CPUTempC:     optFloat(snap.CPUTemp, snap.CPUTempOK),
		PMICTempC:    optFloat(snap.PMICTemp, snap.PMICTempOK),
		NVMeTempC:    optFloat(snap.NVMeTemp, snap.NVMeTempOK),
		PCIeGen:      snap.PCIeGen,
		ThrottledRaw: snap.ThrottledRaw,
		ThrottledHex: fmt.Sprintf("0x%x", snap.ThrottledRaw),
		FanRPM:       snap.FanRPM,
		FanPWMPct:    snap.FanPWMPct,
		FanMode:      snap.FanMode,
		Rails:        rails,
	}
	return json.MarshalIndent(payload, "", "  ")
}

type csvLogger struct {
	mu        sync.Mutex
	file      *os.File
	writer    *csv.Writer
	railOrder []string
}

func newCSVLogger(path string) (*csvLogger, error) {
	f, err := os.Create(path)
	if err != nil {
		return nil, err
	}
	return &csvLogger{
		file:   f,
		writer: csv.NewWriter(f),
	}, nil
}

func (l *csvLogger) Write(snap Snapshot) error {
	l.mu.Lock()
	defer l.mu.Unlock()
	if l.writer == nil {
		return nil
	}

	railWatts := make(map[string]float64, len(snap.Rails))
	for _, r := range snap.Rails {
		railWatts[r.Name] = r.Watts()
	}

	if l.railOrder == nil {
		l.railOrder = make([]string, 0, len(snap.Rails))
		for _, r := range snap.Rails {
			l.railOrder = append(l.railOrder, r.Name)
		}
		sort.Strings(l.railOrder)

		header := []string{
			"timestamp", "total_watts", "ext5v_volts", "max_current_ma",
			"cpu_temp_c", "pmic_temp_c", "nvme_temp_c",
			"arm_hz", "v3d_hz", "cpu_governor", "fan_rpm", "fan_pwm_pct", "fan_mode", "throttled_hex",
		}
		for _, name := range l.railOrder {
			header = append(header, "rail_"+name+"_w")
		}
		if err := l.writer.Write(header); err != nil {
			return err
		}
	}

	optTemp := func(v float64, ok bool) string {
		if !ok {
			return ""
		}
		return fmt.Sprintf("%.2f", v)
	}
	row := []string{
		snap.Timestamp.Format(time.RFC3339Nano),
		fmt.Sprintf("%.4f", snap.TotalWatts()),
		fmt.Sprintf("%.3f", snap.Ext5V),
		strconv.Itoa(snap.MaxCurrentMA),
		optTemp(snap.CPUTemp, snap.CPUTempOK),
		optTemp(snap.PMICTemp, snap.PMICTempOK),
		optTemp(snap.NVMeTemp, snap.NVMeTempOK),
		strconv.FormatUint(snap.ARMFreqHz, 10),
		strconv.FormatUint(snap.V3DFreqHz, 10),
		snap.CPUGovernor,
		strconv.Itoa(snap.FanRPM),
		strconv.Itoa(snap.FanPWMPct),
		snap.FanMode,
		fmt.Sprintf("0x%x", snap.ThrottledRaw),
	}
	for _, name := range l.railOrder {
		row = append(row, fmt.Sprintf("%.4f", railWatts[name]))
	}
	if err := l.writer.Write(row); err != nil {
		return err
	}
	l.writer.Flush()
	return l.writer.Error()
}

func (l *csvLogger) Close() error {
	if l == nil {
		return nil
	}
	l.mu.Lock()
	defer l.mu.Unlock()
	if l.writer != nil {
		l.writer.Flush()
	}
	if l.file != nil {
		err := l.file.Close()
		l.file = nil
		l.writer = nil
		return err
	}
	return nil
}

// --- Unified CLI ---

type cliOptions struct {
	demo     bool
	demoWarn bool
	jsonOut  bool
	noColor  bool
	stdout   io.Writer
	stderr   io.Writer
}

type cliStylist struct {
	color bool
	th    Theme
}

func newCLIStylist(opts *cliOptions) cliStylist {
	useColor := false
	if !opts.noColor && !opts.jsonOut && os.Getenv("NO_COLOR") == "" && os.Getenv("TERM") != "dumb" {
		if f, ok := opts.stdout.(*os.File); ok {
			if info, err := f.Stat(); err == nil && (info.Mode()&os.ModeCharDevice) != 0 {
				useColor = true
			}
		}
	}
	return cliStylist{color: useColor, th: themes[0]}
}

func (s cliStylist) paint(c lipgloss.Color, bold bool, text string) string {
	if !s.color {
		return text
	}
	st := lipgloss.NewStyle().Foreground(c)
	if bold {
		st = st.Bold(true)
	}
	return st.Render(text)
}

func (s cliStylist) title(text string) string  { return s.paint(s.th.Primary, true, text) }
func (s cliStylist) label(text string) string  { return s.paint(s.th.Muted, false, text) }
func (s cliStylist) value(text string) string  { return s.paint(s.th.Text, true, text) }
func (s cliStylist) muted(text string) string  { return s.paint(s.th.Muted, false, text) }
func (s cliStylist) green(text string) string  { return s.paint(s.th.Green, true, text) }
func (s cliStylist) yellow(text string) string { return s.paint(s.th.Yellow, true, text) }
func (s cliStylist) red(text string) string    { return s.paint(s.th.Red, true, text) }
func (s cliStylist) cyan(text string) string   { return s.paint(s.th.Cyan, false, text) }
func (s cliStylist) cmd(text string) string    { return s.paint(s.th.Accent, true, text) }

func registerGlobalCLIFlags(fs *flag.FlagSet, opts *cliOptions) {
	fs.BoolVar(&opts.demo, "demo", opts.demo, "Force simulated Pi 5 telemetry")
	fs.BoolVar(&opts.demoWarn, "demo-warn", opts.demoWarn, "Simulate 3A PSU cap and historical throttle warnings in demo mode")
	fs.BoolVar(&opts.jsonOut, "json", opts.jsonOut, "Emit structured JSON output")
	fs.BoolVar(&opts.noColor, "no-color", opts.noColor, "Disable ANSI color output")
}

// reorderFlagsFirst moves known flags (and their values when non-boolean) ahead
// of positional arguments so flags work whether placed before or after args.
func reorderFlagsFirst(fs *flag.FlagSet, args []string) []string {
	var flagsPart, posPart []string
	for i := 0; i < len(args); i++ {
		a := args[i]
		if a == "--" {
			posPart = append(posPart, args[i:]...)
			break
		}
		if strings.HasPrefix(a, "-") && len(a) > 1 {
			flagsPart = append(flagsPart, a)
			name := strings.TrimLeft(a, "-")
			if eq := strings.IndexByte(name, '='); eq >= 0 {
				continue
			}
			if f := fs.Lookup(name); f != nil {
				if bf, ok := f.Value.(interface{ IsBoolFlag() bool }); ok && bf.IsBoolFlag() {
					continue
				}
				if i+1 < len(args) {
					i++
					flagsPart = append(flagsPart, args[i])
				}
			}
			continue
		}
		posPart = append(posPart, a)
	}
	return append(flagsPart, posPart...)
}

func parseSubcommandFlags(fs *flag.FlagSet, opts *cliOptions, args []string) (int, bool) {
	fs.SetOutput(opts.stderr)
	registerGlobalCLIFlags(fs, opts)
	ordered := reorderFlagsFirst(fs, args)
	if err := fs.Parse(ordered); err != nil {
		if errors.Is(err, flag.ErrHelp) {
			return 0, false
		}
		return 1, false
	}
	return 0, true
}

func writeJSON(w io.Writer, v any) int {
	out, err := json.MarshalIndent(v, "", "  ")
	if err != nil {
		return 1
	}
	fmt.Fprintln(w, string(out))
	return 0
}

func formatHardwareErr(err error) string {
	if errors.Is(err, os.ErrPermission) || os.IsPermission(err) {
		if strings.Contains(err.Error(), "/dev/vcio") {
			return fmt.Sprintf("%v\nHint: run with sudo, or grant 'video' group access to /dev/vcio (see README.md).", err)
		}
		return fmt.Sprintf("%v\nHint: try running with sudo.", err)
	}
	return err.Error()
}

func restoreCommandHint(demo bool, subcmd ...string) string {
	var parts []string
	if !demo {
		parts = append(parts, "sudo")
	}
	parts = append(parts, "pivolt")
	if demo {
		parts = append(parts, "--demo")
	}
	parts = append(parts, subcmd...)
	return strings.Join(parts, " ")
}

func newCLIReader(opts *cliOptions) *HardwareReader {
	r := NewHardwareReader(opts.demo)
	r.DemoWarn = opts.demoWarn
	return r
}

func printRootHelp(w io.Writer) {
	fmt.Fprintf(w, `PiVOLT %s — Raspberry Pi 5 power telemetry, diagnostics & fan control

Usage:
  pivolt [tui flags]                     Launch interactive TUI dashboard
  pivolt [global flags] <command> ...    Run a CLI command (no TUI overhead)

TUI Flags:
  --interval <dur>    Telemetry refresh interval (default 1s, min 100ms)
  --log <path>        Stream telemetry to CSV while running TUI
  --json              Print a single JSON snapshot and exit
  --demo              Force simulated Pi 5 telemetry
  --demo-warn         Simulate 3A PSU cap and throttle warnings in demo mode
  --no-update-check   Disable startup update check (also PIVOLT_NO_UPDATE_CHECK=1)

CLI Commands:
  status              One-shot summary (power, temps, clocks, fan, health)
  power               Total board wattage, EXT5V rail, and USB-PD limit
  rails               Per-rail PMIC breakdown (V, A, W, %%)
  temp                CPU, PMIC, and NVMe temperatures + PCIe link gen
  clock               ARM CPU & V3D GPU frequencies + active CPU governor
  health              Decode throttle/undervolt flags (--strict for exit code)
  fan [status|set|curve]
                      Inspect fan state, thermal curve, or set auto / 0..100%%
  gov [get|list|set]  Inspect or set CPU scaling governor
  log                 Headless CSV telemetry logging (no TUI)
  man                 Display the pivolt(1) manual page
  version             Print version and exit
  help [command]      Show help for pivolt or a specific command

Global CLI Flags (valid before or after subcommand):
  --demo              Use simulated Pi 5 telemetry
  --demo-warn         Simulate 3A PSU cap and historical throttle warnings
  --json              Output structured JSON
  --no-color          Disable ANSI colors (also respects NO_COLOR)

Notes:
  * CLI set commands (fan set, gov set) persist after exit and print the
    exact copy-pasteable command to restore the default state.
  * Read-only commands work without sudo (user in 'video' group).
    Hardware writes (fan set, gov set) typically require sudo.

Run 'pivolt help <command>' or 'pivolt <command> --help' for details.
`, appVersion)
}

func printSubcommandHelp(w io.Writer, cmd string) bool {
	switch cmd {
	case "status":
		fmt.Fprintln(w, "Usage: pivolt status [--json] [--no-color] [--demo] [--demo-warn]\n\nPrint a one-shot summary of power, EXT5V/USB-PD, temperatures, clocks, governor, fan, and health.")
	case "power":
		fmt.Fprintln(w, "Usage: pivolt power [--rails] [--sort watts|name] [--json] [--no-color] [--demo] [--demo-warn]\n\nShow total board wattage, EXT5V input voltage, and USB-PD negotiated limit (5A PD vs 3A Cap).\nPass --rails to include the per-rail PMIC breakdown.")
	case "rails":
		fmt.Fprintln(w, "Usage: pivolt rails [--sort watts|name] [--json] [--no-color] [--demo] [--demo-warn]\n\nShow per-rail PMIC voltage, current, wattage, and share percentage.")
	case "temp":
		fmt.Fprintln(w, "Usage: pivolt temp [--json] [--no-color] [--demo]\n\nShow CPU, PMIC, and NVMe temperatures alongside negotiated PCIe link generation.")
	case "clock":
		fmt.Fprintln(w, "Usage: pivolt clock [--json] [--no-color] [--demo]\n\nShow ARM CPU frequency, V3D GPU frequency, and active CPU scaling governor.")
	case "health":
		fmt.Fprintln(w, "Usage: pivolt health [--strict] [--json] [--no-color] [--demo] [--demo-warn]\n\nDecode active and historical Raspberry Pi firmware throttling/undervoltage flags.\nWith --strict: exit 0 if healthy, 1 on past-only warnings, 2 on active issues.")
	case "fan":
		fmt.Fprintln(w, `Usage:
  pivolt fan [status] [--json] [--no-color] [--demo]
  pivolt fan set <auto|0..100> [--json] [--no-color] [--demo]
  pivolt fan curve [--json] [--no-color] [--demo]

Inspect or control the Raspberry Pi 5 PWM active cooler.
Manual fan changes persist after exit and print the command to restore AUTO mode.`)
	case "gov":
		fmt.Fprintln(w, `Usage:
  pivolt gov [get|list] [--json] [--no-color] [--demo]
  pivolt gov set <governor> [--json] [--no-color] [--demo]

Inspect or set the CPU scaling governor (e.g. ondemand, schedutil, powersave, performance).
Governor changes persist after exit and print the command to restore the default governor.`)
	case "log":
		fmt.Fprintln(w, "Usage: pivolt log [--out path] [--interval dur] [--count N] [--demo]\n\nStream telemetry snapshots to a CSV file headlessly without starting the TUI.\nDefaults: --out pivolt-telemetry.csv --interval 1s --count 0 (until interrupted).")
	case "man":
		fmt.Fprintln(w, "Usage: pivolt man [--raw]\n\nDisplay the pivolt(1) manual page (opens in man(1) on TTY, or prints raw roff with --raw).")
	case "version":
		fmt.Fprintln(w, "Usage: pivolt version\n\nPrint the PiVOLT version and exit.")
	default:
		return false
	}
	return true
}

// runCLI inspects args and executes CLI subcommands without starting the TUI.
// It returns handled=false when pivolt should proceed to normal TUI (or legacy --json) startup.
func runCLI(args []string, stdout, stderr io.Writer) (handled bool, exitCode int) {
	opts := cliOptions{stdout: stdout, stderr: stderr}

	var subcmd string
	var subArgs []string
	for i := 0; i < len(args); i++ {
		a := args[i]
		switch {
		case a == "--demo" || a == "-demo":
			opts.demo = true
		case a == "--demo-warn" || a == "-demo-warn":
			opts.demoWarn = true
		case a == "--json" || a == "-json":
			opts.jsonOut = true
		case a == "--no-color" || a == "-no-color":
			opts.noColor = true
		case a == "--no-update-check" || a == "-no-update-check":
			// TUI-only flag; ignored for one-shot CLI subcommands.
		case a == "--version" || a == "-version" || a == "-v":
			fmt.Fprintf(stdout, "PiVOLT %s\n", appVersion)
			return true, 0
		case a == "--help" || a == "-help" || a == "-h":
			printRootHelp(stdout)
			return true, 0
		case a == "--interval" || a == "-interval" || a == "--log" || a == "-log":
			// TUI-only flags with a value argument; skip value so they don't look like a subcommand.
			if i+1 < len(args) {
				i++
			}
		case strings.HasPrefix(a, "--interval=") || strings.HasPrefix(a, "-interval=") ||
			strings.HasPrefix(a, "--log=") || strings.HasPrefix(a, "-log="):
			// TUI-only flag with inline value.
		case strings.HasPrefix(a, "-"):
			// Unknown flag with no subcommand: let standard flag.Parse() in main() handle it.
			return false, 0
		default:
			subcmd = a
			subArgs = args[i+1:]
			i = len(args)
		}
	}

	if subcmd == "" {
		return false, 0
	}

	switch subcmd {
	case "version":
		fmt.Fprintf(stdout, "PiVOLT %s\n", appVersion)
		return true, 0
	case "help":
		if len(subArgs) > 0 && printSubcommandHelp(stdout, subArgs[0]) {
			return true, 0
		}
		printRootHelp(stdout)
		return true, 0
	case "status":
		return true, cliStatus(&opts, subArgs)
	case "power":
		return true, cliPower(&opts, subArgs)
	case "rails":
		return true, cliRails(&opts, subArgs)
	case "temp":
		return true, cliTemp(&opts, subArgs)
	case "clock":
		return true, cliClock(&opts, subArgs)
	case "health":
		return true, cliHealth(&opts, subArgs)
	case "fan":
		return true, cliFan(&opts, subArgs)
	case "gov", "governor":
		return true, cliGov(&opts, subArgs)
	case "log":
		return true, cliLog(&opts, subArgs)
	case "man":
		return true, cliMan(&opts, subArgs)
	default:
		fmt.Fprintf(stderr, "Unknown command %q. Run 'pivolt help' for usage.\n", subcmd)
		return true, 1
	}
}

func cliStatus(opts *cliOptions, args []string) int {
	fs := flag.NewFlagSet("status", flag.ContinueOnError)
	fs.Usage = func() { printSubcommandHelp(opts.stderr, "status") }
	if code, ok := parseSubcommandFlags(fs, opts, args); !ok {
		return code
	}

	reader := newCLIReader(opts)
	snap, err := reader.Read()
	if err != nil {
		fmt.Fprintf(opts.stderr, "Error reading telemetry: %s\n", formatHardwareErr(err))
		return 1
	}
	if opts.jsonOut {
		out, err := snapshotJSON(snap)
		if err != nil {
			fmt.Fprintf(opts.stderr, "Error encoding JSON: %v\n", err)
			return 1
		}
		fmt.Fprintln(opts.stdout, string(out))
		return 0
	}

	st := newCLIStylist(opts)
	modeTag := ""
	if snap.IsDemo {
		modeTag = " " + st.yellow("[DEMO]")
	}
	fmt.Fprintf(opts.stdout, "%s%s\n", st.title(fmt.Sprintf("%s • PiVOLT %s", snap.BoardModel, appVersion)), modeTag)

	pdLabel := formatUSBPDLabel(snap.MaxCurrentMA)
	if pdLabel == "" {
		pdLabel = "unknown"
	}
	fmt.Fprintf(opts.stdout, "  %-10s %s  (%s, %s)\n",
		st.label("Power:"),
		st.value(fmt.Sprintf("%.2f W", snap.TotalWatts())),
		fmt.Sprintf("EXT5V %.3f V", snap.Ext5V),
		pdLabel,
	)

	cpuTempStr := "N/A"
	if snap.CPUTempOK {
		cpuTempStr = fmt.Sprintf("%.1f°C", snap.CPUTemp)
	}
	pmicTempStr := "N/A"
	if snap.PMICTempOK {
		pmicTempStr = fmt.Sprintf("%.1f°C", snap.PMICTemp)
	}
	nvmeTempStr := "N/A"
	if snap.NVMeTempOK {
		nvmeTempStr = fmt.Sprintf("%.1f°C", snap.NVMeTemp)
		if snap.PCIeGen != "" {
			nvmeTempStr += " (" + snap.PCIeGen + ")"
		}
	}
	fmt.Fprintf(opts.stdout, "  %-10s CPU %s  |  PMIC %s  |  NVMe %s\n",
		st.label("Temps:"), cpuTempStr, pmicTempStr, nvmeTempStr)

	govStr := snap.CPUGovernor
	if govStr == "" {
		govStr = "unknown"
	}
	fmt.Fprintf(opts.stdout, "  %-10s ARM %s  |  V3D %s  |  Gov %s\n",
		st.label("Clocks:"), formatFreqHz(snap.ARMFreqHz), formatFreqHz(snap.V3DFreqHz), st.cyan(govStr))

	fanStr := fmt.Sprintf("%s (%d%%", snap.FanMode, snap.FanPWMPct)
	if snap.HasFanRPM || snap.IsDemo {
		fanStr += fmt.Sprintf(", %d RPM", snap.FanRPM)
	}
	fanStr += ")"
	fmt.Fprintf(opts.stdout, "  %-10s %s\n", st.label("Fan:"), fanStr)

	healthText, healthColor := decodeHealth(snap.ThrottledRaw, st.th)
	if snap.ThrottledRaw != 0 {
		healthText += fmt.Sprintf(" (0x%x)", snap.ThrottledRaw)
	}
	fmt.Fprintf(opts.stdout, "  %-10s %s\n", st.label("Health:"), st.paint(healthColor, true, healthText))
	return 0
}

func sortRailsSlice(rails []RailReading, sortBy string) []RailReading {
	out := make([]RailReading, len(rails))
	copy(out, rails)
	if sortBy == "name" {
		sort.Slice(out, func(i, j int) bool { return out[i].Name < out[j].Name })
	} else {
		sort.Slice(out, func(i, j int) bool {
			wi, wj := out[i].Watts(), out[j].Watts()
			if wi == wj {
				return out[i].Name < out[j].Name
			}
			return wi > wj
		})
	}
	return out
}

func printRailsTable(w io.Writer, st cliStylist, rails []RailReading, totalW float64, sortBy string) {
	sorted := sortRailsSlice(rails, sortBy)
	fmt.Fprintf(w, "  %-16s %8s %8s %9s %7s\n",
		st.label("RAIL"), st.label("VOLTS"), st.label("AMPS"), st.label("WATTS"), st.label("SHARE"))
	for _, r := range sorted {
		watts := r.Watts()
		pct := 0.0
		if totalW > 0 {
			pct = (watts / totalW) * 100.0
		}
		name := r.Name
		if r.Label != "" && r.Label != r.Name {
			name = r.Label
		}
		fmt.Fprintf(w, "  %-16s %7.3fV %7.3fA %8.3fW %6.1f%%\n",
			name, r.Volts, r.Amps, watts, pct)
	}
}

func cliPower(opts *cliOptions, args []string) int {
	fs := flag.NewFlagSet("power", flag.ContinueOnError)
	fs.Usage = func() { printSubcommandHelp(opts.stderr, "power") }
	withRails := fs.Bool("rails", false, "Include per-rail PMIC breakdown")
	sortBy := fs.String("sort", "watts", "Sort rails by watts or name")
	if code, ok := parseSubcommandFlags(fs, opts, args); !ok {
		return code
	}

	reader := newCLIReader(opts)
	snap, err := reader.Read()
	if err != nil {
		fmt.Fprintf(opts.stderr, "Error reading telemetry: %s\n", formatHardwareErr(err))
		return 1
	}

	totalW := snap.TotalWatts()
	pdLabel := formatUSBPDLabel(snap.MaxCurrentMA)
	if opts.jsonOut {
		payload := struct {
			TotalWatts   float64    `json:"total_watts"`
			Ext5VVolts   float64    `json:"ext5v_volts"`
			MaxCurrentMA int        `json:"max_current_ma"`
			USBPD        string     `json:"usb_pd,omitempty"`
			Rails        []jsonRail `json:"rails,omitempty"`
		}{
			TotalWatts:   math.Round(totalW*10000) / 10000,
			Ext5VVolts:   snap.Ext5V,
			MaxCurrentMA: snap.MaxCurrentMA,
			USBPD:        pdLabel,
		}
		if *withRails {
			for _, r := range sortRailsSlice(snap.Rails, *sortBy) {
				payload.Rails = append(payload.Rails, jsonRail{
					Name:  r.Name,
					Label: r.Label,
					Volts: r.Volts,
					Amps:  r.Amps,
					Watts: math.Round(r.Watts()*10000) / 10000,
				})
			}
		}
		return writeJSON(opts.stdout, payload)
	}

	st := newCLIStylist(opts)
	if pdLabel == "" {
		pdLabel = "unknown"
	}
	fmt.Fprintf(opts.stdout, "%s %s\n", st.label("Total Power:"), st.value(fmt.Sprintf("%.2f W", totalW)))
	fmt.Fprintf(opts.stdout, "%s %.3f V\n", st.label("EXT5V Input:"), snap.Ext5V)
	fmt.Fprintf(opts.stdout, "%s %s (%d mA)\n", st.label("USB-PD Cap: "), pdLabel, snap.MaxCurrentMA)
	if *withRails {
		fmt.Fprintln(opts.stdout)
		printRailsTable(opts.stdout, st, snap.Rails, totalW, *sortBy)
	}
	return 0
}

func cliRails(opts *cliOptions, args []string) int {
	fs := flag.NewFlagSet("rails", flag.ContinueOnError)
	fs.Usage = func() { printSubcommandHelp(opts.stderr, "rails") }
	sortBy := fs.String("sort", "watts", "Sort rails by watts or name")
	if code, ok := parseSubcommandFlags(fs, opts, args); !ok {
		return code
	}

	reader := newCLIReader(opts)
	snap, err := reader.Read()
	if err != nil {
		fmt.Fprintf(opts.stderr, "Error reading telemetry: %s\n", formatHardwareErr(err))
		return 1
	}
	totalW := snap.TotalWatts()
	sorted := sortRailsSlice(snap.Rails, *sortBy)

	if opts.jsonOut {
		rails := make([]jsonRail, 0, len(sorted))
		for _, r := range sorted {
			rails = append(rails, jsonRail{
				Name:  r.Name,
				Label: r.Label,
				Volts: r.Volts,
				Amps:  r.Amps,
				Watts: math.Round(r.Watts()*10000) / 10000,
			})
		}
		return writeJSON(opts.stdout, struct {
			TotalWatts float64    `json:"total_watts"`
			Rails      []jsonRail `json:"rails"`
		}{
			TotalWatts: math.Round(totalW*10000) / 10000,
			Rails:      rails,
		})
	}

	st := newCLIStylist(opts)
	fmt.Fprintf(opts.stdout, "%s %s\n", st.label("Total Power:"), st.value(fmt.Sprintf("%.2f W", totalW)))
	printRailsTable(opts.stdout, st, sorted, totalW, *sortBy)
	return 0
}

func cliTemp(opts *cliOptions, args []string) int {
	fs := flag.NewFlagSet("temp", flag.ContinueOnError)
	fs.Usage = func() { printSubcommandHelp(opts.stderr, "temp") }
	if code, ok := parseSubcommandFlags(fs, opts, args); !ok {
		return code
	}

	reader := newCLIReader(opts)
	snap, err := reader.Read()
	if err != nil {
		fmt.Fprintf(opts.stderr, "Error reading telemetry: %s\n", formatHardwareErr(err))
		return 1
	}
	optFloat := func(v float64, ok bool) *float64 {
		if !ok {
			return nil
		}
		val := math.Round(v*100) / 100
		return &val
	}

	if opts.jsonOut {
		return writeJSON(opts.stdout, struct {
			CPUTempC  *float64 `json:"cpu_temp_c"`
			PMICTempC *float64 `json:"pmic_temp_c"`
			NVMeTempC *float64 `json:"nvme_temp_c"`
			PCIeGen   string   `json:"pcie_gen,omitempty"`
		}{
			CPUTempC:  optFloat(snap.CPUTemp, snap.CPUTempOK),
			PMICTempC: optFloat(snap.PMICTemp, snap.PMICTempOK),
			NVMeTempC: optFloat(snap.NVMeTemp, snap.NVMeTempOK),
			PCIeGen:   snap.PCIeGen,
		})
	}

	st := newCLIStylist(opts)
	fmtTemp := func(v float64, ok bool) string {
		if !ok {
			return st.muted("N/A")
		}
		return st.value(fmt.Sprintf("%.1f°C", v))
	}
	fmt.Fprintf(opts.stdout, "%-8s %s\n", st.label("CPU:"), fmtTemp(snap.CPUTemp, snap.CPUTempOK))
	fmt.Fprintf(opts.stdout, "%-8s %s\n", st.label("PMIC:"), fmtTemp(snap.PMICTemp, snap.PMICTempOK))
	nvme := fmtTemp(snap.NVMeTemp, snap.NVMeTempOK)
	if snap.PCIeGen != "" {
		nvme += " " + st.muted("("+snap.PCIeGen+")")
	}
	fmt.Fprintf(opts.stdout, "%-8s %s\n", st.label("NVMe:"), nvme)
	return 0
}

func cliClock(opts *cliOptions, args []string) int {
	fs := flag.NewFlagSet("clock", flag.ContinueOnError)
	fs.Usage = func() { printSubcommandHelp(opts.stderr, "clock") }
	if code, ok := parseSubcommandFlags(fs, opts, args); !ok {
		return code
	}

	reader := newCLIReader(opts)
	snap, err := reader.Read()
	if err != nil {
		fmt.Fprintf(opts.stderr, "Error reading telemetry: %s\n", formatHardwareErr(err))
		return 1
	}

	if opts.jsonOut {
		return writeJSON(opts.stdout, struct {
			ARMFreqHz   uint64 `json:"arm_freq_hz"`
			V3DFreqHz   uint64 `json:"v3d_freq_hz"`
			CPUGovernor string `json:"cpu_governor,omitempty"`
		}{
			ARMFreqHz:   snap.ARMFreqHz,
			V3DFreqHz:   snap.V3DFreqHz,
			CPUGovernor: snap.CPUGovernor,
		})
	}

	st := newCLIStylist(opts)
	gov := snap.CPUGovernor
	if gov == "" {
		gov = "unknown"
	}
	fmt.Fprintf(opts.stdout, "%-10s %s\n", st.label("ARM CPU:"), st.value(formatFreqHz(snap.ARMFreqHz)))
	fmt.Fprintf(opts.stdout, "%-10s %s\n", st.label("V3D GPU:"), st.value(formatFreqHz(snap.V3DFreqHz)))
	fmt.Fprintf(opts.stdout, "%-10s %s\n", st.label("Governor:"), st.cyan(gov))
	return 0
}

func cliHealth(opts *cliOptions, args []string) int {
	fs := flag.NewFlagSet("health", flag.ContinueOnError)
	fs.Usage = func() { printSubcommandHelp(opts.stderr, "health") }
	strict := fs.Bool("strict", false, "Exit non-zero if active (2) or past (1) throttle/PSU warnings exist")
	if code, ok := parseSubcommandFlags(fs, opts, args); !ok {
		return code
	}

	reader := newCLIReader(opts)
	snap, err := reader.Read()
	if err != nil {
		fmt.Fprintf(opts.stderr, "Error reading telemetry: %s\n", formatHardwareErr(err))
		return 1
	}

	st := newCLIStylist(opts)
	text, color := decodeHealth(snap.ThrottledRaw, st.th)
	activeMask := snap.ThrottledRaw & 0xF
	pastMask := (snap.ThrottledRaw >> 16) & 0xF

	exitCode := 0
	if *strict {
		if activeMask != 0 {
			exitCode = 2
		} else if snap.ThrottledRaw != 0 || pastMask != 0 || (snap.MaxCurrentMA > 0 && snap.MaxCurrentMA < 5000) {
			exitCode = 1
		}
	}

	if opts.jsonOut {
		_ = writeJSON(opts.stdout, struct {
			Healthy      bool   `json:"healthy"`
			Summary      string `json:"summary"`
			ThrottledRaw uint64 `json:"throttled_raw"`
			ThrottledHex string `json:"throttled_hex"`
			Ext5VVolts   float64 `json:"ext5v_volts"`
			MaxCurrentMA int    `json:"max_current_ma"`
		}{
			Healthy:      snap.ThrottledRaw == 0,
			Summary:      text,
			ThrottledRaw: snap.ThrottledRaw,
			ThrottledHex: fmt.Sprintf("0x%x", snap.ThrottledRaw),
			Ext5VVolts:   snap.Ext5V,
			MaxCurrentMA: snap.MaxCurrentMA,
		})
		return exitCode
	}

	if snap.ThrottledRaw != 0 {
		fmt.Fprintf(opts.stdout, "%s %s\n", st.paint(color, true, text), st.muted(fmt.Sprintf("(0x%x)", snap.ThrottledRaw)))
	} else {
		fmt.Fprintln(opts.stdout, st.paint(color, true, text))
	}
	if pd := formatUSBPDLabel(snap.MaxCurrentMA); pd != "" {
		fmt.Fprintf(opts.stdout, "%s %s (EXT5V %.3f V)\n", st.label("PSU:"), pd, snap.Ext5V)
	}
	return exitCode
}

func cliFan(opts *cliOptions, args []string) int {
	sub := "status"
	rest := args
	if len(args) > 0 && !strings.HasPrefix(args[0], "-") {
		sub = args[0]
		rest = args[1:]
	}

	fs := flag.NewFlagSet("fan", flag.ContinueOnError)
	fs.Usage = func() { printSubcommandHelp(opts.stderr, "fan") }
	if code, ok := parseSubcommandFlags(fs, opts, rest); !ok {
		return code
	}

	reader := newCLIReader(opts)
	st := newCLIStylist(opts)

	switch sub {
	case "status", "get":
		snap, err := reader.Read()
		if err != nil {
			fmt.Fprintf(opts.stderr, "Error reading fan state: %s\n", formatHardwareErr(err))
			return 1
		}
		if opts.jsonOut {
			return writeJSON(opts.stdout, struct {
				Mode   string `json:"fan_mode"`
				PWMPct int    `json:"fan_pwm_pct"`
				RPM    int    `json:"fan_rpm"`
			}{
				Mode:   snap.FanMode,
				PWMPct: snap.FanPWMPct,
				RPM:    snap.FanRPM,
			})
		}
		fmt.Fprintf(opts.stdout, "%-8s %s\n", st.label("Mode:"), st.value(snap.FanMode))
		fmt.Fprintf(opts.stdout, "%-8s %s\n", st.label("PWM:"), st.value(fmt.Sprintf("%d%%", snap.FanPWMPct)))
		if snap.HasFanRPM || snap.IsDemo {
			fmt.Fprintf(opts.stdout, "%-8s %s\n", st.label("RPM:"), st.value(fmt.Sprintf("%d", snap.FanRPM)))
		}
		return 0

	case "curve":
		steps := reader.CurveSteps
		if opts.jsonOut {
			return writeJSON(opts.stdout, struct {
				Steps []CurveStep `json:"curve_steps"`
			}{Steps: steps})
		}
		if len(steps) == 0 {
			fmt.Fprintln(opts.stdout, st.muted("No Pi 5 thermal fan curve detected."))
			return 0
		}
		fmt.Fprintln(opts.stdout, st.title("Pi 5 Thermal Fan Curve:"))
		for _, c := range steps {
			fmt.Fprintf(opts.stdout, "  >= %4.0f°C  ->  %3d%% (%s)\n", c.MinTemp, c.DutyPct, c.Label)
		}
		return 0

	case "set":
		pos := fs.Args()
		if len(pos) != 1 {
			fmt.Fprintln(opts.stderr, "Usage: pivolt fan set <auto|0..100>")
			return 1
		}
		arg := strings.ToLower(strings.TrimSuffix(pos[0], "%"))
		mode := "MANUAL"
		pct := 0
		if arg == "auto" {
			mode = "AUTO"
		} else {
			v, err := strconv.Atoi(arg)
			if err != nil || v < 0 || v > 100 {
				fmt.Fprintf(opts.stderr, "Invalid fan target %q: expected 'auto' or an integer 0..100\n", pos[0])
				return 1
			}
			pct = v
		}
		if err := reader.SetFan(mode, pct); err != nil {
			fmt.Fprintf(opts.stderr, "Error setting fan: %s\n", formatHardwareErr(err))
			return 1
		}

		restoreCmd := ""
		if mode == "MANUAL" {
			restoreCmd = restoreCommandHint(opts.demo, "fan", "set", "auto")
		}
		if opts.jsonOut {
			return writeJSON(opts.stdout, struct {
				Mode           string `json:"fan_mode"`
				PWMPct         int    `json:"fan_pwm_pct"`
				RestoreCommand string `json:"restore_command,omitempty"`
			}{
				Mode:           mode,
				PWMPct:         pct,
				RestoreCommand: restoreCmd,
			})
		}
		if mode == "AUTO" {
			fmt.Fprintf(opts.stdout, "%s Fan set to %s\n", st.green("✔"), st.value("AUTO"))
		} else {
			fmt.Fprintf(opts.stdout, "%s Fan set to %s (%d%%)\n", st.green("✔"), st.value("MANUAL"), pct)
			fmt.Fprintf(opts.stdout, "  %s %s\n", st.label("Restore default:"), st.cmd(restoreCmd))
		}
		return 0

	default:
		fmt.Fprintf(opts.stderr, "Unknown fan subcommand %q. Run 'pivolt help fan' for usage.\n", sub)
		return 1
	}
}

func cliGov(opts *cliOptions, args []string) int {
	sub := "get"
	rest := args
	if len(args) > 0 && !strings.HasPrefix(args[0], "-") {
		sub = args[0]
		rest = args[1:]
	}

	fs := flag.NewFlagSet("gov", flag.ContinueOnError)
	fs.Usage = func() { printSubcommandHelp(opts.stderr, "gov") }
	if code, ok := parseSubcommandFlags(fs, opts, rest); !ok {
		return code
	}

	reader := newCLIReader(opts)
	st := newCLIStylist(opts)

	avail := reader.AvailGovs
	if reader.DemoMode {
		avail = preferredGovernors
	}

	switch sub {
	case "get", "status", "list":
		cur := reader.CurrentGov
		if cur == "" {
			cur = "unknown"
		}
		def := reader.DefaultGovernor()
		if opts.jsonOut {
			return writeJSON(opts.stdout, struct {
				Current   string   `json:"current"`
				Default   string   `json:"default,omitempty"`
				Available []string `json:"available"`
			}{
				Current:   cur,
				Default:   def,
				Available: avail,
			})
		}
		fmt.Fprintf(opts.stdout, "%-11s %s\n", st.label("Current:"), st.cyan(cur))
		if def != "" {
			fmt.Fprintf(opts.stdout, "%-11s %s\n", st.label("Default:"), def)
		}
		fmt.Fprintf(opts.stdout, "%-11s %s\n", st.label("Available:"), strings.Join(avail, ", "))
		return 0

	case "set":
		pos := fs.Args()
		if len(pos) != 1 {
			fmt.Fprintln(opts.stderr, "Usage: pivolt gov set <governor>")
			return 1
		}
		target := pos[0]
		if !reader.HasGovernor(target) {
			fmt.Fprintf(opts.stderr, "Invalid governor %q (available: %s)\n", target, strings.Join(avail, ", "))
			return 1
		}
		if err := reader.SetGovernor(target); err != nil {
			fmt.Fprintf(opts.stderr, "Error setting governor: %s\n", formatHardwareErr(err))
			return 1
		}

		def := reader.DefaultGovernor()
		restoreCmd := ""
		if def != "" && target != def {
			restoreCmd = restoreCommandHint(opts.demo, "gov", "set", def)
		}
		if opts.jsonOut {
			return writeJSON(opts.stdout, struct {
				Governor       string `json:"governor"`
				Default        string `json:"default,omitempty"`
				RestoreCommand string `json:"restore_command,omitempty"`
			}{
				Governor:       target,
				Default:        def,
				RestoreCommand: restoreCmd,
			})
		}
		fmt.Fprintf(opts.stdout, "%s CPU governor set to %s\n", st.green("✔"), st.cyan(target))
		if restoreCmd != "" {
			fmt.Fprintf(opts.stdout, "  %s %s\n", st.label("Restore default:"), st.cmd(restoreCmd))
		}
		return 0

	default:
		fmt.Fprintf(opts.stderr, "Unknown gov subcommand %q. Run 'pivolt help gov' for usage.\n", sub)
		return 1
	}
}

func cliLog(opts *cliOptions, args []string) int {
	fs := flag.NewFlagSet("log", flag.ContinueOnError)
	fs.Usage = func() { printSubcommandHelp(opts.stderr, "log") }
	outPath := fs.String("out", "pivolt-telemetry.csv", "Output CSV file path")
	interval := fs.Duration("interval", 1*time.Second, "Sampling interval (min 100ms)")
	count := fs.Int("count", 0, "Number of samples to record (0 = unlimited)")
	if code, ok := parseSubcommandFlags(fs, opts, args); !ok {
		return code
	}

	refresh := *interval
	if refresh < 100*time.Millisecond {
		refresh = 100 * time.Millisecond
	}

	logger, err := newCSVLogger(*outPath)
	if err != nil {
		fmt.Fprintf(opts.stderr, "Error opening CSV log %q: %v\n", *outPath, err)
		return 1
	}
	defer logger.Close()

	reader := newCLIReader(opts)
	sigCh := make(chan os.Signal, 1)
	signal.Notify(sigCh, syscall.SIGINT, syscall.SIGTERM)
	defer signal.Stop(sigCh)

	fmt.Fprintf(opts.stdout, "Logging telemetry to %s every %v", *outPath, refresh)
	if *count > 0 {
		fmt.Fprintf(opts.stdout, " (%d samples)", *count)
	}
	fmt.Fprintln(opts.stdout, "...")

	written := 0
	writeSample := func() bool {
		snap, err := reader.Read()
		if err != nil {
			fmt.Fprintf(opts.stderr, "Error reading telemetry: %s\n", formatHardwareErr(err))
			return false
		}
		if err := logger.Write(snap); err != nil {
			fmt.Fprintf(opts.stderr, "Error writing CSV: %v\n", err)
			return false
		}
		written++
		return true
	}

	if !writeSample() {
		return 1
	}
	if *count > 0 && written >= *count {
		return 0
	}

	ticker := time.NewTicker(refresh)
	defer ticker.Stop()
	for {
		select {
		case <-sigCh:
			fmt.Fprintf(opts.stdout, "Stopped after %d samples.\n", written)
			return 0
		case <-ticker.C:
			if !writeSample() {
				return 1
			}
			if *count > 0 && written >= *count {
				fmt.Fprintf(opts.stdout, "Done (%d samples).\n", written)
				return 0
			}
		}
	}
}

func cliMan(opts *cliOptions, args []string) int {
	fs := flag.NewFlagSet("man", flag.ContinueOnError)
	fs.Usage = func() { printSubcommandHelp(opts.stderr, "man") }
	raw := fs.Bool("raw", false, "Print raw roff manual page source to stdout")
	if code, ok := parseSubcommandFlags(fs, opts, args); !ok {
		return code
	}

	isTTY := false
	if f, ok := opts.stdout.(*os.File); ok {
		if info, err := f.Stat(); err == nil && (info.Mode()&os.ModeCharDevice) != 0 {
			isTTY = true
		}
	}
	if *raw || !isTTY {
		fmt.Fprint(opts.stdout, embeddedManPage)
		return 0
	}

	if manBin, err := exec.LookPath("man"); err == nil {
		tmp, err := os.CreateTemp("", "pivolt-*.1")
		if err == nil {
			tmpPath := tmp.Name()
			_, writeErr := tmp.WriteString(embeddedManPage)
			closeErr := tmp.Close()
			if writeErr == nil && closeErr == nil {
				cmd := exec.Command(manBin, tmpPath)
				cmd.Stdin = os.Stdin
				cmd.Stdout = os.Stdout
				cmd.Stderr = os.Stderr
				runErr := cmd.Run()
				_ = os.Remove(tmpPath)
				if runErr == nil {
					return 0
				}
			} else {
				_ = os.Remove(tmpPath)
			}
		}
	}

	fmt.Fprint(opts.stdout, embeddedManPage)
	return 0
}

func main() {
	if handled, code := runCLI(os.Args[1:], os.Stdout, os.Stderr); handled {
		os.Exit(code)
	}

	interval := flag.Duration("interval", 1*time.Second, "Telemetry refresh interval")
	demo := flag.Bool("demo", false, "Force simulated Pi 5 telemetry")
	demoWarn := flag.Bool("demo-warn", false, "Simulate 3A PSU cap and historical throttle warnings in demo mode")
	jsonOut := flag.Bool("json", false, "Print a single telemetry snapshot as JSON and exit")
	logPath := flag.String("log", "", "Stream telemetry snapshots to a CSV file")
	noUpdateCheck := flag.Bool("no-update-check", false, "Disable startup update check")
	flag.Parse()

	refresh := *interval
	if refresh < 100*time.Millisecond {
		fmt.Fprintf(os.Stderr, "Warning: --interval %v is below minimum 100ms; clamping to 100ms\n", refresh)
		refresh = 100 * time.Millisecond
	}

	reader := NewHardwareReader(*demo)
	reader.DemoWarn = *demoWarn
	if *jsonOut {
		snap, err := reader.Read()
		if err != nil {
			fmt.Fprintf(os.Stderr, "Error reading telemetry: %s\n", formatHardwareErr(err))
			os.Exit(1)
		}
		out, err := snapshotJSON(snap)
		if err != nil {
			fmt.Fprintf(os.Stderr, "Error encoding JSON: %v\n", err)
			os.Exit(1)
		}
		fmt.Println(string(out))
		return
	}

	var logger *csvLogger
	if *logPath != "" {
		var err error
		logger, err = newCSVLogger(*logPath)
		if err != nil {
			fmt.Fprintf(os.Stderr, "Error opening CSV log %q: %v\n", *logPath, err)
			os.Exit(1)
		}
		defer logger.Close()
	}

	stress := &stressRunner{}
	defer stress.Stop()

	var restoreOnce sync.Once
	restoreOnExit := func() {
		restoreOnce.Do(func() {
			fanMode, _ := reader.FanState()
			if reader.IsPi5 && !reader.DemoMode && (reader.FanTouched() || fanMode == "MANUAL") && !reader.KeepManualOnExit() {
				if err := reader.SetFan("AUTO", 0); err != nil {
					fmt.Fprintf(os.Stderr, "Warning: failed to restore AUTO fan mode: %v\n", err)
				}
			}
			switch reader.GovExitMode() {
			case "keep":
			case "ondemand":
				if reader.IsPi5 && !reader.DemoMode {
					if err := reader.SetGovernor("ondemand"); err != nil {
						fmt.Fprintf(os.Stderr, "Warning: failed to set ondemand governor: %v\n", err)
					}
				}
			default:
				if govMod, initGov, curGov := reader.GovernorModified(); reader.IsPi5 && !reader.DemoMode && govMod {
					if initGov != "" && initGov != curGov {
						if err := reader.RestoreGovernor(); err != nil {
							fmt.Fprintf(os.Stderr, "Warning: failed to restore %s governor: %v\n", initGov, err)
						}
					} else if def := reader.DefaultGovernor(); def != "" {
						if err := reader.SetGovernor(def); err != nil {
							fmt.Fprintf(os.Stderr, "Warning: failed to reset %s governor: %v\n", def, err)
						}
					}
				}
			}
		})
	}
	defer func() {
		if r := recover(); r != nil {
			reader.SetKeepManualOnExit(false)
			reader.SetGovExitMode("restore")
			restoreOnExit()
			panic(r)
		}
		restoreOnExit()
	}()

	p := tea.NewProgram(
		model{
			reader:         reader,
			stress:         stress,
			logger:         logger,
			interval:       refresh,
			sessionStart:   time.Now(),
			sortByWatts:    true,
			showDemoNotice: !reader.IsPi5,
			noUpdateCheck:  *noUpdateCheck || updateCheckDisabledByEnv(),
		},
		tea.WithAltScreen(),
	)

	sigCh := make(chan os.Signal, 1)
	signal.Notify(sigCh, syscall.SIGINT, syscall.SIGTERM, syscall.SIGHUP)
	defer signal.Stop(sigCh)
	go func() {
		if _, ok := <-sigCh; ok {
			stress.Stop()
			reader.SetKeepManualOnExit(false)
			reader.SetGovExitMode("restore")
			restoreOnExit()
			p.Quit()
		}
	}()

	if _, err := p.Run(); err != nil {
		fmt.Fprintf(os.Stderr, "Error running TUI: %v\n", err)
		os.Exit(1)
	}
}
