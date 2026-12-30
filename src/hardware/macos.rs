//! Native macOS telemetry backend (Apple Silicon & Intel Macs, zero root required).
//!
//! Reads chip/model via `sysctlbyname`, live power/voltage/current/battery via
//! `AppleSmartBattery` (`PowerTelemetryData`), and thermal state cleanly without sudo.

use std::process::Command;

use chrono::Utc;

use crate::model::{
    BackendError, BatteryInfo, Capabilities, FanMode, PlatformKind, PowerRail, Snapshot,
    TelemetryBackend, ThermalSensor,
};

#[derive(Debug, Default, Clone, PartialEq)]
pub struct ParsedMacBattery {
    pub system_load_w: Option<f64>,
    pub system_power_in_w: Option<f64>,
    pub system_voltage_in_v: Option<f64>,
    pub system_current_in_a: Option<f64>,
    pub adapter_watts: Option<u32>,
    pub battery_percent: Option<u8>,
    pub battery_volts: Option<f64>,
    pub battery_amps: Option<f64>,
    pub battery_watts: Option<f64>,
    pub battery_temp_c: Option<f64>,
    pub external_connected: bool,
    pub is_charging: bool,
}

fn extract_quoted_int(haystack: &str, key: &str) -> Option<u64> {
    let needle = format!("\"{key}\"");
    let pos = haystack.find(&needle)?;
    let rest = &haystack[pos + needle.len()..];
    let (_, after_eq) = rest.split_once('=')?;
    let trimmed = after_eq.trim_start();
    let end = trimmed
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(trimmed.len());
    if end == 0 {
        return None;
    }
    trimmed[..end].parse::<u64>().ok()
}

fn extract_quoted_bool(haystack: &str, key: &str) -> Option<bool> {
    let needle = format!("\"{key}\"");
    let pos = haystack.find(&needle)?;
    let rest = &haystack[pos + needle.len()..];
    let (_, after_eq) = rest.split_once('=')?;
    let trimmed = after_eq.trim_start();
    if trimmed.starts_with("Yes") || trimmed.starts_with("true") {
        Some(true)
    } else if trimmed.starts_with("No") || trimmed.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

/// Parses `ioreg -rn AppleSmartBattery` output into structured power & battery metrics.
pub fn parse_ioreg_smart_battery(raw: &str) -> Option<ParsedMacBattery> {
    if !raw.contains("AppleSmartBattery") && !raw.contains("CurrentCapacity") {
        return None;
    }

    let mut out = ParsedMacBattery::default();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.contains("\"PowerTelemetryData\"") {
            if let Some(mw) = extract_quoted_int(trimmed, "SystemLoad") {
                out.system_load_w = Some(mw as f64 / 1000.0);
            }
            if let Some(mw) = extract_quoted_int(trimmed, "SystemPowerIn") {
                out.system_power_in_w = Some(mw as f64 / 1000.0);
            }
            if let Some(mv) = extract_quoted_int(trimmed, "SystemVoltageIn")
                && mv > 0
            {
                out.system_voltage_in_v = Some(mv as f64 / 1000.0);
            }
            if let Some(ma) = extract_quoted_int(trimmed, "SystemCurrentIn") {
                out.system_current_in_a = Some((ma as i64) as f64 / 1000.0);
            }
            if let Some(mw) = extract_quoted_int(trimmed, "BatteryPower") {
                let signed_mw = mw as i64;
                out.battery_watts = Some(signed_mw.unsigned_abs() as f64 / 1000.0);
            }
        } else if trimmed.contains("\"AdapterDetails\"") {
            if let Some(w) = extract_quoted_int(trimmed, "Watts") {
                out.adapter_watts = Some(w as u32);
            }
        } else if trimmed.contains("\"CurrentCapacity\" =") && !trimmed.contains('{') {
            if let Some(pct) = extract_quoted_int(trimmed, "CurrentCapacity") {
                out.battery_percent = Some(pct.min(100) as u8);
            }
        } else if trimmed.contains("\"Voltage\" =") && !trimmed.contains('{') {
            if let Some(mv) = extract_quoted_int(trimmed, "Voltage")
                && mv > 0
            {
                out.battery_volts = Some(mv as f64 / 1000.0);
            }
        } else if trimmed.contains("\"InstantAmperage\" =") && !trimmed.contains('{') {
            if let Some(raw_ma) = extract_quoted_int(trimmed, "InstantAmperage") {
                let signed_ma = raw_ma as i64;
                out.battery_amps = Some(signed_ma as f64 / 1000.0);
            }
        } else if trimmed.contains("\"Temperature\" =") && !trimmed.contains('{') {
            if let Some(raw_t) = extract_quoted_int(trimmed, "Temperature") {
                // AppleSmartBattery reports Temperature in 0.01 °C (e.g. 2950 -> 29.50°C)
                let c = raw_t as f64 / 100.0;
                if (0.0..120.0).contains(&c) {
                    out.battery_temp_c = Some(c);
                }
            }
        } else if trimmed.contains("\"ExternalConnected\" =") {
            if let Some(v) = extract_quoted_bool(trimmed, "ExternalConnected") {
                out.external_connected = v;
            }
        } else if trimmed.contains("\"IsCharging\" =")
            && let Some(v) = extract_quoted_bool(trimmed, "IsCharging")
        {
            out.is_charging = v;
        }
    }

    // Fallback battery watts if PowerTelemetryData was absent (older Intel Macs).
    if out.battery_watts.is_none()
        && let (Some(v), Some(a)) = (out.battery_volts, out.battery_amps)
    {
        out.battery_watts = Some((v * a).abs());
    }

    Some(out)
}

/// Parses `pmset -g therm` output into a human-friendly thermal pressure label.
pub fn parse_pmset_therm(raw: &str) -> Option<String> {
    for line in raw.lines() {
        if let Some((_, val)) = line.split_once("CPU_Speed_Limit") {
            let digits: String = val.chars().filter(|c| c.is_ascii_digit()).collect();
            if let Ok(limit) = digits.parse::<u32>() {
                return Some(match limit {
                    100 => "Nominal (100%)".to_string(),
                    75..=99 => format!("Fair ({limit}%)"),
                    50..=74 => format!("Serious ({limit}%)"),
                    _ => format!("Critical ({limit}%)"),
                });
            }
        }
    }
    if raw.contains("No thermal warning") || raw.contains("Thermal_Level") {
        return Some("Nominal".to_string());
    }
    None
}

#[cfg(target_os = "macos")]
fn sysctl_string(name: &str) -> Option<String> {
    use std::ffi::CString;
    let cname = CString::new(name).ok()?;
    let mut len: libc::size_t = 0;
    // SAFETY: standard macOS `sysctlbyname` length query.
    let rc = unsafe {
        libc::sysctlbyname(
            cname.as_ptr(),
            std::ptr::null_mut(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || len == 0 {
        return None;
    }
    let mut buf = vec![0u8; len];
    // SAFETY: `buf` is allocated to `len` bytes.
    let rc = unsafe {
        libc::sysctlbyname(
            cname.as_ptr(),
            buf.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return None;
    }
    let s = String::from_utf8_lossy(&buf[..len])
        .trim_end_matches('\0')
        .trim()
        .to_string();
    (!s.is_empty()).then_some(s)
}

#[cfg(target_os = "macos")]
fn sysctl_u64(name: &str) -> Option<u64> {
    use std::ffi::CString;
    let cname = CString::new(name).ok()?;
    let mut val: u64 = 0;
    let mut len: libc::size_t = std::mem::size_of::<u64>();
    // SAFETY: `val` is properly sized `u64`.
    let rc = unsafe {
        libc::sysctlbyname(
            cname.as_ptr(),
            (&mut val as *mut u64).cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (rc == 0 && val > 0).then_some(val)
}

#[cfg(not(target_os = "macos"))]
fn sysctl_string(_name: &str) -> Option<String> {
    None
}

#[cfg(not(target_os = "macos"))]
fn sysctl_u64(_name: &str) -> Option<u64> {
    None
}

pub struct MacOsBackend {
    board_model: String,
    cpu_freq_hz: Option<u64>,
    has_battery: bool,
    has_power_telemetry: bool,
    has_battery_temp: bool,
    has_thermal_pressure: bool,
}

impl MacOsBackend {
    pub fn open() -> Self {
        let brand = sysctl_string("machdep.cpu.brand_string");
        let hw_model = sysctl_string("hw.model");
        let board_model = match (brand, hw_model) {
            (Some(b), Some(m)) => format!("{b} ({m})"),
            (Some(b), None) => b,
            (None, Some(m)) => m,
            (None, None) => "macOS Host".to_string(),
        };
        let cpu_freq_hz = sysctl_u64("hw.cpufrequency");
        let initial_bat = Self::read_ioreg_battery();
        let has_battery = initial_bat.is_some();
        let has_power_telemetry = initial_bat
            .as_ref()
            .is_some_and(|b| b.system_load_w.is_some() || b.battery_watts.is_some());
        let has_battery_temp = initial_bat
            .as_ref()
            .is_some_and(|b| b.battery_temp_c.is_some());
        let has_thermal_pressure = Self::read_thermal_pressure().is_some();

        Self {
            board_model,
            cpu_freq_hz,
            has_battery,
            has_power_telemetry,
            has_battery_temp,
            has_thermal_pressure,
        }
    }

    fn read_ioreg_battery() -> Option<ParsedMacBattery> {
        let out = Command::new("ioreg")
            .args(["-rn", "AppleSmartBattery"])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        parse_ioreg_smart_battery(&text)
    }

    fn read_thermal_pressure() -> Option<String> {
        let out = Command::new("pmset").args(["-g", "therm"]).output().ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        parse_pmset_therm(&text)
    }
}

impl TelemetryBackend for MacOsBackend {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            platform: PlatformKind::MacOs,
            total_power: self.has_power_telemetry,
            power_rails: self.has_power_telemetry,
            rail_va: self.has_battery,
            ext5v_usb_pd: false,
            cpu_temp: false,
            pmic_temp: false,
            nvme_temp: false,
            extra_temps: self.has_battery_temp,
            cpu_freq: self.cpu_freq_hz.is_some(),
            gpu_freq: false,
            cpu_governor: false,
            cpu_governor_write: false,
            fan_rpm: false,
            fan_pwm_read: false,
            fan_pwm_write: false,
            thermal_curve: false,
            health_flags: false,
            thermal_pressure: self.has_thermal_pressure,
            pcie_gen: false,
            battery: self.has_battery,
        }
    }

    fn read(&mut self) -> Result<Snapshot, BackendError> {
        let bat = Self::read_ioreg_battery();
        let thermal_pressure = Self::read_thermal_pressure();

        let mut rails = Vec::new();
        let mut extra_temps = Vec::new();
        let mut total_watts = None;
        let mut battery = None;

        if let Some(b) = bat {
            total_watts = b.system_load_w.or(b.battery_watts);
            if let Some(load_w) = b.system_load_w {
                rails.push(PowerRail::from_watts("SYS_LOAD", "System Load", load_w));
            }
            if let Some(in_w) = b.system_power_in_w {
                let mut rail = PowerRail::from_watts("DC_IN", "Power Adapter In", in_w);
                rail.volts = b.system_voltage_in_v;
                rail.amps = b.system_current_in_a;
                rails.push(rail);
            }
            if let Some(bat_w) = b.battery_watts {
                let mut rail = PowerRail::from_watts("BATTERY", "Battery Pack", bat_w);
                rail.volts = b.battery_volts;
                rail.amps = b.battery_amps.map(|a| a.abs());
                rails.push(rail);
            }
            if let Some(temp_c) = b.battery_temp_c {
                extra_temps.push(ThermalSensor {
                    name: "battery".to_string(),
                    label: "Battery".to_string(),
                    temp_c,
                });
            }
            battery = Some(BatteryInfo {
                percent: b.battery_percent,
                watts: b.battery_watts,
                volts: b.battery_volts,
                amps: b.battery_amps,
                charging: b.is_charging,
                plugged_in: b.external_connected,
            });
        }

        self.has_thermal_pressure = thermal_pressure.is_some();

        Ok(Snapshot {
            timestamp: Utc::now(),
            board_model: self.board_model.clone(),
            is_demo: false,
            capabilities: self.capabilities(),
            total_watts,
            rails,
            ext5v_volts: None,
            max_current_ma: None,
            cpu_freq_hz: self.cpu_freq_hz,
            gpu_freq_hz: None,
            cpu_governor: None,
            cpu_temp_c: None,
            pmic_temp_c: None,
            nvme_temp_c: None,
            extra_temps,
            pcie_gen: None,
            throttled_raw: None,
            thermal_pressure,
            fan_rpm: None,
            fan_pwm_pct: None,
            fan_mode: FanMode::Unavailable,
            curve_steps: Vec::new(),
            battery,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_apple_silicon_ioreg_battery() {
        let sample = r#"
+-o AppleSmartBattery  <class AppleSmartBattery>
  |   "AdapterDetails" = {"Watts"=30,"AdapterVoltage"=20000}
  |   "ExternalConnected" = Yes
  |   "Voltage" = 12570
  |   "PowerTelemetryData" = {"SystemLoad"=7028,"SystemCurrentIn"=345,"SystemVoltageIn"=20320,"SystemPowerIn"=7028,"BatteryPower"=0}
  |   "CurrentCapacity" = 80
  |   "InstantAmperage" = 18446744073709551116
  |   "Temperature" = 2950
  |   "IsCharging" = No
"#;
        let parsed = parse_ioreg_smart_battery(sample).unwrap();
        assert!((parsed.system_load_w.unwrap() - 7.028).abs() < 1e-6);
        assert!((parsed.system_power_in_w.unwrap() - 7.028).abs() < 1e-6);
        assert!((parsed.system_voltage_in_v.unwrap() - 20.32).abs() < 1e-6);
        assert!((parsed.system_current_in_a.unwrap() - 0.345).abs() < 1e-6);
        assert_eq!(parsed.adapter_watts, Some(30));
        assert_eq!(parsed.battery_percent, Some(80));
        assert!((parsed.battery_volts.unwrap() - 12.57).abs() < 1e-6);
        assert!((parsed.battery_amps.unwrap() - (-0.5)).abs() < 1e-6);
        assert!((parsed.battery_temp_c.unwrap() - 29.5).abs() < 1e-6);
        assert!(parsed.external_connected);
        assert!(!parsed.is_charging);
    }

    #[test]
    fn parses_pmset_thermal_levels() {
        assert_eq!(
            parse_pmset_therm("CPU_Speed_Limit = 100\n").as_deref(),
            Some("Nominal (100%)")
        );
        assert_eq!(
            parse_pmset_therm("CPU_Speed_Limit = 80\n").as_deref(),
            Some("Fair (80%)")
        );
        assert_eq!(
            parse_pmset_therm("CPU_Speed_Limit = 40\n").as_deref(),
            Some("Critical (40%)")
        );
    }
}
