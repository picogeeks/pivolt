use std::collections::HashMap;

use crate::model::{CurveStep, FanMode, PowerRail};

pub const PREFERRED_GOVERNORS: [&str; 4] = ["ondemand", "schedutil", "powersave", "performance"];

pub fn pi5_rail_label(name: &str) -> &str {
    match name {
        "VDD_CORE" => "CPU & GPU",
        "DDR_VDD2" => "LPDDR4X RAM",
        "DDR_VDDQ" => "Memory I/O",
        "3V3_SYS" => "3.3V System",
        "1V8_SYS" => "1.8V System",
        "1V1_SYS" => "1.1V Core",
        "0V8_SW" => "0.8V Switcher",
        "0V8_AON" => "0.8V Always-On",
        "3V7_WL_SW" => "Wi-Fi & BT",
        "HDMI" => "HDMI Output",
        "3V3_DAC" => "Analog DAC",
        "3V3_ADC" => "Analog ADC",
        other => other,
    }
}

pub fn default_pi5_thermal_curve() -> Vec<CurveStep> {
    vec![
        CurveStep {
            min_temp: 0.0,
            label: "<50°C".to_string(),
            duty_pct: 0,
        },
        CurveStep {
            min_temp: 50.0,
            label: "50°C".to_string(),
            duty_pct: 30,
        },
        CurveStep {
            min_temp: 60.0,
            label: "60°C".to_string(),
            duty_pct: 50,
        },
        CurveStep {
            min_temp: 67.5,
            label: "67.5°C".to_string(),
            duty_pct: 70,
        },
        CurveStep {
            min_temp: 75.0,
            label: "75°C+".to_string(),
            duty_pct: 100,
        },
    ]
}

pub fn format_deg(v: f64) -> String {
    if (v - v.trunc()).abs() < 1e-6 {
        format!("{v:.0}°C")
    } else {
        format!("{v:.1}°C")
    }
}

pub fn build_pi5_thermal_curve(mut active_trips: Vec<f64>) -> Vec<CurveStep> {
    if active_trips.len() != 4 {
        return default_pi5_thermal_curve();
    }
    active_trips.sort_by(|a, b| a.total_cmp(b));
    let speeds: [u8; 4] = [30, 50, 70, 100];
    let mut steps = Vec::with_capacity(5);
    steps.push(CurveStep {
        min_temp: 0.0,
        label: format!("<{}", format_deg(active_trips[0])),
        duty_pct: 0,
    });
    for (idx, temp) in active_trips.into_iter().enumerate() {
        let mut label = format_deg(temp);
        if idx == 3 {
            label.push('+');
        }
        steps.push(CurveStep {
            min_temp: temp,
            label,
            duty_pct: speeds[idx],
        });
    }
    steps
}

/// Parses Raspberry Pi 5 `pmic_read_adc` mailbox text output into rail readings and EXT5V voltage.
///
/// Expected line shape:
/// `  VDD_CORE_A current(7)=2.50000000A`
/// `  VDD_CORE_V volt(15)=0.85000000V`
/// `  EXT5V_V volt(24)=5.08000000V`
pub fn parse_adc(raw: &str) -> (Vec<PowerRail>, Option<f64>) {
    let mut volts: HashMap<String, f64> = HashMap::new();
    let mut amps: HashMap<String, f64> = HashMap::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        let mut parts = trimmed.split_whitespace();
        let Some(key) = parts.next() else {
            continue;
        };
        let Some(rhs) = parts.next() else {
            continue;
        };

        let (base, kind) = if let Some(b) = key.strip_suffix("_V") {
            (b, 'V')
        } else if let Some(b) = key.strip_suffix("_A") {
            (b, 'A')
        } else {
            continue;
        };

        let Some((_, val_part)) = rhs.split_once('=') else {
            continue;
        };
        let num_str = val_part.trim_end_matches(['V', 'A']);
        let Ok(val) = num_str.parse::<f64>() else {
            continue;
        };
        if !val.is_finite() {
            continue;
        }
        if kind == 'V' {
            volts.insert(base.to_string(), val);
        } else {
            amps.insert(base.to_string(), val);
        }
    }

    let ext5v = volts.get("EXT5V").copied();
    let mut rails = Vec::new();
    for (name, v) in &volts {
        if let Some(&a) = amps.get(name) {
            let label = pi5_rail_label(name).to_string();
            rails.push(PowerRail::from_va(name.clone(), label, *v, a));
        }
    }
    rails.sort_by(|a, b| a.name.cmp(&b.name));
    (rails, ext5v)
}

/// Parses mailbox temperature strings such as `temp=54.3'C`.
pub fn parse_temp_vc(raw: &str) -> Option<f64> {
    let idx = raw.find("temp=")?;
    let rest = &raw[idx + 5..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit() && c != '.' && c != '-')
        .unwrap_or(rest.len());
    let val = rest[..end].parse::<f64>().ok()?;
    val.is_finite().then_some(val)
}

/// Parses a sysfs/hwmon milli-unit value (e.g. millidegrees C, millivolts, milliamps).
pub fn parse_hwmon_milli(raw: &str) -> Option<f64> {
    let val = raw.trim().parse::<f64>().ok()?;
    val.is_finite().then_some(val / 1000.0)
}

/// Parses a sysfs/hwmon micro-unit value (e.g. microwatts `power*_input`, microvolts, microamps).
pub fn parse_hwmon_micro(raw: &str) -> Option<f64> {
    let val = raw.trim().parse::<f64>().ok()?;
    val.is_finite().then_some(val / 1_000_000.0)
}

/// Decodes a big-endian uint32 milliamps value from `/proc/device-tree/chosen/power/max_current`.
pub fn parse_usb_pd_max_current(bytes: &[u8]) -> Option<u32> {
    if bytes.len() != 4 {
        return None;
    }
    let val = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    (val > 0).then_some(val)
}

pub fn parse_pcie_gen(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.contains("32.0 GT/s") {
        Some("Gen 5".to_string())
    } else if s.contains("16.0 GT/s") {
        Some("Gen 4".to_string())
    } else if s.contains("8.0 GT/s") {
        Some("Gen 3".to_string())
    } else if s.contains("5.0 GT/s") {
        Some("Gen 2".to_string())
    } else if s.contains("2.5 GT/s") {
        Some("Gen 1".to_string())
    } else {
        None
    }
}

pub fn parse_cpu_freq_khz(raw: &str) -> Option<u64> {
    let khz = raw.trim().parse::<u64>().ok()?;
    (khz > 0).then_some(khz.saturating_mul(1000))
}

/// Parses `frequency(46)=910000000` returned by `measure_clock arm|v3d`.
pub fn parse_clock_hz(raw: &str) -> Option<u64> {
    let (_, after_eq) = raw.split_once('=')?;
    let digits: String = after_eq
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let hz = digits.parse::<u64>().ok()?;
    (hz > 0).then_some(hz)
}

pub fn parse_available_governors(raw: &str) -> Vec<String> {
    let fields: Vec<&str> = raw.split_whitespace().collect();
    if fields.is_empty() {
        return Vec::new();
    }
    let mut preferred = Vec::new();
    for g in PREFERRED_GOVERNORS {
        if fields.contains(&g) {
            preferred.push(g.to_string());
        }
    }
    if !preferred.is_empty() {
        preferred
    } else {
        fields.into_iter().map(String::from).collect()
    }
}

pub fn next_governor(current: &str, avail: &[String]) -> Option<String> {
    if avail.is_empty() {
        return None;
    }
    if let Some(pos) = avail.iter().position(|g| g == current) {
        Some(avail[(pos + 1) % avail.len()].clone())
    } else {
        Some(avail[0].clone())
    }
}

pub fn active_curve_step(
    fan_mode: FanMode,
    has_fan_pwm: bool,
    is_demo: bool,
    fan_pwm_pct: Option<u8>,
    cpu_temp_c: Option<f64>,
    steps: &[CurveStep],
) -> Option<usize> {
    if fan_mode != FanMode::Auto || steps.is_empty() {
        return None;
    }
    if (has_fan_pwm || is_demo)
        && let Some(pwm) = fan_pwm_pct
    {
        let mut best_idx = None;
        let mut best_diff = 6i16; // match within ±5% (e.g. 29% -> 30%, 98% -> 100%)
        for (i, st) in steps.iter().enumerate() {
            let diff = (pwm as i16 - st.duty_pct as i16).abs();
            if diff < best_diff {
                best_diff = diff;
                best_idx = Some(i);
            }
        }
        if best_idx.is_some() {
            return best_idx;
        }
    }
    if let Some(temp) = cpu_temp_c {
        let mut active_idx = 0usize;
        for (i, st) in steps.iter().enumerate() {
            if temp >= st.min_temp {
                active_idx = i;
            }
        }
        return Some(active_idx);
    }
    None
}

pub fn format_freq_hz(hz: u64) -> String {
    if hz == 0 {
        return "N/A".to_string();
    }
    if hz >= 1_000_000_000 {
        format!("{:.2} GHz", hz as f64 / 1e9)
    } else {
        format!("{} MHz", (hz + 500_000) / 1_000_000)
    }
}

pub fn format_usb_pd_label(max_current_ma: u32) -> String {
    if max_current_ma == 0 {
        return String::new();
    }
    let amps = if max_current_ma.is_multiple_of(1000) {
        format!("{}A", max_current_ma / 1000)
    } else {
        format!("{:.1}A", max_current_ma as f64 / 1000.0)
    };
    if max_current_ma >= 5000 {
        format!("{amps} PD")
    } else {
        format!("⚠ {amps} Cap")
    }
}

/// Auto-scales milliwatt-hours to watt-hours once >= 1000 mWh.
pub fn format_energy_mwh(mwh: f64) -> String {
    if mwh >= 1000.0 {
        format!("{:.2} Wh", mwh / 1000.0)
    } else if mwh >= 100.0 {
        format!("{mwh:.1} mWh")
    } else {
        format!("{mwh:.2} mWh")
    }
}

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64, String)> {
    let v = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
    if v.is_empty() {
        return None;
    }
    let v = v.split('+').next().unwrap_or(v);
    let (core, pre) = match v.split_once('-') {
        Some((c, p)) => (c, p.to_string()),
        None => (v, String::new()),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch, pre))
}

pub fn is_newer_version(latest: &str, current: &str) -> bool {
    let Some((l_maj, l_min, l_pat, l_pre)) = parse_semver(latest) else {
        return false;
    };
    let Some((c_maj, c_min, c_pat, c_pre)) = parse_semver(current) else {
        return false;
    };
    if (l_maj, l_min, l_pat) != (c_maj, c_min, c_pat) {
        return (l_maj, l_min, l_pat) > (c_maj, c_min, c_pat);
    }
    l_pre.is_empty() && !c_pre.is_empty()
}

pub fn format_duration_hms(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}h{m:02}m{s:02}s")
    } else {
        format!("{m:02}m{s:02}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_adc_extracts_rails_and_ext5v() {
        let raw = "
  VDD_CORE_A current(7)=2.50000000A
  VDD_CORE_V volt(15)=0.85000000V
  DDR_VDD2_A current(1)=0.40000000A
  DDR_VDD2_V volt(9)=1.10000000V
  EXT5V_V volt(24)=5.08000000V
";
        let (rails, ext5v) = parse_adc(raw);
        assert!((ext5v.unwrap() - 5.08).abs() < 1e-6);
        assert_eq!(rails.len(), 2);
        let core = rails.iter().find(|r| r.name == "VDD_CORE").unwrap();
        assert_eq!(core.label, "CPU & GPU");
        assert!((core.watts - 2.125).abs() < 1e-6);
    }

    #[test]
    fn parse_temp_vc_handles_valid_and_invalid() {
        assert!((parse_temp_vc("temp=54.3'C\n").unwrap() - 54.3).abs() < 1e-6);
        assert_eq!(parse_temp_vc("invalid"), None);
    }

    #[test]
    fn parse_usb_pd_and_pcie() {
        assert_eq!(
            parse_usb_pd_max_current(&[0x00, 0x00, 0x13, 0x88]),
            Some(5000)
        );
        assert_eq!(
            parse_usb_pd_max_current(&[0x00, 0x00, 0x0b, 0xb8]),
            Some(3000)
        );
        assert_eq!(parse_usb_pd_max_current(&[0x01, 0x02]), None);
        assert_eq!(format_usb_pd_label(5000), "5A PD");
        assert_eq!(format_usb_pd_label(3000), "⚠ 3A Cap");
        assert_eq!(parse_pcie_gen("8.0 GT/s PCIe\n").as_deref(), Some("Gen 3"));
        assert_eq!(parse_pcie_gen("16.0 GT/s PCIe\n").as_deref(), Some("Gen 4"));
        assert_eq!(parse_pcie_gen("unknown"), None);
    }

    #[test]
    fn parse_clocks_and_governors() {
        assert_eq!(parse_cpu_freq_khz("2400000\n"), Some(2_400_000_000));
        assert_eq!(parse_cpu_freq_khz("bad"), None);
        assert_eq!(format_freq_hz(2_400_000_000), "2.40 GHz");
        assert_eq!(format_freq_hz(910_000_000), "910 MHz");
        assert_eq!(format_freq_hz(0), "N/A");

        let govs = parse_available_governors(
            "conservative ondemand userspace powersave performance schedutil\n",
        );
        assert_eq!(
            govs,
            vec!["ondemand", "schedutil", "powersave", "performance"]
        );
        assert_eq!(
            next_governor("ondemand", &govs).as_deref(),
            Some("schedutil")
        );
        assert_eq!(
            next_governor("performance", &govs).as_deref(),
            Some("ondemand")
        );
    }

    #[test]
    fn curve_step_tracks_hysteresis() {
        let steps = default_pi5_thermal_curve();
        assert_eq!(
            active_curve_step(FanMode::Auto, true, false, Some(49), Some(58.0), &steps),
            Some(2)
        );
        assert_eq!(
            active_curve_step(FanMode::Auto, true, false, Some(29), Some(58.0), &steps),
            Some(1)
        );
        assert_eq!(
            active_curve_step(FanMode::Manual, true, false, Some(50), Some(58.0), &steps),
            None
        );
    }

    #[test]
    fn semver_comparison() {
        assert!(is_newer_version("v0.7.1", "v0.7.0"));
        assert!(is_newer_version("v1.0.0", "v0.9.9"));
        assert!(is_newer_version("0.8.0", "v0.7.0"));
        assert!(is_newer_version("v0.7.0", "v0.7.0-rc1"));
        assert!(!is_newer_version("v0.7.0", "v0.7.0"));
        assert!(!is_newer_version("v0.6.9", "v0.7.0"));
        assert!(!is_newer_version("v0.7.0-rc2", "v0.7.0"));
        assert!(!is_newer_version("invalid", "v0.7.0"));
    }

    #[test]
    fn energy_scaling_formats_cleanly() {
        assert_eq!(format_energy_mwh(12.34), "12.34 mWh");
        assert_eq!(format_energy_mwh(456.78), "456.8 mWh");
        assert_eq!(format_energy_mwh(1250.0), "1.25 Wh");
    }
}
