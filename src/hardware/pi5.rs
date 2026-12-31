//! Native Raspberry Pi 5 / Pi 500 / Compute Module 5 telemetry backend.
//!
//! Uses direct `/dev/vcio` mailbox `ioctl` calls + Linux `sysfs`/`hwmon` — zero `vcgencmd` subprocesses.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;

use crate::hardware::sysfs::{
    CpuFreqPaths, DiscoveredFanAndNvme, desired_curve_state, detect_fan_state,
    discover_cpufreq_all, discover_fan_and_nvme, read_cpu_freq_hz, read_fan_pwm_pct, read_fan_rpm,
    read_pcie_gen_from, read_pi5_thermal_curve_from, write_fan_pwm, write_governor_all,
};
use crate::hardware::vcio::{MBOX_CLOCK_ARM, MBOX_CLOCK_V3D, VcioClient, parse_throttled_response};
use crate::model::{
    BackendError, Capabilities, CurveStep, FanMode, PlatformKind, Snapshot, TelemetryBackend,
};
use crate::parsers::{
    next_governor, parse_adc, parse_hwmon_milli, parse_temp_vc, parse_usb_pd_max_current,
};

/// Detects Raspberry Pi 5 / Pi 500 / CM5 via `/proc/device-tree`.
pub fn detect_pi5() -> Option<String> {
    let model_bytes = fs::read("/proc/device-tree/model").ok()?;
    let compat_bytes = fs::read("/proc/device-tree/compatible").ok()?;
    let model = String::from_utf8_lossy(&model_bytes)
        .trim_end_matches('\0')
        .trim()
        .to_string();
    let compat = String::from_utf8_lossy(&compat_bytes);
    let is_pi5 = compat.contains("bcm2712")
        || compat.contains("5-model-b")
        || compat.contains("raspberrypi,500")
        || compat.contains("5-compute-module");
    is_pi5.then_some(model)
}

fn read_usb_pd_max_current() -> Option<u32> {
    let bytes = fs::read("/proc/device-tree/chosen/power/max_current").ok()?;
    parse_usb_pd_max_current(&bytes)
}

pub struct Pi5Backend {
    board_model: String,
    vcio: VcioClient,
    max_current_ma: Option<u32>,
    pcie_gen: Option<String>,
    cpufreq: CpuFreqPaths,
    current_gov: Option<String>,
    gov_touched: bool,
    hw: DiscoveredFanAndNvme,
    fan_mode: FanMode,
    manual_pwm_pct: u8,
    fan_touched: bool,
    curve_steps: Vec<CurveStep>,
}

impl Pi5Backend {
    pub fn open(board_model: String) -> Result<Self, BackendError> {
        let vcio = VcioClient::open()?;
        let max_current_ma = read_usb_pd_max_current();
        let pcie_gen = read_pcie_gen_from(Path::new("/sys/bus/pci/devices"));
        let cpufreq = discover_cpufreq_all(Path::new("/sys/devices/system/cpu/cpufreq"));
        let hw = discover_fan_and_nvme(
            Path::new("/sys/class/hwmon"),
            Path::new("/sys/class/thermal"),
        );
        let curve_steps =
            read_pi5_thermal_curve_from(Path::new("/sys/class/thermal/thermal_zone0"));

        let mut fan_mode = if hw.fan_pwm_path.is_some() || hw.fan_rpm_path.is_some() {
            FanMode::Auto
        } else {
            FanMode::Unavailable
        };
        let mut manual_pwm_pct = 45u8;
        let mut fan_touched = false;

        if let Some(pwm_path) = hw.fan_pwm_path.as_deref()
            && let Some((detected_mode, detected_pct)) = detect_fan_state(pwm_path)
        {
            fan_mode = detected_mode;
            manual_pwm_pct = detected_pct;
            fan_touched = true;
        }

        let current_gov = cpufreq.initial_governor.clone();

        Ok(Self {
            board_model,
            vcio,
            max_current_ma,
            pcie_gen,
            cpufreq,
            current_gov,
            gov_touched: false,
            hw,
            fan_mode,
            manual_pwm_pct,
            fan_touched,
            curve_steps,
        })
    }

    fn read_cpu_temp(&self) -> Option<f64> {
        if let Ok(raw) = fs::read_to_string("/sys/class/thermal/thermal_zone0/temp")
            && let Some(t) = parse_hwmon_milli(&raw)
        {
            return Some(t);
        }
        self.vcio.soc_temp_c().ok()
    }

    fn read_nvme_temp(&self) -> Option<f64> {
        let path: &PathBuf = self.hw.nvme_temp_path.as_ref()?;
        let raw = fs::read_to_string(path).ok()?;
        parse_hwmon_milli(&raw)
    }

    fn preferred_default_gov(&self) -> Option<String> {
        if self
            .cpufreq
            .available_governors
            .iter()
            .any(|g| g == "ondemand")
        {
            Some("ondemand".to_string())
        } else if self
            .cpufreq
            .available_governors
            .iter()
            .any(|g| g == "schedutil")
        {
            Some("schedutil".to_string())
        } else {
            self.cpufreq.initial_governor.clone()
        }
    }
}

impl TelemetryBackend for Pi5Backend {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            platform: PlatformKind::RaspberryPi5,
            total_power: true,
            power_rails: true,
            rail_va: true,
            ext5v_usb_pd: true,
            cpu_temp: true,
            pmic_temp: true,
            nvme_temp: self.hw.nvme_temp_path.is_some(),
            extra_temps: false,
            cpu_freq: true,
            gpu_freq: true,
            cpu_governor: self.cpufreq.governor_path.is_some(),
            cpu_governor_write: self.cpufreq.governor_writable,
            fan_rpm: self.hw.fan_rpm_path.is_some(),
            fan_pwm_read: self.hw.fan_pwm_path.is_some(),
            fan_pwm_write: self.hw.fan_pwm_writable,
            thermal_curve: !self.curve_steps.is_empty(),
            health_flags: true,
            thermal_pressure: false,
            pcie_gen: self.pcie_gen.is_some(),
            battery: false,
        }
    }

    fn read(&mut self) -> Result<Snapshot, BackendError> {
        // Sample ARM clock from sysfs first before any mailbox traffic.
        let arm_freq_hz = self
            .cpufreq
            .cur_freq_path
            .as_deref()
            .and_then(read_cpu_freq_hz)
            .or_else(|| {
                self.vcio
                    .measured_clock_hz(MBOX_CLOCK_ARM, "arm")
                    .ok()
                    .filter(|&hz| hz > 0)
            });

        let adc_raw = self.vcio.gencmd("pmic_read_adc")?;
        let (rails, ext5v_volts) = parse_adc(&adc_raw);
        let total_watts = (!rails.is_empty()).then(|| rails.iter().map(|r| r.watts).sum());

        let cpu_temp_c = self.read_cpu_temp();
        let pmic_temp_c = self
            .vcio
            .gencmd("measure_temp pmic")
            .ok()
            .and_then(|s| parse_temp_vc(&s));
        let throttled_raw = self
            .vcio
            .gencmd("get_throttled")
            .ok()
            .and_then(|s| parse_throttled_response(&s));
        let gpu_freq_hz = self
            .vcio
            .measured_clock_hz(MBOX_CLOCK_V3D, "v3d")
            .ok()
            .filter(|&hz| hz > 0);

        if let Some(gov_path) = self.cpufreq.governor_path.as_deref()
            && let Ok(raw) = fs::read_to_string(gov_path)
        {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                self.current_gov = Some(trimmed.to_string());
            }
        }

        let nvme_temp_c = self.read_nvme_temp();
        if let Some(pwm_path) = self.hw.fan_pwm_path.as_deref() {
            if let Some((FanMode::Manual, pct)) = detect_fan_state(pwm_path) {
                self.fan_mode = FanMode::Manual;
                self.manual_pwm_pct = pct;
            } else {
                self.fan_mode = FanMode::Auto;
            }
        }
        let fan_rpm = self.hw.fan_rpm_path.as_deref().and_then(read_fan_rpm);
        let fan_pwm_pct = if self.fan_mode == FanMode::Manual {
            Some(self.manual_pwm_pct)
        } else {
            self.hw.fan_pwm_path.as_deref().and_then(read_fan_pwm_pct)
        };

        Ok(Snapshot {
            timestamp: Utc::now(),
            board_model: self.board_model.clone(),
            is_demo: false,
            capabilities: self.capabilities(),
            total_watts,
            rails,
            ext5v_volts,
            max_current_ma: self.max_current_ma,
            cpu_freq_hz: arm_freq_hz,
            gpu_freq_hz,
            cpu_governor: self.current_gov.clone(),
            cpu_temp_c,
            pmic_temp_c,
            nvme_temp_c,
            extra_temps: Vec::new(),
            pcie_gen: self.pcie_gen.clone(),
            throttled_raw,
            thermal_pressure: None,
            fan_rpm,
            fan_pwm_pct,
            fan_mode: self.fan_mode,
            curve_steps: self.curve_steps.clone(),
            battery: None,
        })
    }

    fn set_fan(&mut self, mode: FanMode, pwm_pct: u8) -> Result<(), BackendError> {
        let Some(pwm_path) = self.hw.fan_pwm_path.as_deref() else {
            return Err(BackendError::Unsupported("no PWM fan detected".to_string()));
        };
        let clamped = pwm_pct.min(100);
        let auto_state = desired_curve_state(self.read_cpu_temp(), &self.curve_steps);
        write_fan_pwm(
            pwm_path,
            self.hw.cooling_dev_path.as_deref(),
            Some(Path::new("/sys/class/thermal/thermal_zone0")),
            mode,
            clamped,
            auto_state,
        )?;
        self.hw.fan_pwm_writable = true;
        self.fan_mode = mode;
        self.manual_pwm_pct = clamped;
        if mode == FanMode::Manual {
            self.fan_touched = true;
        }
        Ok(())
    }

    fn fan_state(&self) -> (FanMode, u8) {
        (self.fan_mode, self.manual_pwm_pct)
    }

    fn fan_touched(&self) -> bool {
        self.fan_touched
    }

    fn available_governors(&self) -> Vec<String> {
        self.cpufreq.available_governors.clone()
    }

    fn default_governor(&self) -> Option<String> {
        self.preferred_default_gov()
    }

    fn initial_governor(&self) -> Option<String> {
        self.cpufreq.initial_governor.clone()
    }

    fn current_governor(&self) -> Option<String> {
        self.current_gov.clone()
    }

    fn cycle_governor(&mut self) -> Result<String, BackendError> {
        let cur = self.current_gov.as_deref().unwrap_or_default();
        let next = next_governor(cur, &self.cpufreq.available_governors).ok_or_else(|| {
            BackendError::Unsupported("CPU governor control unavailable".to_string())
        })?;
        self.set_governor(&next)?;
        Ok(next)
    }

    fn set_governor(&mut self, name: &str) -> Result<(), BackendError> {
        if self.cpufreq.governor_path.is_none() {
            return Err(BackendError::Unsupported(
                "CPU governor control unavailable".to_string(),
            ));
        }
        if !self.has_governor(name) {
            return Err(BackendError::InvalidInput(format!(
                "unknown governor '{name}'"
            )));
        }
        write_governor_all(&self.cpufreq, name)?;
        self.cpufreq.governor_writable = true;
        self.current_gov = Some(name.to_string());
        self.gov_touched = self.current_gov != self.cpufreq.initial_governor;
        Ok(())
    }

    fn governor_modified(&self) -> (bool, Option<String>, Option<String>) {
        // Never prompt to restore if we lack write permissions (e.g. non-root read-only session).
        if !self.cpufreq.governor_writable && !self.gov_touched {
            return (
                false,
                self.cpufreq.initial_governor.clone(),
                self.current_gov.clone(),
            );
        }
        let Some(cur) = self.current_gov.as_deref() else {
            return (false, self.cpufreq.initial_governor.clone(), None);
        };
        let modified = if let Some(def) = self.preferred_default_gov() {
            // Matches v0.6.1: recovering a dirty startup governor back to the Pi default
            // (e.g. performance -> ondemand) clears the exit prompt.
            cur != def
        } else {
            self.gov_touched && self.cpufreq.initial_governor.as_deref() != Some(cur)
        };
        (
            modified,
            self.cpufreq.initial_governor.clone(),
            Some(cur.to_string()),
        )
    }

    fn curve_steps(&self) -> &[CurveStep] {
        &self.curve_steps
    }
}
