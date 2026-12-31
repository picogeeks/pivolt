//! Shared sysfs / hwmon / cpufreq / PCIe helpers used by Pi 5 and generic Linux backends.

use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use crate::model::{BackendError, CurveStep, FanMode};
use crate::parsers::{
    build_pi5_thermal_curve, default_pi5_thermal_curve, parse_available_governors,
    parse_cpu_freq_khz, parse_hwmon_milli, parse_pcie_gen,
};

/// Returns true if the current process has write access to `path` (`access(path, W_OK) == 0`).
pub fn is_path_writable(path: &Path) -> bool {
    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `c_path` is a valid null-terminated string.
    unsafe { libc::access(c_path.as_ptr(), libc::W_OK) == 0 }
}

/// Reads `pwm1_enable` and `pwm1` next to `pwm_path` to detect persisted MANUAL mode.
pub fn detect_fan_state(pwm_path: &Path) -> Option<(FanMode, u8)> {
    let dir = pwm_path.parent()?;
    let enable_raw = fs::read_to_string(dir.join("pwm1_enable")).ok()?;
    if enable_raw.trim() != "1" {
        return None;
    }
    let pwm_pct = fs::read_to_string(pwm_path)
        .ok()
        .and_then(|s| s.trim().parse::<f64>().ok())
        .map(|raw| ((raw / 255.0) * 100.0).round().clamp(0.0, 100.0) as u8)
        .unwrap_or(0);
    Some((FanMode::Manual, pwm_pct))
}

/// Computes the expected thermal cooling device state index (`0..steps.len()`) from the
/// current CPU temperature and device-tree curve steps.
pub fn desired_curve_state(cpu_temp_c: Option<f64>, steps: &[CurveStep]) -> usize {
    let Some(temp) = cpu_temp_c else {
        return 0;
    };
    let mut state = 0usize;
    for (i, step) in steps.iter().enumerate() {
        if temp >= step.min_temp {
            state = i;
        }
    }
    state
}

/// Writes `AUTO` (`pwm1_enable = 2`) or `MANUAL` (`pwm1_enable = 1`, `pwm1 = 0..255`) to sysfs.
///
/// Important Linux `pwm-fan.c` quirk: writing `pwm1 = 255` in MANUAL mode calls
/// `pwm_fan_update_state()`, which raises `cooling_device*/cur_state` to `max_state` (e.g. `4`).
/// Therefore, when returning to `AUTO`, we MUST NOT read and write back the stale `cur_state`
/// (`4`), or the fan stays locked at 100% until the CPU heats past a trip point again.
/// Instead, we write the temperature-appropriate `auto_target_state` (bouncing if unchanged),
/// zero `pwm1` if `target == 0` still leaves `pwm1 > 0`, and re-kick `thermal_zone0/mode` so
/// the kernel's `step_wise` governor immediately re-evaluates.
pub fn write_fan_pwm(
    pwm_path: &Path,
    cooling_dev_path: Option<&Path>,
    thermal_zone_path: Option<&Path>,
    mode: FanMode,
    pwm_pct: u8,
    auto_target_state: usize,
) -> Result<(), BackendError> {
    let dir = pwm_path
        .parent()
        .ok_or_else(|| BackendError::Io("invalid fan PWM path".to_string()))?;
    let enable_path = dir.join("pwm1_enable");

    match mode {
        FanMode::Auto => {
            fs::write(&enable_path, "2\n")
                .map_err(|e| BackendError::from_io(enable_path.display().to_string(), e))?;

            let mut target = auto_target_state;
            if let Some(cdev) = cooling_dev_path {
                if let Ok(max_raw) = fs::read_to_string(cdev.join("max_state"))
                    && let Ok(max_st) = max_raw.trim().parse::<usize>()
                {
                    target = target.min(max_st);
                }
                let cur_state_path = cdev.join("cur_state");
                let cur_st = fs::read_to_string(&cur_state_path)
                    .ok()
                    .and_then(|s| s.trim().parse::<usize>().ok());
                if cur_st == Some(target) {
                    // Bounce through a different state so pwm_fan_set_cur_state does not no-op.
                    let bounce = if target == 0 { 1 } else { 0 };
                    let _ = fs::write(&cur_state_path, format!("{bounce}\n"));
                }
                let _ = fs::write(&cur_state_path, format!("{target}\n"));
            }

            // Safety net: if target state is 0 (fan off) yet pwm1 is still non-zero, zero pwm1
            // explicitly and re-enable AUTO so the fan cannot stay stuck at manual speed.
            if (target == 0 || cooling_dev_path.is_none())
                && read_fan_pwm_pct(pwm_path).unwrap_or(0) > 0
            {
                if fs::write(pwm_path, "0\n").is_err() {
                    let _ = fs::write(&enable_path, "1\n");
                    let _ = fs::write(pwm_path, "0\n");
                }
                let _ = fs::write(&enable_path, "2\n");
            }

            // Prompt the kernel thermal governor (step_wise) to immediately re-evaluate and
            // sync its internal target state with the cooling device.
            if let Some(tz) = thermal_zone_path {
                let mode_path = tz.join("mode");
                if let Ok(cur_mode) = fs::read_to_string(&mode_path)
                    && cur_mode.trim() == "enabled"
                {
                    let _ = fs::write(&mode_path, "disabled\n");
                    let _ = fs::write(&mode_path, "enabled\n");
                }
            }
            Ok(())
        }
        FanMode::Manual => {
            fs::write(&enable_path, "1\n")
                .map_err(|e| BackendError::from_io(enable_path.display().to_string(), e))?;
            let raw255 = ((pwm_pct.min(100) as f64 / 100.0) * 255.0).round() as u32;
            fs::write(pwm_path, format!("{raw255}\n"))
                .map_err(|e| BackendError::from_io(pwm_path.display().to_string(), e))?;
            Ok(())
        }
        FanMode::Unavailable => Err(BackendError::Unsupported("no PWM fan detected".to_string())),
    }
}

pub fn read_fan_rpm(rpm_path: &Path) -> Option<u32> {
    fs::read_to_string(rpm_path)
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
}

pub fn read_fan_pwm_pct(pwm_path: &Path) -> Option<u8> {
    fs::read_to_string(pwm_path)
        .ok()
        .and_then(|s| s.trim().parse::<f64>().ok())
        .map(|raw| ((raw / 255.0) * 100.0).round().clamp(0.0, 100.0) as u8)
}

/// Discovers active thermal trip points from a thermal zone directory (e.g. `/sys/class/thermal/thermal_zone0`).
pub fn read_pi5_thermal_curve_from(zone_dir: &Path) -> Vec<CurveStep> {
    let Ok(entries) = fs::read_dir(zone_dir) else {
        return default_pi5_thermal_curve();
    };
    let mut active_trips = Vec::new();
    for entry in entries.flatten() {
        let fname = entry.file_name();
        let name = fname.to_string_lossy();
        if !(name.starts_with("trip_point_") && name.ends_with("_type")) {
            continue;
        }
        let Ok(kind) = fs::read_to_string(entry.path()) else {
            continue;
        };
        if kind.trim() != "active" {
            continue;
        }
        let temp_name = name.trim_end_matches("_type").to_string() + "_temp";
        if let Ok(raw) = fs::read_to_string(zone_dir.join(temp_name))
            && let Some(temp_c) = parse_hwmon_milli(&raw)
            && temp_c > 0.0
            && temp_c < 100.0
        {
            active_trips.push(temp_c);
        }
    }
    build_pi5_thermal_curve(active_trips)
}

/// Finds negotiated PCIe link generation for NVMe (`class` `0x0108*`) devices under `pci_devices_dir`.
pub fn read_pcie_gen_from(pci_devices_dir: &Path) -> Option<String> {
    let entries = fs::read_dir(pci_devices_dir).ok()?;
    for entry in entries.flatten() {
        let dir = entry.path();
        let Ok(class_raw) = fs::read_to_string(dir.join("class")) else {
            continue;
        };
        if !class_raw.trim().starts_with("0x0108") {
            continue;
        }
        if let Ok(speed_raw) = fs::read_to_string(dir.join("current_link_speed"))
            && let Some(gen_str) = parse_pcie_gen(&speed_raw)
        {
            return Some(gen_str);
        }
    }
    None
}

#[derive(Debug, Clone, Default)]
pub struct CpuFreqPaths {
    pub cur_freq_path: Option<PathBuf>,
    pub governor_path: Option<PathBuf>,
    pub all_governor_paths: Vec<PathBuf>,
    pub available_governors: Vec<String>,
    pub initial_governor: Option<String>,
    pub governor_writable: bool,
}

pub fn discover_cpufreq(policy_dir: &Path) -> CpuFreqPaths {
    let mut out = CpuFreqPaths::default();
    let cur = policy_dir.join("scaling_cur_freq");
    if cur.exists() {
        out.cur_freq_path = Some(cur);
    }
    let gov_path = policy_dir.join("scaling_governor");
    let avail_path = policy_dir.join("scaling_available_governors");
    if gov_path.exists() {
        if let Ok(ab) = fs::read_to_string(&avail_path) {
            out.available_governors = parse_available_governors(&ab);
        }
        if let Ok(gb) = fs::read_to_string(&gov_path) {
            let trimmed = gb.trim();
            if !trimmed.is_empty() {
                out.initial_governor = Some(trimmed.to_string());
            }
        }
        out.governor_writable = is_path_writable(&gov_path);
        out.all_governor_paths.push(gov_path.clone());
        out.governor_path = Some(gov_path);
    }
    out
}

/// Discovers `cpufreq` starting from `policy0` and collects all `policy*/scaling_governor`
/// files under `cpufreq_root` so multi-policy Linux CPUs switch and restore every core together.
pub fn discover_cpufreq_all(cpufreq_root: &Path) -> CpuFreqPaths {
    let mut out = discover_cpufreq(&cpufreq_root.join("policy0"));
    if let Ok(entries) = fs::read_dir(cpufreq_root) {
        let mut extra = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name();
            if !name.to_string_lossy().starts_with("policy") {
                continue;
            }
            let p = entry.path().join("scaling_governor");
            if p.exists() && !out.all_governor_paths.contains(&p) {
                extra.push(p);
            }
        }
        extra.sort();
        out.all_governor_paths.extend(extra);
    }
    out
}

/// Writes `governor` to every discovered `policy*/scaling_governor` file.
pub fn write_governor_all(cpufreq: &CpuFreqPaths, governor: &str) -> Result<(), BackendError> {
    if cpufreq.all_governor_paths.is_empty() {
        let Some(gov_path) = cpufreq.governor_path.as_deref() else {
            return Err(BackendError::Unsupported(
                "CPU governor control unavailable".to_string(),
            ));
        };
        return fs::write(gov_path, format!("{governor}\n"))
            .map_err(|e| BackendError::from_io(gov_path.display().to_string(), e));
    }
    let payload = format!("{governor}\n");
    for path in &cpufreq.all_governor_paths {
        fs::write(path, &payload)
            .map_err(|e| BackendError::from_io(path.display().to_string(), e))?;
    }
    Ok(())
}

pub fn read_cpu_freq_hz(path: &Path) -> Option<u64> {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| parse_cpu_freq_khz(&s))
}

#[derive(Debug, Clone, Default)]
pub struct DiscoveredFanAndNvme {
    pub fan_pwm_path: Option<PathBuf>,
    pub fan_rpm_path: Option<PathBuf>,
    pub fan_pwm_writable: bool,
    pub cooling_dev_path: Option<PathBuf>,
    pub nvme_temp_path: Option<PathBuf>,
}

pub fn discover_fan_and_nvme(hwmon_root: &Path, thermal_root: &Path) -> DiscoveredFanAndNvme {
    let mut out = DiscoveredFanAndNvme::default();

    if let Ok(entries) = fs::read_dir(hwmon_root) {
        let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        dirs.sort();
        for dir in dirs {
            let Ok(name_raw) = fs::read_to_string(dir.join("name")) else {
                continue;
            };
            let name = name_raw.trim();
            if out.fan_pwm_path.is_none()
                && out.fan_rpm_path.is_none()
                && (name.contains("fan") || name.contains("pwm"))
            {
                let pwm_file = dir.join("pwm1");
                let rpm_file = dir.join("fan1_input");
                if pwm_file.exists() {
                    let enable_file = dir.join("pwm1_enable");
                    out.fan_pwm_writable =
                        is_path_writable(&pwm_file) && is_path_writable(&enable_file);
                    out.fan_pwm_path = Some(pwm_file);
                }
                if rpm_file.exists() {
                    out.fan_rpm_path = Some(rpm_file);
                }
            }
            if out.nvme_temp_path.is_none() && name == "nvme" {
                let temp_file = dir.join("temp1_input");
                if temp_file.exists() {
                    out.nvme_temp_path = Some(temp_file);
                }
            }
        }
    }

    if let Ok(entries) = fs::read_dir(thermal_root) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if !name.to_string_lossy().starts_with("cooling_device") {
                continue;
            }
            let dir = entry.path();
            if let Ok(t) = fs::read_to_string(dir.join("type"))
                && t.trim().contains("fan")
            {
                out.cooling_dev_path = Some(dir);
                break;
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("pivolt-{prefix}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn detect_and_write_fan_state() {
        let dir = unique_temp_dir("fan");
        let pwm = dir.join("pwm1");
        let enable = dir.join("pwm1_enable");
        let cdev = dir.join("cooling_device0");
        let tz = dir.join("thermal_zone0");
        fs::create_dir_all(&cdev).unwrap();
        fs::create_dir_all(&tz).unwrap();
        fs::write(cdev.join("max_state"), "4\n").unwrap();
        fs::write(cdev.join("cur_state"), "2\n").unwrap();
        fs::write(tz.join("mode"), "enabled\n").unwrap();

        fs::write(&enable, "1\n").unwrap();
        fs::write(&pwm, "191\n").unwrap();
        assert_eq!(detect_fan_state(&pwm), Some((FanMode::Manual, 75)));

        let curve = default_pi5_thermal_curve();
        // Warm CPU (62°C -> curve step 2)
        write_fan_pwm(
            &pwm,
            Some(&cdev),
            Some(&tz),
            FanMode::Auto,
            0,
            desired_curve_state(Some(62.0), &curve),
        )
        .unwrap();
        assert_eq!(fs::read_to_string(&enable).unwrap().trim(), "2");
        assert_eq!(detect_fan_state(&pwm), None);
        assert_eq!(
            fs::read_to_string(cdev.join("cur_state")).unwrap().trim(),
            "2"
        );
        assert_eq!(
            fs::read_to_string(tz.join("mode")).unwrap().trim(),
            "enabled"
        );

        write_fan_pwm(&pwm, Some(&cdev), Some(&tz), FanMode::Manual, 60, 0).unwrap();
        assert_eq!(fs::read_to_string(&enable).unwrap().trim(), "1");
        assert_eq!(read_fan_pwm_pct(&pwm), Some(60));

        // Regression test (#7): MANUAL 100% causes Linux pwm-fan.c to raise cur_state to 4.
        // Returning to AUTO at 38°C (<50°C) MUST lower cur_state from 4 -> 0 and drop pwm1 to 0!
        write_fan_pwm(&pwm, Some(&cdev), Some(&tz), FanMode::Manual, 100, 0).unwrap();
        fs::write(cdev.join("cur_state"), "4\n").unwrap(); // simulate kernel pwm_fan_update_state(255)
        assert_eq!(read_fan_pwm_pct(&pwm), Some(100));

        write_fan_pwm(
            &pwm,
            Some(&cdev),
            Some(&tz),
            FanMode::Auto,
            0,
            desired_curve_state(Some(38.0), &curve),
        )
        .unwrap();
        assert_eq!(fs::read_to_string(&enable).unwrap().trim(), "2");
        assert_eq!(
            fs::read_to_string(cdev.join("cur_state")).unwrap().trim(),
            "0"
        );
        assert_eq!(read_fan_pwm_pct(&pwm), Some(0));
        assert_eq!(
            fs::read_to_string(tz.join("mode")).unwrap().trim(),
            "enabled"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_custom_thermal_curve() {
        let dir = unique_temp_dir("curve");
        let trips = [
            (0, "active", "45000"),
            (1, "active", "55000"),
            (2, "active", "62500"),
            (3, "active", "72000"),
            (4, "critical", "110000"),
        ];
        for (i, kind, val) in trips {
            fs::write(dir.join(format!("trip_point_{i}_type")), kind).unwrap();
            fs::write(dir.join(format!("trip_point_{i}_temp")), val).unwrap();
        }

        let curve = read_pi5_thermal_curve_from(&dir);
        assert_eq!(curve.len(), 5);
        assert_eq!(curve[0].label, "<45°C");
        assert_eq!(curve[3].label, "62.5°C");
        assert_eq!(curve[4].label, "72°C+");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn discovers_cpufreq_and_pcie() {
        let dir = unique_temp_dir("cpufreq");
        fs::write(dir.join("scaling_cur_freq"), "2400000\n").unwrap();
        fs::write(dir.join("scaling_governor"), "ondemand\n").unwrap();
        fs::write(
            dir.join("scaling_available_governors"),
            "powersave ondemand performance\n",
        )
        .unwrap();

        let cf = discover_cpufreq(&dir);
        assert_eq!(cf.initial_governor.as_deref(), Some("ondemand"));
        assert_eq!(
            cf.available_governors,
            vec!["ondemand", "powersave", "performance"]
        );
        assert_eq!(
            read_cpu_freq_hz(cf.cur_freq_path.as_deref().unwrap()),
            Some(2_400_000_000)
        );

        // Multi-policy cpufreq discovery & write updates every policy*/scaling_governor.
        let root = unique_temp_dir("cpufreq-multi");
        let p0 = root.join("policy0");
        let p1 = root.join("policy1");
        fs::create_dir_all(&p0).unwrap();
        fs::create_dir_all(&p1).unwrap();
        fs::write(p0.join("scaling_governor"), "schedutil\n").unwrap();
        fs::write(p1.join("scaling_governor"), "schedutil\n").unwrap();
        fs::write(
            p0.join("scaling_available_governors"),
            "schedutil performance\n",
        )
        .unwrap();
        let multi = discover_cpufreq_all(&root);
        assert_eq!(multi.all_governor_paths.len(), 2);
        write_governor_all(&multi, "performance").unwrap();
        assert_eq!(
            fs::read_to_string(p0.join("scaling_governor"))
                .unwrap()
                .trim(),
            "performance"
        );
        assert_eq!(
            fs::read_to_string(p1.join("scaling_governor"))
                .unwrap()
                .trim(),
            "performance"
        );
        let _ = fs::remove_dir_all(&root);

        let pci_dir = unique_temp_dir("pci");
        let dev = pci_dir.join("0000:01:00.0");
        fs::create_dir_all(&dev).unwrap();
        fs::write(dev.join("class"), "0x010802\n").unwrap();
        fs::write(dev.join("current_link_speed"), "8.0 GT/s PCIe\n").unwrap();
        assert_eq!(read_pcie_gen_from(&pci_dir).as_deref(), Some("Gen 3"));

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&pci_dir);
    }
}
