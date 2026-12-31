//! Generic Linux telemetry backend (x86_64 & ARM64 desktops, laptops, servers, and SBCs).
//!
//! Discovers Intel/AMD RAPL powercap domains, ACPI power_supply batteries/AC, hwmon
//! power/temperature/fan sensors, cpufreq clocks/governors, and PCIe NVMe link speeds.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use chrono::Utc;

use crate::hardware::sysfs::{
    CpuFreqPaths, DiscoveredFanAndNvme, detect_fan_state, discover_cpufreq_all,
    discover_fan_and_nvme, read_cpu_freq_hz, read_fan_pwm_pct, read_fan_rpm, read_pcie_gen_from,
    write_fan_pwm, write_governor_all,
};
use crate::model::{
    BackendError, BatteryInfo, Capabilities, FanMode, PlatformKind, PowerRail, Snapshot,
    TelemetryBackend, ThermalSensor,
};
use crate::parsers::{next_governor, parse_hwmon_micro, parse_hwmon_milli};

#[derive(Debug, Clone)]
struct RaplDomain {
    id: String,
    name: String,
    is_top_level: bool,
    energy_path: PathBuf,
    max_energy_uj: u64,
    last_energy_uj: Option<u64>,
    last_sample: Option<Instant>,
}

#[derive(Debug, Clone)]
struct HwmonPowerSensor {
    id: String,
    label: String,
    power_path: PathBuf,
}

#[derive(Debug, Clone)]
struct HwmonTempSensor {
    name: String,
    label: String,
    path: PathBuf,
    is_cpu: bool,
}

#[derive(Debug, Clone)]
struct BatteryPaths {
    dir: PathBuf,
    ac_online_path: Option<PathBuf>,
}

pub struct LinuxBackend {
    board_model: String,
    rapl_domains: Vec<RaplDomain>,
    hwmon_power: Vec<HwmonPowerSensor>,
    hwmon_temps: Vec<HwmonTempSensor>,
    thermal_zone0_temp: Option<PathBuf>,
    battery: Option<BatteryPaths>,
    pcie_gen: Option<String>,
    cpufreq: CpuFreqPaths,
    current_gov: Option<String>,
    gov_touched: bool,
    hw: DiscoveredFanAndNvme,
    fan_mode: FanMode,
    manual_pwm_pct: u8,
    fan_touched: bool,
    gpu_freq_path: Option<PathBuf>,
}

fn detect_linux_board_model() -> String {
    if let Ok(product) = fs::read_to_string("/sys/class/dmi/id/product_name") {
        let trimmed = product.trim();
        if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("to be filled by o.e.m.") {
            return trimmed.to_string();
        }
    }
    if let Ok(board) = fs::read_to_string("/sys/class/dmi/id/board_name") {
        let trimmed = board.trim();
        if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("to be filled by o.e.m.") {
            return trimmed.to_string();
        }
    }
    if let Ok(dt) = fs::read("/proc/device-tree/model") {
        let s = String::from_utf8_lossy(&dt)
            .trim_end_matches('\0')
            .trim()
            .to_string();
        if !s.is_empty() {
            return s;
        }
    }
    if let Ok(cpuinfo) = fs::read_to_string("/proc/cpuinfo") {
        for line in cpuinfo.lines() {
            if let Some((k, v)) = line.split_once(':')
                && k.trim() == "model name"
            {
                let v = v.trim();
                if !v.is_empty() {
                    return v.to_string();
                }
            }
        }
    }
    "Linux Host".to_string()
}

fn discover_rapl(powercap_root: &Path) -> Vec<RaplDomain> {
    let mut domains = Vec::new();
    let Ok(entries) = fs::read_dir(powercap_root) else {
        return domains;
    };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    dirs.sort();

    for dir in dirs {
        let Some(fname) = dir.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !fname.starts_with("intel-rapl:") {
            continue;
        }
        let energy_path = dir.join("energy_uj");
        let Ok(initial_raw) = fs::read_to_string(&energy_path) else {
            continue;
        };
        let Ok(initial_uj) = initial_raw.trim().parse::<u64>() else {
            continue;
        };
        let name = fs::read_to_string(dir.join("name"))
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|_| fname.to_string());
        let max_energy_uj = fs::read_to_string(dir.join("max_energy_range_uj"))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(u64::MAX);
        // Top-level domains look like `intel-rapl:0` (1 colon); sub-zones look like `intel-rapl:0:0` (2 colons).
        let is_top_level = fname.matches(':').count() == 1;
        domains.push(RaplDomain {
            id: fname.to_string(),
            name,
            is_top_level,
            energy_path,
            max_energy_uj,
            last_energy_uj: Some(initial_uj),
            last_sample: Some(Instant::now()),
        });
    }
    domains
}

/// Computes Watts from two microjoule energy counter readings, handling counter wraparound.
pub fn compute_rapl_watts(prev_uj: u64, cur_uj: u64, max_uj: u64, dt_secs: f64) -> Option<f64> {
    if dt_secs <= 0.0 || !dt_secs.is_finite() {
        return None;
    }
    let delta_uj = if cur_uj >= prev_uj {
        cur_uj - prev_uj
    } else if max_uj > prev_uj {
        (max_uj - prev_uj).saturating_add(cur_uj)
    } else {
        return None;
    };
    let watts = (delta_uj as f64 / 1_000_000.0) / dt_secs;
    (watts.is_finite() && (0.0..2000.0).contains(&watts)).then_some(watts)
}

fn format_rapl_label(name: &str) -> String {
    match name {
        "package-0" => "CPU Package 0".to_string(),
        "package-1" => "CPU Package 1".to_string(),
        "core" => "CPU Cores".to_string(),
        "uncore" => "Uncore / iGPU".to_string(),
        "dram" => "DRAM".to_string(),
        "psys" => "Platform (PSys)".to_string(),
        other => other.to_string(),
    }
}

fn discover_hwmon_sensors(hwmon_root: &Path) -> (Vec<HwmonPowerSensor>, Vec<HwmonTempSensor>) {
    let mut powers = Vec::new();
    let mut temps = Vec::new();
    let Ok(entries) = fs::read_dir(hwmon_root) else {
        return (powers, temps);
    };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    dirs.sort();

    for dir in dirs {
        let chip_name = fs::read_to_string(dir.join("name"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if chip_name.is_empty() {
            continue;
        }
        let Ok(files) = fs::read_dir(&dir) else {
            continue;
        };
        let mut file_names: Vec<String> = files
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        file_names.sort();

        for fname in &file_names {
            if fname.starts_with("power")
                && (fname.ends_with("_input") || fname.ends_with("_average"))
            {
                let prefix = fname
                    .trim_end_matches("_input")
                    .trim_end_matches("_average");
                let label = fs::read_to_string(dir.join(format!("{prefix}_label")))
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("{chip_name} {prefix}"));
                let id = format!("{chip_name}_{prefix}");
                if !powers.iter().any(|p: &HwmonPowerSensor| p.id == id) {
                    powers.push(HwmonPowerSensor {
                        id,
                        label,
                        power_path: dir.join(fname),
                    });
                }
            } else if fname.starts_with("temp") && fname.ends_with("_input") {
                if chip_name == "nvme" {
                    continue; // handled explicitly as nvme_temp_c
                }
                let prefix = fname.trim_end_matches("_input");
                let label = fs::read_to_string(dir.join(format!("{prefix}_label")))
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| chip_name.clone());
                let lower_chip = chip_name.to_lowercase();
                let lower_lbl = label.to_lowercase();
                let is_cpu = matches!(
                    lower_chip.as_str(),
                    "coretemp" | "k10temp" | "zenpower" | "cpu_thermal" | "soc_thermal"
                ) && (lower_lbl.contains("package")
                    || lower_lbl.contains("tctl")
                    || lower_lbl.contains("tdie")
                    || prefix == "temp1");
                temps.push(HwmonTempSensor {
                    name: format!("{chip_name}_{prefix}"),
                    label,
                    path: dir.join(fname),
                    is_cpu,
                });
            }
        }
    }
    (powers, temps)
}

fn discover_battery(ps_root: &Path) -> Option<BatteryPaths> {
    let entries = fs::read_dir(ps_root).ok()?;
    let mut bat_dir = None;
    let mut ac_online = None;
    for entry in entries.flatten() {
        let dir = entry.path();
        let kind = fs::read_to_string(dir.join("type"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if kind == "Battery" && bat_dir.is_none() {
            bat_dir = Some(dir);
        } else if (kind == "Mains" || kind == "USB") && ac_online.is_none() {
            let online = dir.join("online");
            if online.exists() {
                ac_online = Some(online);
            }
        }
    }
    bat_dir.map(|dir| BatteryPaths {
        dir,
        ac_online_path: ac_online,
    })
}

fn read_battery_info(paths: &BatteryPaths) -> BatteryInfo {
    let percent = fs::read_to_string(paths.dir.join("capacity"))
        .ok()
        .and_then(|s| s.trim().parse::<u8>().ok())
        .map(|p| p.min(100));
    let status = fs::read_to_string(paths.dir.join("status"))
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let volts = fs::read_to_string(paths.dir.join("voltage_now"))
        .ok()
        .and_then(|s| parse_hwmon_micro(&s));
    let amps = fs::read_to_string(paths.dir.join("current_now"))
        .ok()
        .and_then(|s| parse_hwmon_micro(&s));
    let watts = fs::read_to_string(paths.dir.join("power_now"))
        .ok()
        .and_then(|s| parse_hwmon_micro(&s))
        .or_else(|| match (volts, amps) {
            (Some(v), Some(a)) => Some((v * a).abs()),
            _ => None,
        });
    let plugged_in = paths
        .ac_online_path
        .as_deref()
        .and_then(|p| fs::read_to_string(p).ok())
        .map(|s| s.trim() == "1")
        .unwrap_or_else(|| status == "Charging" || status == "Full");
    let charging = status == "Charging";

    BatteryInfo {
        percent,
        watts,
        volts,
        amps,
        charging,
        plugged_in,
    }
}

fn discover_gpu_freq_path() -> Option<PathBuf> {
    let entries = fs::read_dir("/sys/class/drm").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let s = name.to_string_lossy();
        if !s.starts_with("card") || s.contains('-') {
            continue;
        }
        let intel = entry.path().join("gt_cur_freq_mhz");
        if intel.exists() {
            return Some(intel);
        }
    }
    None
}

impl LinuxBackend {
    pub fn open() -> Self {
        let board_model = detect_linux_board_model();
        let rapl_domains = discover_rapl(Path::new("/sys/class/powercap"));
        let (hwmon_power, hwmon_temps) = discover_hwmon_sensors(Path::new("/sys/class/hwmon"));
        let thermal_zone0 = PathBuf::from("/sys/class/thermal/thermal_zone0/temp");
        let thermal_zone0_temp = thermal_zone0.exists().then_some(thermal_zone0);
        let battery = discover_battery(Path::new("/sys/class/power_supply"));
        let pcie_gen = read_pcie_gen_from(Path::new("/sys/bus/pci/devices"));
        let cpufreq = discover_cpufreq_all(Path::new("/sys/devices/system/cpu/cpufreq"));
        let hw = discover_fan_and_nvme(
            Path::new("/sys/class/hwmon"),
            Path::new("/sys/class/thermal"),
        );
        let gpu_freq_path = discover_gpu_freq_path();

        let mut fan_mode = if hw.fan_pwm_path.is_some() || hw.fan_rpm_path.is_some() {
            FanMode::Auto
        } else {
            FanMode::Unavailable
        };
        let mut manual_pwm_pct = 50u8;
        let mut fan_touched = false;
        if let Some(pwm_path) = hw.fan_pwm_path.as_deref()
            && let Some((mode, pct)) = detect_fan_state(pwm_path)
        {
            fan_mode = mode;
            manual_pwm_pct = pct;
            fan_touched = true;
        }

        let current_gov = cpufreq.initial_governor.clone();

        Self {
            board_model,
            rapl_domains,
            hwmon_power,
            hwmon_temps,
            thermal_zone0_temp,
            battery,
            pcie_gen,
            cpufreq,
            current_gov,
            gov_touched: false,
            hw,
            fan_mode,
            manual_pwm_pct,
            fan_touched,
            gpu_freq_path,
        }
    }
}

impl TelemetryBackend for LinuxBackend {
    fn capabilities(&self) -> Capabilities {
        let has_power_domains = !self.rapl_domains.is_empty() || !self.hwmon_power.is_empty();
        let has_total_power = has_power_domains || self.battery.is_some();
        let has_cpu_temp =
            self.hwmon_temps.iter().any(|t| t.is_cpu) || self.thermal_zone0_temp.is_some();
        let has_extra_temps = self.hwmon_temps.iter().any(|t| !t.is_cpu);

        Capabilities {
            platform: PlatformKind::Linux,
            total_power: has_total_power,
            power_rails: has_power_domains,
            rail_va: false,
            ext5v_usb_pd: false,
            cpu_temp: has_cpu_temp,
            pmic_temp: false,
            nvme_temp: self.hw.nvme_temp_path.is_some(),
            extra_temps: has_extra_temps,
            cpu_freq: self.cpufreq.cur_freq_path.is_some(),
            gpu_freq: self.gpu_freq_path.is_some(),
            cpu_governor: self.cpufreq.governor_path.is_some(),
            cpu_governor_write: self.cpufreq.governor_writable,
            fan_rpm: self.hw.fan_rpm_path.is_some(),
            fan_pwm_read: self.hw.fan_pwm_path.is_some(),
            fan_pwm_write: self.hw.fan_pwm_writable,
            thermal_curve: false,
            health_flags: false,
            thermal_pressure: false,
            pcie_gen: self.pcie_gen.is_some(),
            battery: self.battery.is_some(),
        }
    }

    fn read(&mut self) -> Result<Snapshot, BackendError> {
        let now = Instant::now();
        let mut rails = Vec::new();
        let mut top_level_rapl_watts = 0.0f64;
        let mut has_top_level_rapl = false;
        let mut psys_watts = None;

        for dom in &mut self.rapl_domains {
            let Ok(raw) = fs::read_to_string(&dom.energy_path) else {
                continue;
            };
            let Ok(cur_uj) = raw.trim().parse::<u64>() else {
                continue;
            };
            if let (Some(prev_uj), Some(prev_t)) = (dom.last_energy_uj, dom.last_sample) {
                let dt = now.duration_since(prev_t).as_secs_f64();
                if let Some(w) = compute_rapl_watts(prev_uj, cur_uj, dom.max_energy_uj, dt) {
                    if dom.name == "psys" {
                        psys_watts = Some(w);
                    } else if dom.is_top_level {
                        top_level_rapl_watts += w;
                        has_top_level_rapl = true;
                    }
                    rails.push(PowerRail::from_watts(
                        dom.id.clone(),
                        format_rapl_label(&dom.name),
                        w,
                    ));
                }
            }
            dom.last_energy_uj = Some(cur_uj);
            dom.last_sample = Some(now);
        }

        let mut hwmon_watts = 0.0f64;
        let mut has_hwmon_watts = false;
        for sensor in &self.hwmon_power {
            if let Ok(raw) = fs::read_to_string(&sensor.power_path)
                && let Some(w) = parse_hwmon_micro(&raw)
            {
                hwmon_watts += w;
                has_hwmon_watts = true;
                rails.push(PowerRail::from_watts(
                    sensor.id.clone(),
                    sensor.label.clone(),
                    w,
                ));
            }
        }

        let battery = self.battery.as_ref().map(read_battery_info);
        let total_watts = psys_watts
            .or_else(|| has_top_level_rapl.then_some(top_level_rapl_watts + hwmon_watts))
            .or_else(|| has_hwmon_watts.then_some(hwmon_watts))
            .or_else(|| battery.as_ref().and_then(|b| b.watts));

        let mut cpu_temp_c = None;
        let mut extra_temps = Vec::new();
        let mut seen_labels: HashMap<String, bool> = HashMap::new();
        for ts in &self.hwmon_temps {
            let Ok(raw) = fs::read_to_string(&ts.path) else {
                continue;
            };
            let Some(temp) = parse_hwmon_milli(&raw) else {
                continue;
            };
            if ts.is_cpu && cpu_temp_c.is_none() {
                cpu_temp_c = Some(temp);
            } else if extra_temps.len() < 6 && !seen_labels.contains_key(&ts.label) {
                seen_labels.insert(ts.label.clone(), true);
                extra_temps.push(ThermalSensor {
                    name: ts.name.clone(),
                    label: ts.label.clone(),
                    temp_c: temp,
                });
            }
        }
        if cpu_temp_c.is_none()
            && let Some(tz) = self.thermal_zone0_temp.as_deref()
            && let Ok(raw) = fs::read_to_string(tz)
        {
            cpu_temp_c = parse_hwmon_milli(&raw);
        }

        let nvme_temp_c = self
            .hw
            .nvme_temp_path
            .as_deref()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|s| parse_hwmon_milli(&s));

        let cpu_freq_hz = self
            .cpufreq
            .cur_freq_path
            .as_deref()
            .and_then(read_cpu_freq_hz);
        let gpu_freq_hz = self
            .gpu_freq_path
            .as_deref()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map(|mhz| mhz.saturating_mul(1_000_000));

        if let Some(gov_path) = self.cpufreq.governor_path.as_deref()
            && let Ok(raw) = fs::read_to_string(gov_path)
        {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                self.current_gov = Some(trimmed.to_string());
            }
        }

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
            ext5v_volts: None,
            max_current_ma: None,
            cpu_freq_hz,
            gpu_freq_hz,
            cpu_governor: self.current_gov.clone(),
            cpu_temp_c,
            pmic_temp_c: None,
            nvme_temp_c,
            extra_temps,
            pcie_gen: self.pcie_gen.clone(),
            throttled_raw: None,
            thermal_pressure: None,
            fan_rpm,
            fan_pwm_pct,
            fan_mode: self.fan_mode,
            curve_steps: Vec::new(),
            battery,
        })
    }

    fn set_fan(&mut self, mode: FanMode, pwm_pct: u8) -> Result<(), BackendError> {
        let Some(pwm_path) = self.hw.fan_pwm_path.as_deref() else {
            return Err(BackendError::Unsupported("no PWM fan detected".to_string()));
        };
        let clamped = pwm_pct.min(100);
        let tz = self.thermal_zone0_temp.as_deref().and_then(|p| p.parent());
        write_fan_pwm(
            pwm_path,
            self.hw.cooling_dev_path.as_deref(),
            tz,
            mode,
            clamped,
            0,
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
        self.cpufreq.initial_governor.clone()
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
        if !self.cpufreq.governor_writable && !self.gov_touched {
            return (
                false,
                self.cpufreq.initial_governor.clone(),
                self.current_gov.clone(),
            );
        }
        let modified = self.gov_touched && self.current_gov != self.cpufreq.initial_governor;
        (
            modified,
            self.cpufreq.initial_governor.clone(),
            self.current_gov.clone(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rapl_watts_handles_normal_and_wraparound() {
        // 10_000_000 uJ over 2s = 5.0 W
        let w = compute_rapl_watts(100_000_000, 110_000_000, u64::MAX, 2.0).unwrap();
        assert!((w - 5.0).abs() < 1e-6);

        // Counter wraparound: max=1_000_000, prev=900_000, cur=100_000 => delta=200_000 uJ over 0.1s => 2.0 W
        let wrapped = compute_rapl_watts(900_000, 100_000, 1_000_000, 0.1).unwrap();
        assert!((wrapped - 2.0).abs() < 1e-6);

        assert_eq!(compute_rapl_watts(100, 200, 1000, 0.0), None);
    }
}
