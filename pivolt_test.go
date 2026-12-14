package main

import (
	"bytes"
	"encoding/csv"
	"encoding/json"
	"errors"
	"fmt"
	"math"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	tea "github.com/charmbracelet/bubbletea"
	"github.com/charmbracelet/x/ansi"
)

func demoModel(w, h int) model {
	reader := &HardwareReader{
		IsPi5:        true,
		BoardModel:   "Raspberry Pi 5 Model B Rev 1.0",
		DemoMode:     true,
		InitialGov:   "schedutil",
		CurrentGov:   "schedutil",
		DemoGov:      "schedutil",
		FanMode:      "AUTO",
		ManualPWMPct: 45,
		CurveSteps:   readPi5ThermalCurve(),
		StartTime:    time.Now().Add(-42 * time.Second),
	}
	snap := reader.readSimulated("AUTO", 45)

	now := time.Now()
	samples := make([]TimedSample, 0, 40)
	for i := 0; i < 40; i++ {
		samples = append(samples, TimedSample{
			Timestamp: now.Add(time.Duration(i-40) * time.Second),
			Watts:     5.0 + float64(i%7)*0.4,
		})
	}

	return model{
		reader:         reader,
		interval:       500 * time.Millisecond,
		snap:           snap,
		hasSnap:        true,
		samples60s:     samples,
		sessionPeakW:   9.1,
		sessionSumW:    5.3 * 40,
		sessionSamples: 40,
		sessionEnergyW: 1.2,
		sessionStart:   time.Now().Add(-42 * time.Second),
		sortByWatts:    true,
		tickCount:      3,
		width:          w,
		height:         h,
	}
}

var viewSizes = [][2]int{
	{80, 24}, {81, 25}, {90, 30}, {99, 24},
	{100, 24}, {116, 26}, {120, 40}, {128, 32},
	{140, 40}, {160, 24}, {160, 50}, {200, 60}, {240, 70}, {80, 40},
}

func TestViewFillsTerminalExactly(t *testing.T) {
	for _, sz := range viewSizes {
		w, h := sz[0], sz[1]
		out := demoModel(w, h).View()
		lines := strings.Split(out, "\n")
		if len(lines) != h {
			t.Errorf("%dx%d: got %d lines, want %d", w, h, len(lines), h)
			continue
		}
		for i, line := range lines {
			if got := ansi.StringWidth(line); got != w {
				t.Errorf("%dx%d: line %d width %d, want %d: %q", w, h, i+1, got, w, ansi.Strip(line))
			}
		}
		tail := lines
		if len(tail) > 3 {
			tail = tail[len(tail)-3:]
		}
		if !strings.Contains(strings.ToLower(ansi.Strip(strings.Join(tail, "\n"))), "quit") {
			t.Errorf("%dx%d: footer missing from view tail: %q", w, h, ansi.Strip(strings.Join(tail, "\n")))
		}
	}
}

func TestViewNeverScrollsContentOffScreen(t *testing.T) {
	for _, sz := range viewSizes {
		w, h := sz[0], sz[1]
		plain := ansi.Strip(demoModel(w, h).View())
		if strings.Contains(plain, "Terminal size too small") {
			t.Errorf("%dx%d: fell back to the too-small notice", w, h)
		}
	}
}

func TestViewShowsKeyInfo(t *testing.T) {
	for _, sz := range [][2]int{{80, 24}, {100, 24}, {116, 26}, {140, 40}, {200, 60}} {
		plain := ansi.Strip(demoModel(sz[0], sz[1]).View())
		for _, want := range []string{"CPU", "FAN", "POWER", "RAILS"} {
			if !strings.Contains(plain, want) {
				t.Errorf("%dx%d: missing %q in view", sz[0], sz[1], want)
			}
		}
	}
}

func TestViewTooSmallNotice(t *testing.T) {
	for _, sz := range [][2]int{{79, 24}, {80, 23}, {60, 18}, {30, 8}} {
		w, h := sz[0], sz[1]
		out := demoModel(w, h).View()
		plain := ansi.Strip(out)
		if !strings.Contains(plain, "Terminal size too small:") {
			t.Errorf("%dx%d: missing btop-style heading:\n%s", w, h, plain)
		}
		if !strings.Contains(plain, "Needed for current config:") {
			t.Errorf("%dx%d: missing requirement line:\n%s", w, h, plain)
		}
		if strings.Contains(plain, "PMIC POWER RAILS") {
			t.Errorf("%dx%d: small terminal should not render the dashboard", w, h)
		}
		lines := strings.Split(out, "\n")
		if len(lines) != h {
			t.Errorf("%dx%d: notice height %d, want %d", w, h, len(lines), h)
		}
		for _, line := range lines {
			if got := ansi.StringWidth(line); got != w {
				t.Errorf("%dx%d: notice line width %d, want %d", w, h, got, w)
			}
		}
	}
}

func TestViewTooSmallNoticeFitsTinyTerminals(t *testing.T) {
	for _, sz := range [][2]int{{20, 5}, {10, 3}, {1, 1}} {
		w, h := sz[0], sz[1]
		lines := strings.Split(demoModel(w, h).View(), "\n")
		if len(lines) != h {
			t.Errorf("%dx%d: notice height %d, want %d", w, h, len(lines), h)
		}
		for _, line := range lines {
			if got := ansi.StringWidth(line); got > w {
				t.Errorf("%dx%d: notice line width %d exceeds terminal", w, h, got)
			}
		}
	}
}

func TestViewSizeNoticeReportsCurrentAndRequired(t *testing.T) {
	plain := ansi.Strip(demoModel(79, 24).View())
	for _, want := range []string{
		"Width = 79 Height = 24",
		"Width = 80 Height = 24",
	} {
		if !strings.Contains(plain, want) {
			t.Errorf("missing %q in notice:\n%s", want, plain)
		}
	}
}

func TestStackedLayoutIsFullBleed(t *testing.T) {
	lines := strings.Split(ansi.Strip(demoModel(80, 24).View()), "\n")
	if !strings.HasPrefix(lines[0], "╭") {
		t.Errorf("stacked layout should start with a panel border, got %q", lines[0])
	}
	last := strings.ToLower(lines[len(lines)-1])
	if !strings.Contains(last, "quit") {
		t.Errorf("footer should be the last row in the borderless stacked layout, got %q", last)
	}
	if !strings.Contains(last, "fan mode") {
		t.Errorf("compact footer should spell out \"Fan Mode\", got %q", last)
	}
	if !strings.HasPrefix(lines[len(lines)-1], "  ") {
		t.Errorf("stacked footer should have a left margin aligned with panel content, got %q", lines[len(lines)-1])
	}
	if strings.Contains(lines[1], "╭") {
		t.Errorf("stacked layout still has an outer shell: %q", lines[1])
	}
	plain := strings.Join(lines, "\n")
	if !strings.Contains(plain, "FAN CONTROL") {
		t.Errorf("stacked layout should keep the fan panel title")
	}
	corners := 0
	for _, line := range lines {
		if strings.HasPrefix(line, "╭") {
			corners++
		}
	}
	if corners != 4 {
		t.Errorf("stacked layout should keep 4 separate panels, got %d top borders", corners)
	}
	if len(lines) > 1 && strings.TrimSpace(lines[len(lines)-2]) == "" {
		t.Errorf("footer should sit directly under the panels at the minimum height")
	}
}

func TestWideLayoutFillsVeryWideTerminals(t *testing.T) {
	for _, sz := range [][2]int{{160, 50}, {200, 60}, {240, 70}} {
		out := demoModel(sz[0], sz[1]).View()
		lines := strings.Split(out, "\n")
		if len(lines) != sz[1] {
			t.Errorf("%dx%d: %d lines", sz[0], sz[1], len(lines))
		}
		for _, line := range lines {
			if got := ansi.StringWidth(line); got != sz[0] {
				t.Errorf("%dx%d: line width %d, want %d", sz[0], sz[1], got, sz[0])
				break
			}
		}
	}
}

func TestViewEveryThemeFits(t *testing.T) {
	for i := range themes {
		for _, sz := range [][2]int{{80, 24}, {100, 24}, {116, 26}, {140, 40}} {
			m := demoModel(sz[0], sz[1])
			m.themeIdx = i
			lines := strings.Split(m.View(), "\n")
			if len(lines) != sz[1] {
				t.Errorf("theme %s %dx%d: %d lines", themes[i].Name, sz[0], sz[1], len(lines))
			}
			for _, line := range lines {
				if ansi.StringWidth(line) != sz[0] {
					t.Errorf("theme %s %dx%d: line width %d", themes[i].Name, sz[0], sz[1], ansi.StringWidth(line))
					break
				}
			}
		}
	}
}

func TestLogoIsBoldWordmark(t *testing.T) {
	rows, width := buildLogoRows(0, themes[0])
	if len(rows) != 4 {
		t.Fatalf("logo has %d rows, want 4", len(rows))
	}
	baseW := ansi.StringWidth(rows[0])
	if baseW != 42 {
		t.Errorf("logo base width %d, want 42", baseW)
	}
	for i := 0; i < len(rows); i++ {
		if got := ansi.StringWidth(rows[i]); got != baseW {
			t.Errorf("logo row %d width %d, want %d", i, got, baseW)
		}
	}
	if width != baseW {
		t.Errorf("logo width %d, want %d", width, baseW)
	}
}

func TestHeaderPlacesVersionOnMetaLine(t *testing.T) {
	m := demoModel(120, 30)
	m.snap.IsDemo = false
	hdr := ansi.Strip(m.headerContent(70, 5, themes[0]))
	lines := strings.Split(hdr, "\n")
	if len(lines) < 5 {
		t.Fatalf("expected at least 5 header lines, got %d", len(lines))
	}
	if strings.Contains(lines[3], appVersion) {
		t.Errorf("logo row 4 should not contain version: %q", lines[3])
	}
	if !strings.Contains(lines[4], "picogeeks.com") || !strings.Contains(lines[4], appVersion) {
		t.Errorf("meta row should contain both attribution and version: %q", lines[4])
	}
	if !strings.Contains(lines[4], "picogeeks.com  ") {
		t.Errorf("version should be spaced away from picogeeks.com: %q", lines[4])
	}
}

func TestHeaderBadgesHideMetaWithoutShiftingDivider(t *testing.T) {
	m := demoModel(120, 30)
	m.snap.IsDemo = false
	baseLines := strings.Split(ansi.Strip(m.headerContent(70, 5, themes[0])), "\n")
	baseSep := strings.Index(baseLines[0], "│")
	if baseSep < 0 {
		t.Fatalf("expected divider in header line %q", baseLines[0])
	}

	m.snap.CPUGovernor = "performance"
	m.govToastExp = time.Now().Add(5 * time.Second)
	badgeLines := strings.Split(ansi.Strip(m.headerContent(70, 5, themes[0])), "\n")
	badgeSep := strings.Index(badgeLines[0], "│")
	if badgeSep != baseSep {
		t.Errorf("divider shifted from %d to %d when governor badge appeared", baseSep, badgeSep)
	}
	if strings.Contains(badgeLines[4], "picogeeks.com") {
		t.Errorf("attribution should be hidden when badges are active: %q", badgeLines[4])
	}
	if !strings.Contains(badgeLines[4], "GOV: performance") || !strings.Contains(badgeLines[4], appVersion) {
		t.Errorf("badge row should show governor badge and version: %q", badgeLines[4])
	}

	m.govToastExp = time.Time{}
	m.stress = &stressRunner{active: true}
	stressLines := strings.Split(ansi.Strip(m.headerContent(70, 5, themes[0])), "\n")
	stressSep := strings.Index(stressLines[0], "│")
	if stressSep != baseSep {
		t.Errorf("divider shifted from %d to %d when stress badge appeared", baseSep, stressSep)
	}
	if strings.Contains(stressLines[4], "picogeeks.com") {
		t.Errorf("attribution should be hidden when stress badge is active: %q", stressLines[4])
	}
	if !strings.Contains(stressLines[4], "STRESS TEST") || !strings.Contains(stressLines[4], appVersion) {
		t.Errorf("badge row should show stress badge and version: %q", stressLines[4])
	}
}

func TestWideHeaderFitsAcrossWidths(t *testing.T) {
	for w := 100; w <= 160; w += 2 {
		for _, h := range []int{24, 26, 40} {
			lines := strings.Split(demoModel(w, h).View(), "\n")
			if len(lines) != h {
				t.Errorf("%dx%d: %d lines", w, h, len(lines))
				continue
			}
			for _, line := range lines {
				if got := ansi.StringWidth(line); got != w {
					t.Errorf("%dx%d: line width %d", w, h, got)
					break
				}
			}
		}
	}
}

func TestInlineVitalsPutHealthLast(t *testing.T) {
	line := ansi.Strip(demoModel(80, 24).vitalsInline(74, themes[0]))
	cpu := strings.Index(line, "CPU")
	health := strings.Index(line, "HEALTHY")
	if cpu < 0 || health < 0 {
		t.Fatalf("inline vitals missing expected labels: %q", line)
	}
	if health < cpu {
		t.Errorf("health status should come last in the compact header, got %q", line)
	}
}

func TestStackedPanelsDropTitleGap(t *testing.T) {
	// The stacked layout spends its rows on data: no blank spacer under any
	// panel title.
	lines := strings.Split(ansi.Strip(demoModel(80, 24).View()), "\n")
	for _, title := range []string{"FAN CONTROL", "POWER CONSUMPTION", "PMIC POWER RAILS"} {
		found := false
		for i, line := range lines {
			if !strings.Contains(line, title) {
				continue
			}
			found = true
			if i+1 < len(lines) {
				inner := strings.TrimSpace(strings.ReplaceAll(lines[i+1], "│", ""))
				if inner == "" {
					t.Errorf("%s should not have a blank row underneath it", title)
				}
			}
			break
		}
		if !found {
			t.Errorf("%s title not found", title)
		}
	}
}

func TestMetaLineUsesOutlineHeart(t *testing.T) {
	got := ansi.Strip(demoModel(80, 24).metaLine(themes[0]))
	if !strings.Contains(got, "♡") {
		t.Errorf("meta line should use the outline heart, got %q", got)
	}
	if strings.Contains(got, "❤") {
		t.Errorf("meta line should not use the filled heart, got %q", got)
	}
}

func TestParseADC(t *testing.T) {
	raw := `
  VDD_CORE_A current(7)=2.50000000A
  VDD_CORE_V volt(15)=0.85000000V
  DDR_VDD2_A current(1)=0.40000000A
  DDR_VDD2_V volt(9)=1.10000000V
  EXT5V_V volt(24)=5.08000000V
`
	rails, ext5v := parseADC(raw)
	if math.Abs(ext5v-5.08) > 1e-6 {
		t.Fatalf("ext5v = %v, want 5.08", ext5v)
	}
	if len(rails) != 2 {
		t.Fatalf("got %d rails, want 2", len(rails))
	}
	found := map[string]RailReading{}
	for _, r := range rails {
		found[r.Name] = r
	}
	core, ok := found["VDD_CORE"]
	if !ok {
		t.Fatal("missing VDD_CORE rail")
	}
	if core.Label != "CPU & GPU" || math.Abs(core.Watts()-2.125) > 1e-6 {
		t.Errorf("unexpected VDD_CORE reading: %+v", core)
	}
}

func TestParseTemp(t *testing.T) {
	if v, ok := parseTemp("temp=54.3'C\n", nil); !ok || math.Abs(v-54.3) > 1e-6 {
		t.Errorf("valid temp: got (%v, %v), want (54.3, true)", v, ok)
	}
	if _, ok := parseTemp("invalid", nil); ok {
		t.Error("expected malformed output to return ok=false")
	}
	if _, ok := parseTemp("temp=54.3'C", errors.New("boom")); ok {
		t.Error("expected error to return ok=false")
	}
}

func TestDecodeHealth(t *testing.T) {
	th := themes[0]

	s, c := decodeHealth(0, th)
	if !strings.Contains(s, "HEALTHY") || c != th.Green {
		t.Errorf("0: got (%q, %v)", s, c)
	}
	if rendered := ansi.Strip(renderHealth(0, th)); strings.Contains(rendered, "0x") {
		t.Errorf("0: did not expect hex suffix in healthy state, got %q", rendered)
	}

	s, c = decodeHealth(0x1|0x8, th)
	if !strings.Contains(s, "UNDERVOLT") || !strings.Contains(s, "SOFT TEMP") || c != th.Red {
		t.Errorf("0x9: got (%q, %v)", s, c)
	}
	if rendered := ansi.Strip(renderHealth(0x1|0x8, th)); !strings.Contains(rendered, "(0x9)") {
		t.Errorf("0x9: expected (0x9) suffix, got %q", rendered)
	}

	s, c = decodeHealth(0x4|0x40000, th)
	if !strings.Contains(s, "THROTTLED") || strings.Contains(s, "PAST THROTTLED") || c != th.Red {
		t.Errorf("0x40004: got (%q, %v)", s, c)
	}
	if rendered := ansi.Strip(renderHealth(0x4|0x40000, th)); !strings.Contains(rendered, "(0x40004)") {
		t.Errorf("0x40004: expected (0x40004) suffix, got %q", rendered)
	}

	s, c = decodeHealth(0x4|0x10000, th)
	if !strings.Contains(s, "THROTTLED") || !strings.Contains(s, "PAST UNDERVOLT") || c != th.Red {
		t.Errorf("0x10004: got (%q, %v)", s, c)
	}
	if rendered := ansi.Strip(renderHealth(0x4|0x10000, th)); !strings.Contains(rendered, "(0x10004)") {
		t.Errorf("0x10004: expected (0x10004) suffix, got %q", rendered)
	}

	s, c = decodeHealth(0x50000, th)
	if !strings.Contains(s, "PAST UNDERVOLT") || !strings.Contains(s, "PAST THROTTLED") || c != th.Yellow {
		t.Errorf("0x50000: got (%q, %v)", s, c)
	}
	if rendered := ansi.Strip(renderHealth(0x50000, th)); !strings.Contains(rendered, "(0x50000)") {
		t.Errorf("0x50000: expected (0x50000) suffix, got %q", rendered)
	}

	s, c = decodeHealth(0x100000, th)
	if s != "PAST EVENT" || c != th.Yellow {
		t.Errorf("0x100000: got (%q, %v)", s, c)
	}
	if rendered := ansi.Strip(renderHealth(0x100000, th)); !strings.Contains(rendered, "(0x100000)") {
		t.Errorf("0x100000: expected (0x100000) suffix, got %q", rendered)
	}
}

func TestUSBPDMaxCurrent(t *testing.T) {
	if got := parseUSBPDMaxCurrent([]byte{0x00, 0x00, 0x13, 0x88}); got != 5000 {
		t.Errorf("parseUSBPDMaxCurrent(5000) = %d, want 5000", got)
	}
	if got := parseUSBPDMaxCurrent([]byte{0x00, 0x00, 0x0b, 0xb8}); got != 3000 {
		t.Errorf("parseUSBPDMaxCurrent(3000) = %d, want 3000", got)
	}
	if got := parseUSBPDMaxCurrent([]byte{0x01, 0x02}); got != 0 {
		t.Errorf("parseUSBPDMaxCurrent(short) = %d, want 0", got)
	}

	th := themes[0]
	if got := ansi.Strip(renderExt5V("", 5.12, 5000, th)); got != "5.12V (5A PD)" {
		t.Errorf("5000mA: got %q, want %q", got, "5.12V (5A PD)")
	}
	if got := ansi.Strip(renderExt5V("", 5.05, 3000, th)); got != "5.05V (⚠ 3A Cap)" {
		t.Errorf("3000mA: got %q, want %q", got, "5.05V (⚠ 3A Cap)")
	}
	if got := ansi.Strip(renderExt5V("5V ", 5.05, 0, th)); got != "5V 5.05V" {
		t.Errorf("0mA: got %q, want %q", got, "5V 5.05V")
	}

	r := &HardwareReader{DemoMode: true, DemoWarn: true, CurveSteps: readPi5ThermalCurve(), StartTime: time.Now()}
	warnSnap := r.readSimulated("AUTO", 0)
	if warnSnap.MaxCurrentMA != 3000 || warnSnap.ThrottledRaw != 0x50000 {
		t.Errorf("DemoWarn snapshot = (MaxCurrentMA=%d, ThrottledRaw=0x%x), want (3000, 0x50000)",
			warnSnap.MaxCurrentMA, warnSnap.ThrottledRaw)
	}
}

func TestClockParsingAndFormatting(t *testing.T) {
	if got := parseCPUFreqKHz("2400000\n"); got != 2_400_000_000 {
		t.Errorf("parseCPUFreqKHz(2400000) = %d, want 2400000000", got)
	}
	if got := parseCPUFreqKHz("bad"); got != 0 {
		t.Errorf("parseCPUFreqKHz(bad) = %d, want 0", got)
	}

	if got := parseClockHz("frequency(46)=910000000\n"); got != 910_000_000 {
		t.Errorf("parseClockHz = %d, want 910000000", got)
	}
	if got := parseClockHz("invalid"); got != 0 {
		t.Errorf("parseClockHz(invalid) = %d, want 0", got)
	}

	if got := formatFreqHz(2_400_000_000); got != "2.40 GHz" {
		t.Errorf("formatFreqHz(2.4G) = %q, want %q", got, "2.40 GHz")
	}
	if got := formatFreqHz(910_000_000); got != "910 MHz" {
		t.Errorf("formatFreqHz(910M) = %q, want %q", got, "910 MHz")
	}
	if got := formatFreqHz(0); got != "" {
		t.Errorf("formatFreqHz(0) = %q, want empty", got)
	}

	m := demoModel(120, 40)
	m.snap.ARMFreqHz = 2_400_000_000
	m.snap.V3DFreqHz = 910_000_000
	col := ansi.Strip(strings.Join(m.vitalsColumn(46, themes[0]), "\n"))
	if !strings.Contains(col, "CPU 2.40GHz (ARM)") || !strings.Contains(col, "GPU 910MHz (V3D)") {
		t.Errorf("vitalsColumn missing CPU (ARM) / GPU (V3D) clocks: %q", col)
	}

	view120 := ansi.Strip(m.View())
	if !strings.Contains(view120, "2.40GHz") || !strings.Contains(view120, "910MHz") {
		t.Errorf("120x40 View() missing ARM/V3D clocks")
	}

	mWide := demoModel(160, 40)
	mWide.snap.ARMFreqHz = 2_400_000_000
	mWide.snap.V3DFreqHz = 910_000_000
	view160 := ansi.Strip(mWide.View())
	if !strings.Contains(view160, "2.40G") || !strings.Contains(view160, "910M") {
		t.Errorf("160x40 View() missing ARM/V3D clocks:\n%s", view160)
	}
}

func TestNVMeAndPCIeVisibility(t *testing.T) {
	if temp, ok := parseHwmonTempMilliC("45200\n"); !ok || temp != 45.2 {
		t.Errorf("parseHwmonTempMilliC = (%v, %v), want (45.2, true)", temp, ok)
	}
	if _, ok := parseHwmonTempMilliC("bad"); ok {
		t.Error("parseHwmonTempMilliC(bad) should fail")
	}

	if got := parsePCIeGen("8.0 GT/s PCIe\n"); got != "Gen 3" {
		t.Errorf("parsePCIeGen(8.0) = %q, want Gen 3", got)
	}
	if got := parsePCIeGen("5.0 GT/s PCIe\n"); got != "Gen 2" {
		t.Errorf("parsePCIeGen(5.0) = %q, want Gen 2", got)
	}
	if got := parsePCIeGen("unknown"); got != "" {
		t.Errorf("parsePCIeGen(unknown) = %q, want empty", got)
	}

	m := demoModel(160, 40)
	m.snap.NVMeTemp = 58.4
	m.snap.NVMeTempOK = true
	m.snap.PCIeGen = "Gen 3"
	col := ansi.Strip(strings.Join(m.vitalsColumn(42, themes[0]), "\n"))
	if !strings.Contains(col, "Gen 3") || !strings.Contains(col, "NVMe 58.4°C") {
		t.Errorf("vitalsColumn missing NVMe/PCIe info: %q", col)
	}
	narrowCol := ansi.Strip(strings.Join(m.vitalsColumn(22, themes[0]), "\n"))
	if !strings.Contains(narrowCol, "N58°") {
		t.Errorf("narrow vitalsColumn missing compact NVMe temp N58°: %q", narrowCol)
	}
	view := ansi.Strip(m.View())
	if !strings.Contains(view, "Gen 3") || !strings.Contains(view, "NVMe") {
		t.Errorf("View() missing NVMe/PCIe info")
	}
}

func TestStressToggleAndBadge(t *testing.T) {
	m := demoModel(120, 40)
	m.stress = &stressRunner{}
	defer m.stress.Stop()

	next, _ := m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'b'}})
	m = next.(model)
	if !m.stress.Active() {
		t.Fatal("expected stress to be active after pressing 'b'")
	}
	badges := ansi.Strip(strings.Join(m.badgePills(themes[0]), " "))
	if !strings.Contains(badges, "STRESS TEST") {
		t.Errorf("expected STRESS TEST badge pill, got %q", badges)
	}
	footer := ansi.Strip(renderFooter(76, true, false, "schedutil", "ondemand", themes[0]))
	if !strings.Contains(footer, "Stress Test") {
		t.Errorf("expected Stress Test button in small-screen footer, got %q", footer)
	}

	next, _ = m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'q'}})
	m = next.(model)
	if m.stress.Active() {
		t.Error("expected stress to stop on quit")
	}
}

func TestSnapshotJSON(t *testing.T) {
	m := demoModel(120, 40)
	data, err := snapshotJSON(m.snap)
	if err != nil {
		t.Fatalf("snapshotJSON failed: %v", err)
	}
	var parsed map[string]any
	if err := json.Unmarshal(data, &parsed); err != nil {
		t.Fatalf("invalid JSON: %v", err)
	}
	if _, ok := parsed["total_watts"]; !ok {
		t.Errorf("missing total_watts in JSON: %s", string(data))
	}
	if _, ok := parsed["rails"]; !ok {
		t.Errorf("missing rails in JSON: %s", string(data))
	}
}

func TestCSVLogger(t *testing.T) {
	path := filepath.Join(t.TempDir(), "telemetry.csv")
	logger, err := newCSVLogger(path)
	if err != nil {
		t.Fatalf("newCSVLogger failed: %v", err)
	}
	m := demoModel(120, 40)
	if err := logger.Write(m.snap); err != nil {
		t.Fatalf("Write failed: %v", err)
	}
	if err := logger.Close(); err != nil {
		t.Fatalf("Close failed: %v", err)
	}

	f, err := os.Open(path)
	if err != nil {
		t.Fatalf("Open CSV failed: %v", err)
	}
	defer f.Close()
	rows, err := csv.NewReader(f).ReadAll()
	if err != nil {
		t.Fatalf("ReadAll CSV failed: %v", err)
	}
	if len(rows) != 2 {
		t.Fatalf("expected 2 CSV rows (header + 1 sample), got %d", len(rows))
	}
	if rows[0][0] != "timestamp" || rows[0][1] != "total_watts" {
		t.Errorf("unexpected CSV header: %v", rows[0][:4])
	}
}

func TestGovernorSwitcher(t *testing.T) {
	govs := parseAvailableGovernors("conservative ondemand userspace powersave performance schedutil\n")
	want := []string{"ondemand", "schedutil", "powersave", "performance"}
	if len(govs) != len(want) {
		t.Fatalf("parseAvailableGovernors = %v, want %v", govs, want)
	}
	for i := range want {
		if govs[i] != want[i] {
			t.Errorf("govs[%d] = %q, want %q", i, govs[i], want[i])
		}
	}

	if got := nextGovernor("ondemand", govs); got != "schedutil" {
		t.Errorf("next after ondemand = %q, want schedutil", got)
	}
	if got := nextGovernor("schedutil", govs); got != "powersave" {
		t.Errorf("next after schedutil = %q, want powersave", got)
	}
	if got := nextGovernor("performance", govs); got != "ondemand" {
		t.Errorf("next after performance = %q, want ondemand", got)
	}

	m := demoModel(140, 40)
	m.reader.DemoGov = "schedutil"
	next, cmd := m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'g'}})
	if cmd == nil {
		t.Fatal("expected cycleGovCmd on pressing 'g'")
	}
	msg := cmd()
	m = next.(model)
	next, _ = m.Update(msg)
	m = next.(model)
	if m.snap.CPUGovernor != "powersave" {
		t.Errorf("CPUGovernor after 'g' = %q, want powersave", m.snap.CPUGovernor)
	}

	footer := ansi.Strip(renderFooter(160, true, false, m.snap.CPUGovernor, "ondemand", themes[0]))
	if !strings.Contains(footer, "Gov: powersave") {
		t.Errorf("expected 'Gov: powersave' in footer, got %q", footer)
	}
	defaultFooter := ansi.Strip(renderFooter(180, true, false, "ondemand", "ondemand", themes[0]))
	if !strings.Contains(defaultFooter, "Gov: ondemand (default)") {
		t.Errorf("expected 'Gov: ondemand (default)' in wide footer, got %q", defaultFooter)
	}

	next, cmd = m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'q'}})
	m = next.(model)
	if !m.showQuitConfirm || cmd != nil {
		t.Fatalf("expected quit confirm dialog when governor modified, got showQuitConfirm=%v", m.showQuitConfirm)
	}
	view := ansi.Strip(m.View())
	if !strings.Contains(view, "Non-Default CPU Governor Active") || !strings.Contains(view, "powersave") || !strings.Contains(view, "ondemand") {
		t.Errorf("expected 'Non-Default CPU Governor Active', 'powersave', and 'ondemand' option in View()")
	}

	// Non-demo Pi 5 starting already on a non-default governor (e.g. schedutil) should still prompt.
	piReader := &HardwareReader{
		IsPi5:      true,
		AvailGovs:  []string{"ondemand", "schedutil", "powersave", "performance"},
		InitialGov: "schedutil",
		CurrentGov: "schedutil",
	}
	if mod, _, cur := piReader.GovernorModified(); !mod || cur != "schedutil" {
		t.Errorf("expected GovernorModified=true when starting on non-default schedutil, got (%v, %q)", mod, cur)
	}
	box := ansi.Strip(renderQuitConfirmBox(120, false, 0, true, "schedutil", "schedutil", true, themes[0]))
	if strings.Contains(box, "[O]") {
		t.Errorf("did not expect duplicate [O] option when [A] already resets to ondemand, got:\n%s", box)
	}

	// Dirty startup (performance) recovered to ondemand should not prompt on exit.
	dirtyPi := &HardwareReader{
		IsPi5:      true,
		AvailGovs:  []string{"ondemand", "schedutil", "powersave", "performance"},
		InitialGov: "performance",
		CurrentGov: "ondemand",
		govTouched: true,
	}
	if mod, _, _ := dirtyPi.GovernorModified(); mod {
		t.Error("expected GovernorModified=false when recovered from performance back to ondemand")
	}

	next, cmd = m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'o'}})
	m = next.(model)
	if cmd == nil || m.reader.GovExitMode() != "ondemand" {
		t.Errorf("expected GovExitMode='ondemand' and quit cmd on 'o', got mode=%q", m.reader.GovExitMode())
	}

	m.showQuitConfirm = true
	next, cmd = m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'k'}})
	m = next.(model)
	if cmd == nil || m.reader.GovExitMode() != "keep" {
		t.Errorf("expected GovExitMode='keep' and quit cmd on 'k'")
	}

	if err := m.reader.RestoreGovernor(); err != nil {
		t.Fatalf("RestoreGovernor failed: %v", err)
	}
	if mod, _, _ := m.reader.GovernorModified(); mod {
		t.Error("expected GovernorModified=false after RestoreGovernor")
	}
}

func TestCalc60sStats(t *testing.T) {
	m := model{}
	peak, avg, energy, hist := m.calc60sStats()
	if peak != 0 || avg != 0 || energy != 0 || hist != nil {
		t.Fatalf("empty stats should all be zero, got %v %v %v %v", peak, avg, energy, hist)
	}

	t0 := time.Now()
	m.samples60s = []TimedSample{
		{Timestamp: t0, Watts: 4.0},
		{Timestamp: t0.Add(3600 * time.Millisecond), Watts: 6.0},
		{Timestamp: t0.Add(7200 * time.Millisecond), Watts: 5.0},
	}
	peak, avg, energy, hist = m.calc60sStats()
	if peak != 6.0 || math.Abs(avg-5.0) > 1e-6 || len(hist) != 3 {
		t.Errorf("got peak=%v avg=%v len=%d", peak, avg, len(hist))
	}
	wantEnergy := 6.0*0.001 + 5.0*0.001
	if math.Abs(energy-wantEnergy) > 1e-9 {
		t.Errorf("energy = %v, want %v", energy, wantEnergy)
	}
}

func TestUpdateKeybindingsAndFanHints(t *testing.T) {
	m := demoModel(120, 40)

	// Toggle pause
	next, _ := m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'p'}})
	m = next.(model)
	if !m.paused {
		t.Error("expected paused=true after pressing p")
	}

	// Toggle sort
	next, _ = m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'s'}})
	m = next.(model)
	if m.sortByWatts {
		t.Error("expected sortByWatts=false after pressing s")
	}

	// Cycle theme
	next, _ = m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'t'}})
	m = next.(model)
	if m.themeIdx != 1 {
		t.Errorf("themeIdx = %d, want 1", m.themeIdx)
	}

	// Pressing '+' in AUTO mode should surface a helpful hint
	next, cmd := m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'+'}})
	m = next.(model)
	if cmd != nil {
		t.Error("did not expect a fan command in AUTO mode")
	}
	if !strings.Contains(m.fanErr, "MANUAL") {
		t.Errorf("expected MANUAL hint in fanErr, got %q", m.fanErr)
	}

	// Switch to MANUAL via 'm' and execute the returned tea.Cmd
	next, cmd = m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'m'}})
	m = next.(model)
	if cmd == nil {
		t.Fatal("expected setFanCmd when pressing m")
	}
	next, _ = m.Update(cmd())
	m = next.(model)
	if m.snap.FanMode != "MANUAL" || m.fanErr != "" {
		t.Errorf("expected MANUAL mode with cleared fanErr, got mode=%q err=%q", m.snap.FanMode, m.fanErr)
	}

	// Reset session stats
	next, _ = m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'r'}})
	m = next.(model)
	if m.sessionPeakW != 0 || m.sessionSamples != 0 || len(m.samples60s) != 0 || len(m.trendHistory) != 0 {
		t.Error("expected session stats to reset after pressing r")
	}
}

func TestVitalColorHelpers(t *testing.T) {
	th := themes[0]
	if cpuTempColor(50, th) != th.Green || cpuTempColor(65, th) != th.Yellow || cpuTempColor(80, th) != th.Red {
		t.Error("unexpected cpuTempColor thresholds")
	}
	if ext5VColor(5.05, th) != th.Green || ext5VColor(4.90, th) != th.Yellow || ext5VColor(4.70, th) != th.Red {
		t.Error("unexpected ext5VColor thresholds")
	}
}

func TestNoPWMFanDetected(t *testing.T) {
	m := demoModel(120, 40)
	m.reader.DemoMode = false
	m.reader.FanPWMPath = ""
	m.snap.HasFanPWM = false

	plain := ansi.Strip(m.fanContent(50, 6, themes[0]))
	if !strings.Contains(plain, "No PWM Fan detected") {
		t.Errorf("expected 'No PWM Fan detected' in fan panel, got %q", plain)
	}

	next, cmd := m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'m'}})
	m = next.(model)
	if cmd != nil {
		t.Error("did not expect setFanCmd when no PWM fan is present")
	}
	if m.fanErr != "No PWM Fan detected" {
		t.Errorf("fanErr = %q, want 'No PWM Fan detected'", m.fanErr)
	}
}

func TestUnsupportedDeviceStartupDialog(t *testing.T) {
	m := demoModel(100, 30)
	m.showDemoNotice = true

	out := m.View()
	lines := strings.Split(out, "\n")
	if len(lines) != 30 {
		t.Fatalf("dialog height = %d, want 30", len(lines))
	}
	for i, line := range lines {
		if w := ansi.StringWidth(line); w != 100 {
			t.Fatalf("dialog line %d width = %d, want 100", i+1, w)
		}
	}
	plain := ansi.Strip(out)
	for _, want := range []string{
		"Unsupported Device",
		"Raspberry Pi 5, Pi 500, and Compute Module 5",
		"Demo Mode",
	} {
		if !strings.Contains(plain, want) {
			t.Errorf("dialog missing %q:\n%s", want, plain)
		}
	}

	// Non-dismiss key should keep dialog open
	next, _ := m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'p'}})
	m = next.(model)
	if !m.showDemoNotice {
		t.Error("expected dialog to stay open on 'p'")
	}

	// Enter dismisses the dialog
	next, _ = m.Update(tea.KeyMsg{Type: tea.KeyEnter})
	m = next.(model)
	if m.showDemoNotice {
		t.Error("expected Enter to dismiss the dialog")
	}
}

func TestQuitConfirmInManualMode(t *testing.T) {
	m := demoModel(100, 30)
	_ = m.reader.SetFan("MANUAL", 75)

	// Pressing 'q' in MANUAL mode opens the confirmation dialog instead of quitting
	next, cmd := m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'q'}})
	m = next.(model)
	if !m.showQuitConfirm || cmd != nil {
		t.Fatalf("expected quit confirm dialog, got showQuitConfirm=%v cmd=%v", m.showQuitConfirm, cmd)
	}

	out := m.View()
	lines := strings.Split(out, "\n")
	if len(lines) != 30 {
		t.Fatalf("quit dialog height = %d, want 30", len(lines))
	}
	for i, line := range lines {
		if w := ansi.StringWidth(line); w != 100 {
			t.Fatalf("quit dialog line %d width = %d, want 100", i+1, w)
		}
	}
	plain := ansi.Strip(out)
	for _, want := range []string{"Manual Fan Mode Active", "75% PWM", "Restore AUTO", "Keep MANUAL"} {
		if !strings.Contains(plain, want) {
			t.Errorf("quit dialog missing %q:\n%s", want, plain)
		}
	}

	// Esc cancels and returns to dashboard
	next, cmd = m.Update(tea.KeyMsg{Type: tea.KeyEsc})
	m = next.(model)
	if m.showQuitConfirm || cmd != nil {
		t.Fatal("expected Esc to cancel quit confirm")
	}

	// Re-open and choose 'm' (Keep MANUAL)
	next, _ = m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'q'}})
	m = next.(model)
	next, cmd = m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'m'}})
	m = next.(model)
	if cmd == nil || !m.reader.KeepManualOnExit() {
		t.Errorf("expected quit cmd and KeepManualOnExit=true, got cmd=%v keep=%v", cmd != nil, m.reader.KeepManualOnExit())
	}

	// Re-open and choose 'a' (Restore AUTO)
	m.showQuitConfirm = true
	next, cmd = m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'a'}})
	m = next.(model)
	if cmd == nil || m.reader.KeepManualOnExit() {
		t.Errorf("expected quit cmd and KeepManualOnExit=false, got cmd=%v keep=%v", cmd != nil, m.reader.KeepManualOnExit())
	}
}

func TestDialogOverlaysLiveDashboard(t *testing.T) {
	m := demoModel(120, 40)
	m.showQuitConfirm = true
	plain := ansi.Strip(m.View())
	if !strings.Contains(plain, "Manual Fan Mode Active") {
		t.Error("expected quit dialog to be visible")
	}
	if !strings.Contains(plain, "PMIC POWER RAILS") {
		t.Error("expected live dashboard to remain visible behind the modal overlay")
	}
}

func TestDetectFanState(t *testing.T) {
	dir := t.TempDir()
	pwmPath := filepath.Join(dir, "pwm1")
	enablePath := filepath.Join(dir, "pwm1_enable")

	if err := os.WriteFile(enablePath, []byte("1\n"), 0644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(pwmPath, []byte("191\n"), 0644); err != nil {
		t.Fatal(err)
	}
	mode, pct, ok := detectFanState(pwmPath)
	if !ok || mode != "MANUAL" || pct != 75 {
		t.Errorf("got (%q, %d, %v), want (\"MANUAL\", 75, true)", mode, pct, ok)
	}

	if err := os.WriteFile(enablePath, []byte("2\n"), 0644); err != nil {
		t.Fatal(err)
	}
	mode, _, ok = detectFanState(pwmPath)
	if ok || mode != "AUTO" {
		t.Errorf("got (%q, %v), want (\"AUTO\", false)", mode, ok)
	}
}

func TestRestoreAutoWhenStartedInManualMode(t *testing.T) {
	dir := t.TempDir()
	pwmPath := filepath.Join(dir, "pwm1")
	enablePath := filepath.Join(dir, "pwm1_enable")
	if err := os.WriteFile(enablePath, []byte("1\n"), 0644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(pwmPath, []byte("191\n"), 0644); err != nil {
		t.Fatal(err)
	}

	mode, pct, ok := detectFanState(pwmPath)
	if !ok {
		t.Fatal("expected detectFanState to detect MANUAL mode")
	}
	reader := &HardwareReader{
		IsPi5:        true,
		FanPWMPath:   pwmPath,
		FanMode:      mode,
		ManualPWMPct: pct,
		fanTouched:   true,
	}
	m := model{reader: reader, showQuitConfirm: true}
	next, cmd := m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'a'}})
	m = next.(model)
	if cmd == nil || reader.KeepManualOnExit() {
		t.Fatalf("expected quit cmd and KeepManualOnExit=false")
	}
	if err := reader.SetFan("AUTO", 0); err != nil {
		t.Fatalf("SetFan AUTO failed: %v", err)
	}
	eb, _ := os.ReadFile(enablePath)
	if strings.TrimSpace(string(eb)) != "2" {
		t.Errorf("pwm1_enable = %q, want \"2\"", strings.TrimSpace(string(eb)))
	}
}

func TestRailVoltsAmpsToggleAndWideBoth(t *testing.T) {
	// 1. Toggle [V] on 80x24 (2-col grid) and 120x40 (single-col)
	for _, sz := range [][2]int{{80, 24}, {120, 40}} {
		m := demoModel(sz[0], sz[1])
		next, _ := m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'v'}})
		m = next.(model)
		if !m.showRailVA {
			t.Fatalf("%dx%d: expected showRailVA=true after pressing v", sz[0], sz[1])
		}
		out := m.View()
		lines := strings.Split(out, "\n")
		if len(lines) != sz[1] {
			t.Fatalf("%dx%d V/A view lines = %d, want %d", sz[0], sz[1], len(lines), sz[1])
		}
		for i, line := range lines {
			if w := ansi.StringWidth(line); w != sz[0] {
				t.Fatalf("%dx%d V/A line %d width = %d, want %d", sz[0], sz[1], i+1, w, sz[0])
			}
		}
		plain := ansi.Strip(out)
		if !strings.Contains(plain, "V ") || !strings.Contains(plain, "A ") {
			t.Errorf("%dx%d: expected V and A readings in V/A mode", sz[0], sz[1])
		}
	}

	// 2. Wide terminal (160x50) automatically shows WATTS, SHARE, VOLTS, and AMPS
	wide := ansi.Strip(demoModel(160, 50).View())
	for _, col := range []string{"WATTS", "SHARE", "VOLTS", "AMPS"} {
		if !strings.Contains(wide, col) {
			t.Errorf("160x50 wide view missing %q column header", col)
		}
	}
}

func TestBrailleSparkline(t *testing.T) {
	th := themes[0]
	empty := ansi.Strip(renderMultiRowSparkline(nil, 40, 4, th))
	lines := strings.Split(empty, "\n")
	if len(lines) != 4 {
		t.Fatalf("empty sparkline rows = %d, want 4", len(lines))
	}
	if !strings.Contains(lines[3], "0.0W ┤") {
		t.Errorf("expected Y-axis baseline on empty sparkline, got %q", lines[3])
	}

	hist := []float64{3.2, 3.8, 4.5, 6.2, 8.9, 7.4, 5.1, 4.0}
	out := ansi.Strip(renderMultiRowSparkline(hist, 50, 5, th))
	outLines := strings.Split(out, "\n")
	if len(outLines) != 5 {
		t.Fatalf("sparkline rows = %d, want 5", len(outLines))
	}
	if !strings.Contains(outLines[0], "8.9W ┤") || !strings.Contains(outLines[4], "3.2W ┤") {
		t.Errorf("expected min/max Y-axis labels (8.9W / 3.2W), got:\n%s", out)
	}
	hasBraille := false
	for _, r := range out {
		if r >= 0x2800 && r <= 0x28FF {
			hasBraille = true
			break
		}
	}
	if !hasBraille {
		t.Errorf("expected Braille graph characters, got:\n%s", out)
	}
}

func TestTrendHistoryOutlasts60sWindow(t *testing.T) {
	m := demoModel(120, 30)
	m.samples60s = nil
	m.trendHistory = nil
	start := time.Now().Add(-5 * time.Minute)
	for i := 0; i < 200; i++ {
		snap := Snapshot{
			Timestamp: start.Add(time.Duration(i) * time.Second),
			Rails:     []RailReading{{Name: "VDD_CORE", Volts: 5.0, Amps: 0.8 + float64(i%5)*0.1}},
		}
		next, _ := m.Update(snapMsg{snap: snap})
		m = next.(model)
	}
	if len(m.samples60s) > 61 {
		t.Errorf("samples60s should stay capped at 60s window, got %d", len(m.samples60s))
	}
	if len(m.trendHistory) != 200 {
		t.Errorf("trendHistory should retain 200 samples, got %d", len(m.trendHistory))
	}
}

func TestCurveLinesFollowsActualPWMDuringHysteresis(t *testing.T) {
	m := demoModel(120, 30)
	m.snap.IsDemo = false
	m.snap.HasFanPWM = true
	m.snap.FanMode = "AUTO"
	m.snap.CPUTempOK = true
	m.snap.CPUTemp = 58.0 // below 60°C trip point
	m.snap.FanPWMPct = 49 // still at 50% step (125/255) due to hysteresis

	if got := activeCurveStep(m.snap); got != 2 {
		t.Errorf("AUTO 49%% PWM at 58°C: activeCurveStep = %d, want 2 (60°C:50%%)", got)
	}

	m.snap.FanPWMPct = 29
	if got := activeCurveStep(m.snap); got != 1 {
		t.Errorf("AUTO 29%% PWM at 58°C: activeCurveStep = %d, want 1 (50°C:30%%)", got)
	}

	m.snap.FanMode = "MANUAL"
	m.snap.FanPWMPct = 50
	if got := activeCurveStep(m.snap); got != -1 {
		t.Errorf("MANUAL mode: activeCurveStep = %d, want -1", got)
	}
}

func execCLITest(args ...string) (handled bool, code int, stdout, stderr string) {
	var outBuf, errBuf bytes.Buffer
	handled, code = runCLI(args, &outBuf, &errBuf)
	return handled, code, outBuf.String(), errBuf.String()
}

func TestCLIFallbackToTUI(t *testing.T) {
	cases := [][]string{
		{},
		{"--demo"},
		{"--demo", "--demo-warn"},
		{"--demo", "--json"},
		{"--interval", "250ms", "--demo"},
		{"--log", "out.csv", "--demo"},
	}
	for _, args := range cases {
		handled, code, _, _ := execCLITest(args...)
		if handled {
			t.Errorf("args %v: expected handled=false (TUI/legacy path), got handled=true code=%d", args, code)
		}
	}
}

func TestCLISubcommandsDemo(t *testing.T) {
	cases := []struct {
		args     []string
		wantText string
	}{
		{[]string{"version"}, appVersion},
		{[]string{"--version"}, appVersion},
		{[]string{"help"}, "CLI Commands:"},
		{[]string{"help", "fan"}, "pivolt fan set"},
		{[]string{"--demo", "status"}, "Health:"},
		{[]string{"--demo", "power", "--rails"}, "Total Power:"},
		{[]string{"--demo", "rails", "--sort", "name"}, "WATTS"},
		{[]string{"--demo", "temp"}, "NVMe:"},
		{[]string{"--demo", "clock"}, "Governor:"},
		{[]string{"--demo", "health"}, "HEALTHY"},
		{[]string{"--demo", "fan"}, "Mode:"},
		{[]string{"--demo", "fan", "curve"}, "Thermal Fan Curve"},
		{[]string{"--demo", "gov"}, "Available:"},
		{[]string{"man", "--raw"}, ".TH PIVOLT 1"},
	}
	for _, tc := range cases {
		handled, code, out, errOut := execCLITest(tc.args...)
		if !handled || code != 0 {
			t.Fatalf("args %v: handled=%v code=%d stderr=%q", tc.args, handled, code, errOut)
		}
		if !strings.Contains(out, tc.wantText) {
			t.Errorf("args %v: stdout %q does not contain %q", tc.args, out, tc.wantText)
		}
	}
}

func TestCLIJSONOutputs(t *testing.T) {
	cmds := [][]string{
		{"status", "--demo", "--json"},
		{"power", "--rails", "--demo", "--json"},
		{"rails", "--demo", "--json"},
		{"temp", "--demo", "--json"},
		{"clock", "--demo", "--json"},
		{"health", "--demo", "--json"},
		{"fan", "--demo", "--json"},
		{"fan", "curve", "--demo", "--json"},
		{"gov", "--demo", "--json"},
	}
	for _, args := range cmds {
		handled, code, out, errOut := execCLITest(args...)
		if !handled || code != 0 {
			t.Fatalf("args %v: handled=%v code=%d stderr=%q", args, handled, code, errOut)
		}
		var parsed map[string]any
		if err := json.Unmarshal([]byte(out), &parsed); err != nil {
			t.Errorf("args %v: invalid JSON: %v\noutput:\n%s", args, err, out)
		}
	}
}

func TestCLIFanSetAndRestoreHint(t *testing.T) {
	// Flag after positional argument should work
	handled, code, out, errOut := execCLITest("fan", "set", "75", "--demo", "--no-color")
	if !handled || code != 0 {
		t.Fatalf("fan set 75 failed: handled=%v code=%d stderr=%q", handled, code, errOut)
	}
	if !strings.Contains(out, "MANUAL (75%)") || !strings.Contains(out, "pivolt --demo fan set auto") {
		t.Errorf("expected MANUAL (75%%) and restore hint, got:\n%s", out)
	}

	// JSON includes restore_command
	handled, code, out, _ = execCLITest("--demo", "fan", "set", "60", "--json")
	if !handled || code != 0 {
		t.Fatalf("fan set 60 --json failed: code=%d", code)
	}
	var payload struct {
		Mode           string `json:"fan_mode"`
		PWMPct         int    `json:"fan_pwm_pct"`
		RestoreCommand string `json:"restore_command"`
	}
	if err := json.Unmarshal([]byte(out), &payload); err != nil {
		t.Fatalf("invalid JSON: %v", err)
	}
	if payload.Mode != "MANUAL" || payload.PWMPct != 60 || payload.RestoreCommand != "pivolt --demo fan set auto" {
		t.Errorf("unexpected JSON payload: %+v", payload)
	}

	// Setting auto omits restore hint
	handled, code, out, _ = execCLITest("--demo", "fan", "set", "auto")
	if !handled || code != 0 || strings.Contains(out, "Restore default") {
		t.Errorf("fan set auto should succeed without restore hint, got code=%d out=%q", code, out)
	}

	// Invalid targets fail cleanly
	for _, bad := range []string{"-1", "101", "fast"} {
		handled, code, _, _ = execCLITest("--demo", "fan", "set", bad)
		if !handled || code == 0 {
			t.Errorf("fan set %q should fail, got handled=%v code=%d", bad, handled, code)
		}
	}
}

func TestCLIGovSetAndRestoreHint(t *testing.T) {
	handled, code, out, errOut := execCLITest("--demo", "gov", "set", "performance", "--no-color")
	if !handled || code != 0 {
		t.Fatalf("gov set performance failed: code=%d stderr=%q", code, errOut)
	}
	if !strings.Contains(out, "performance") || !strings.Contains(out, "pivolt --demo gov set schedutil") {
		t.Errorf("expected performance and restore hint, got:\n%s", out)
	}

	handled, code, out, _ = execCLITest("--demo", "gov", "set", "schedutil")
	if !handled || code != 0 || strings.Contains(out, "Restore default") {
		t.Errorf("gov set schedutil (default) should omit restore hint, got code=%d out=%q", code, out)
	}

	handled, code, _, _ = execCLITest("--demo", "gov", "set", "nonexistent")
	if !handled || code == 0 {
		t.Errorf("unknown governor should fail, got handled=%v code=%d", handled, code)
	}
}

func TestCLIHealthStrictExitCodes(t *testing.T) {
	handled, code, _, _ := execCLITest("--demo", "health", "--strict")
	if !handled || code != 0 {
		t.Errorf("healthy demo --strict: want code 0, got %d", code)
	}

	handled, code, _, _ = execCLITest("--demo", "--demo-warn", "health", "--strict")
	if !handled || code != 1 {
		t.Errorf("demo-warn --strict: want code 1, got %d", code)
	}
}

func TestCLILogHeadless(t *testing.T) {
	outFile := filepath.Join(t.TempDir(), "cli-log.csv")
	handled, code, _, errOut := execCLITest("--demo", "log", "--out", outFile, "--interval", "100ms", "--count", "2")
	if !handled || code != 0 {
		t.Fatalf("cli log failed: code=%d stderr=%q", code, errOut)
	}
	b, err := os.ReadFile(outFile)
	if err != nil {
		t.Fatalf("reading logged CSV: %v", err)
	}
	lines := strings.Split(strings.TrimSpace(string(b)), "\n")
	if len(lines) != 3 {
		t.Errorf("expected header + 2 sample rows (3 lines), got %d:\n%s", len(lines), string(b))
	}
}

func TestFormatHardwareErr(t *testing.T) {
	vcioErr := fmt.Errorf("vcgencmd pmic_read_adc failed: %w: Can't open device file: /dev/vcio", os.ErrPermission)
	got := formatHardwareErr(vcioErr)
	if !strings.Contains(got, "sudo") || !strings.Contains(got, "/dev/vcio") {
		t.Errorf("expected sudo and /dev/vcio hint, got %q", got)
	}

	sysErr := fmt.Errorf("open /sys/class/hwmon/hwmon0/pwm1: %w", os.ErrPermission)
	gotSys := formatHardwareErr(sysErr)
	if !strings.Contains(gotSys, "sudo") {
		t.Errorf("expected sudo hint, got %q", gotSys)
	}
}

func TestIsNewerVersion(t *testing.T) {
	tests := []struct {
		latest  string
		current string
		want    bool
	}{
		{"v0.5.1", "v0.5.0", true},
		{"v0.6.0", "v0.5.0", true},
		{"v1.0.0", "v0.9.9", true},
		{"0.6.0", "v0.5.0", true},
		{"v0.5.0", "v0.5.0-rc1", true},
		{"v0.5.0", "v0.5.0", false},
		{"v0.4.9", "v0.5.0", false},
		{"v0.5.0-rc2", "v0.5.0", false},
		{"invalid", "v0.5.0", false},
		{"v0.6.0", "dev", false},
	}
	for _, tc := range tests {
		if got := isNewerVersion(tc.latest, tc.current); got != tc.want {
			t.Errorf("isNewerVersion(%q, %q) = %v, want %v", tc.latest, tc.current, got, tc.want)
		}
	}
}

func TestCheckUpdateCmd(t *testing.T) {
	t.Run("newer version available", func(t *testing.T) {
		srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			if ua := r.Header.Get("User-Agent"); !strings.HasPrefix(ua, "pivolt/") {
				t.Errorf("expected User-Agent starting with pivolt/, got %q", ua)
			}
			w.Header().Set("Content-Type", "application/json")
			fmt.Fprint(w, `{"tag_name":"v0.6.0","html_url":"https://github.com/picogeeks/pivolt/releases/tag/v0.6.0"}`)
		}))
		defer srv.Close()

		msg := checkUpdateCmd(srv.URL, "v0.5.0")()
		um, ok := msg.(updateCheckMsg)
		if !ok {
			t.Fatalf("expected updateCheckMsg, got %T", msg)
		}
		if !um.available || um.latestVersion != "v0.6.0" || um.releaseURL != "https://github.com/picogeeks/pivolt/releases/tag/v0.6.0" {
			t.Fatalf("unexpected updateCheckMsg: %+v", um)
		}
	})

	t.Run("same or older version", func(t *testing.T) {
		srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			fmt.Fprint(w, `{"tag_name":"v0.5.0","html_url":"https://github.com/picogeeks/pivolt/releases/tag/v0.5.0"}`)
		}))
		defer srv.Close()

		um := checkUpdateCmd(srv.URL, "v0.5.0")().(updateCheckMsg)
		if um.available {
			t.Errorf("expected available=false for same version, got %+v", um)
		}
	})

	t.Run("http error fails silently", func(t *testing.T) {
		srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			w.WriteHeader(http.StatusInternalServerError)
		}))
		defer srv.Close()

		um := checkUpdateCmd(srv.URL, "v0.5.0")().(updateCheckMsg)
		if um.available {
			t.Errorf("expected available=false on HTTP 500, got %+v", um)
		}
	})

	t.Run("invalid json fails silently", func(t *testing.T) {
		srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			fmt.Fprint(w, `{not json`)
		}))
		defer srv.Close()

		um := checkUpdateCmd(srv.URL, "v0.5.0")().(updateCheckMsg)
		if um.available {
			t.Errorf("expected available=false on invalid JSON, got %+v", um)
		}
	})

	t.Run("unreachable server fails silently", func(t *testing.T) {
		srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {}))
		url := srv.URL
		srv.Close()

		um := checkUpdateCmd(url, "v0.5.0")().(updateCheckMsg)
		if um.available {
			t.Errorf("expected available=false when unreachable, got %+v", um)
		}
	})
}

func TestUpdateCheckDisabledByEnv(t *testing.T) {
	t.Setenv("PIVOLT_NO_UPDATE_CHECK", "")
	if updateCheckDisabledByEnv() {
		t.Fatal("expected false when PIVOLT_NO_UPDATE_CHECK is empty")
	}
	for _, val := range []string{"1", "true", "TRUE", "yes"} {
		t.Setenv("PIVOLT_NO_UPDATE_CHECK", val)
		if !updateCheckDisabledByEnv() {
			t.Errorf("expected true for PIVOLT_NO_UPDATE_CHECK=%q", val)
		}
	}
}

func TestUpdateUIModalAndBadges(t *testing.T) {
	m := demoModel(120, 32)
	next, _ := m.Update(updateCheckMsg{
		available:     true,
		latestVersion: "v0.6.0",
		releaseURL:    "https://github.com/picogeeks/pivolt/releases/tag/v0.6.0",
	})
	m = next.(model)

	view := ansi.Strip(m.View())
	if !strings.Contains(view, "⬆ v0.6.0") {
		t.Errorf("expected header update badge in view, got:\n%s", view)
	}
	if !strings.Contains(strings.ToLower(view), "[u] update") {
		t.Errorf("expected [U] Update in footer, got:\n%s", view)
	}

	// Open update modal with 'u'
	next, _ = m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'u'}})
	m = next.(model)
	if !m.showUpdateModal {
		t.Fatal("expected showUpdateModal=true after pressing 'u'")
	}
	modalView := ansi.Strip(m.View())
	if !strings.Contains(modalView, "PiVOLT Update Available") {
		t.Errorf("expected modal title in view, got:\n%s", modalView)
	}
	if !strings.Contains(modalView, pivoltInstallCmd) {
		t.Errorf("expected install command in modal, got:\n%s", modalView)
	}
	if !strings.Contains(modalView, "https://github.com/picogeeks/pivolt/releases/tag/v0.6.0") {
		t.Errorf("expected release URL in modal, got:\n%s", modalView)
	}

	if !strings.Contains(modalView, "[C] Copy Command") {
		t.Errorf("expected [C] Copy Command action in modal, got:\n%s", modalView)
	}

	// Copy command with 'c' and verify confirmation message
	next, cmd := m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'c'}})
	m = next.(model)
	if cmd == nil {
		t.Fatal("expected clipboard copy cmd after pressing 'c'")
	}
	next, _ = m.Update(updateCopiedMsg{})
	m = next.(model)
	copiedView := ansi.Strip(m.View())
	if !strings.Contains(copiedView, "Copied command to clipboard") {
		t.Errorf("expected copy confirmation in modal, got:\n%s", copiedView)
	}

	// Close with Esc, badge should remain
	next, _ = m.Update(tea.KeyMsg{Type: tea.KeyEsc})
	m = next.(model)
	if m.showUpdateModal {
		t.Fatal("expected showUpdateModal=false after Esc")
	}
	if !m.hasVisibleUpdate() {
		t.Fatal("expected update badge to remain visible after Esc")
	}

	// Re-open and dismiss with 'd'
	next, _ = m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'u'}})
	m = next.(model)
	next, _ = m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'d'}})
	m = next.(model)
	if m.showUpdateModal || m.hasVisibleUpdate() {
		t.Fatal("expected modal closed and badge dismissed after 'd'")
	}
	dismissedView := ansi.Strip(m.View())
	if strings.Contains(dismissedView, "⬆ v0.6.0") || strings.Contains(dismissedView, "[U] Update") {
		t.Errorf("expected no update badge or footer hint after dismissal")
	}

	// Verify smallest supported terminal sizes (80x24 stacked, 100x24 wide)
	// still show both the header badge and [U] update in the footer.
	for _, sz := range [][2]int{{80, 24}, {100, 24}} {
		sm := demoModel(sz[0], sz[1])
		nxt, _ := sm.Update(updateCheckMsg{
			available:     true,
			latestVersion: "v0.6.0",
			releaseURL:    "https://github.com/picogeeks/pivolt/releases/tag/v0.6.0",
		})
		sm = nxt.(model)
		sv := ansi.Strip(sm.View())
		if !strings.Contains(sv, "⬆ v0.6.0") {
			t.Errorf("%dx%d: expected header update badge in view, got:\n%s", sz[0], sz[1], sv)
		}
		if !strings.Contains(strings.ToLower(sv), "[u] update") {
			t.Errorf("%dx%d: expected [U] update in footer, got:\n%s", sz[0], sz[1], sv)
		}
	}
}

func TestQuitFromErrorScreenWithManualFan(t *testing.T) {
	m := demoModel(100, 30)
	m.reader.FanMode = "MANUAL"
	m.err = errors.New("vcgencmd pmic_read_adc failed: permission denied")

	view := ansi.Strip(m.View())
	if !strings.Contains(view, "Press [Q] to quit.") {
		t.Fatalf("expected error notice with quit prompt, got:\n%s", view)
	}

	next, cmd := m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'q'}})
	updated := next.(model)
	if updated.showQuitConfirm {
		t.Fatal("expected Q on error screen to quit directly without opening quit confirm")
	}
	if cmd == nil {
		t.Fatal("expected tea.Quit command when pressing Q on error screen")
	}
	if _, ok := cmd().(tea.QuitMsg); !ok {
		t.Fatalf("expected tea.QuitMsg, got %T", cmd())
	}
}

func TestRailsSpacingIsUniform(t *testing.T) {
	m := demoModel(140, 50)
	// Pick a height where free % gaps != 0 (e.g., 12 rails -> 11 gaps, rowsAvail = 28 -> free = 15).
	out := ansi.Strip(m.renderRailsContent(70, 30, themes[0]))
	lines := strings.Split(out, "\n")

	var railLineIdxs []int
	for i, line := range lines {
		if strings.Contains(line, "W") && strings.Contains(line, "%") && !strings.Contains(line, "SUBSYSTEM") {
			railLineIdxs = append(railLineIdxs, i)
		}
	}
	if len(railLineIdxs) < 3 {
		t.Fatalf("expected multiple rail lines, got %d:\n%s", len(railLineIdxs), out)
	}
	expectedDelta := railLineIdxs[1] - railLineIdxs[0]
	for i := 2; i < len(railLineIdxs); i++ {
		if delta := railLineIdxs[i] - railLineIdxs[i-1]; delta != expectedDelta {
			t.Fatalf("uneven spacing between rail rows %d and %d: got %d, want %d\n%s", i-1, i, delta, expectedDelta, out)
		}
	}
}
