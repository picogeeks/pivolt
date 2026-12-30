use chrono::{DateTime, Utc};
use serde::Serialize;
use thiserror::Error;

pub const APP_VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));

pub const GITHUB_LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/picogeeks/pivolt/releases/latest";
pub const GITHUB_RELEASES_PAGE_URL: &str = "https://github.com/picogeeks/pivolt/releases/latest";
pub const PIVOLT_INSTALL_CMD: &str =
    "curl -fsSL https://raw.githubusercontent.com/picogeeks/pivolt/main/install.sh | sh";

#[derive(Debug, Error)]
pub enum BackendError {
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    #[error("unsupported on this hardware: {0}")]
    Unsupported(String),
    #[error("invalid argument: {0}")]
    InvalidInput(String),
    #[error("hardware I/O error: {0}")]
    Io(String),
}

impl BackendError {
    pub fn from_io(context: impl Into<String>, err: std::io::Error) -> Self {
        let ctx = context.into();
        if err.kind() == std::io::ErrorKind::PermissionDenied {
            Self::PermissionDenied(format!("{ctx}: {err}"))
        } else {
            Self::Io(format!("{ctx}: {err}"))
        }
    }

    pub fn is_permission_denied(&self) -> bool {
        matches!(self, Self::PermissionDenied(_))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlatformKind {
    RaspberryPi5,
    Linux,
    MacOs,
    #[default]
    Demo,
}

impl PlatformKind {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::RaspberryPi5 => "Raspberry Pi 5",
            Self::Linux => "Linux",
            Self::MacOs => "macOS",
            Self::Demo => "Demo",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Capabilities {
    pub platform: PlatformKind,
    pub total_power: bool,
    pub power_rails: bool,
    pub rail_va: bool,
    pub ext5v_usb_pd: bool,
    pub cpu_temp: bool,
    pub pmic_temp: bool,
    pub nvme_temp: bool,
    pub extra_temps: bool,
    pub cpu_freq: bool,
    pub gpu_freq: bool,
    pub cpu_governor: bool,
    pub cpu_governor_write: bool,
    pub fan_rpm: bool,
    pub fan_pwm_read: bool,
    pub fan_pwm_write: bool,
    pub thermal_curve: bool,
    pub health_flags: bool,
    pub thermal_pressure: bool,
    pub pcie_gen: bool,
    pub battery: bool,
}

impl Capabilities {
    pub fn has_any_fan(&self) -> bool {
        self.fan_rpm || self.fan_pwm_read || self.fan_pwm_write || self.thermal_curve
    }

    pub fn has_any_temp(&self) -> bool {
        self.cpu_temp || self.pmic_temp || self.nvme_temp || self.extra_temps
    }

    pub fn has_any_clock(&self) -> bool {
        self.cpu_freq || self.gpu_freq || self.cpu_governor
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PowerRail {
    pub name: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volts: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amps: Option<f64>,
    pub watts: f64,
}

impl PowerRail {
    pub fn from_va(
        name: impl Into<String>,
        label: impl Into<String>,
        volts: f64,
        amps: f64,
    ) -> Self {
        Self {
            name: name.into(),
            label: label.into(),
            volts: Some(volts),
            amps: Some(amps),
            watts: volts * amps,
        }
    }

    pub fn from_watts(name: impl Into<String>, label: impl Into<String>, watts: f64) -> Self {
        Self {
            name: name.into(),
            label: label.into(),
            volts: None,
            amps: None,
            watts,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ThermalSensor {
    pub name: String,
    pub label: String,
    pub temp_c: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CurveStep {
    pub min_temp: f64,
    pub label: String,
    pub duty_pct: u8,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum FanMode {
    Auto,
    Manual,
    #[default]
    Unavailable,
}

impl FanMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "AUTO",
            Self::Manual => "MANUAL",
            Self::Unavailable => "N/A",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BatteryInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub percent: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub watts: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volts: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amps: Option<f64>,
    pub charging: bool,
    pub plugged_in: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthSeverity {
    Healthy,
    Warning,
    Critical,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HealthStatus {
    pub severity: HealthSeverity,
    pub summary: String,
    pub active_flags: Vec<String>,
    pub past_flags: Vec<String>,
    pub raw_flags: u64,
}

impl HealthStatus {
    pub fn from_pi_flags(flags: u64) -> Self {
        if flags == 0 {
            return Self {
                severity: HealthSeverity::Healthy,
                summary: "✔ HEALTHY".to_string(),
                active_flags: Vec::new(),
                past_flags: Vec::new(),
                raw_flags: 0,
            };
        }

        const FLAG_SPECS: [(u64, &str, &str); 4] = [
            (0x1, "UNDERVOLT", "PAST UNDERVOLT"),
            (0x2, "FREQ CAPPED", "PAST FREQ CAP"),
            (0x4, "THROTTLED", "PAST THROTTLED"),
            (0x8, "SOFT TEMP", "PAST SOFT TEMP"),
        ];

        let mut active = Vec::new();
        let mut past = Vec::new();
        for (mask, active_lbl, past_lbl) in FLAG_SPECS {
            if flags & mask != 0 {
                active.push(active_lbl.to_string());
            } else if (flags >> 16) & mask != 0 {
                past.push(past_lbl.to_string());
            }
        }

        if !active.is_empty() {
            let mut combined = active.clone();
            combined.extend(past.iter().cloned());
            Self {
                severity: HealthSeverity::Critical,
                summary: format!("⚠ {}", combined.join(" | ")),
                active_flags: active,
                past_flags: past,
                raw_flags: flags,
            }
        } else if !past.is_empty() {
            Self {
                severity: HealthSeverity::Warning,
                summary: past.join(" | "),
                active_flags: active,
                past_flags: past,
                raw_flags: flags,
            }
        } else {
            Self {
                severity: HealthSeverity::Warning,
                summary: "PAST EVENT".to_string(),
                active_flags: active,
                past_flags: past,
                raw_flags: flags,
            }
        }
    }

    pub fn is_healthy(&self) -> bool {
        self.severity == HealthSeverity::Healthy
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub timestamp: DateTime<Utc>,
    pub board_model: String,
    pub is_demo: bool,
    pub capabilities: Capabilities,
    pub total_watts: Option<f64>,
    pub rails: Vec<PowerRail>,
    pub ext5v_volts: Option<f64>,
    pub max_current_ma: Option<u32>,
    pub cpu_freq_hz: Option<u64>,
    pub gpu_freq_hz: Option<u64>,
    pub cpu_governor: Option<String>,
    pub cpu_temp_c: Option<f64>,
    pub pmic_temp_c: Option<f64>,
    pub nvme_temp_c: Option<f64>,
    pub extra_temps: Vec<ThermalSensor>,
    pub pcie_gen: Option<String>,
    pub throttled_raw: Option<u64>,
    pub thermal_pressure: Option<String>,
    pub fan_rpm: Option<u32>,
    pub fan_pwm_pct: Option<u8>,
    pub fan_mode: FanMode,
    pub curve_steps: Vec<CurveStep>,
    pub battery: Option<BatteryInfo>,
}

impl Snapshot {
    /// Returns the best available total wattage: explicit `total_watts` if present,
    /// otherwise the sum of rails when non-empty.
    pub fn effective_total_watts(&self) -> Option<f64> {
        if let Some(w) = self.total_watts {
            return Some(w);
        }
        if !self.rails.is_empty() {
            return Some(self.rails.iter().map(|r| r.watts).sum());
        }
        self.battery.as_ref().and_then(|b| b.watts)
    }

    pub fn health_status(&self) -> Option<HealthStatus> {
        self.throttled_raw.map(HealthStatus::from_pi_flags)
    }

    /// True if USB-PD negotiated less than 5A on a Pi 5.
    pub fn has_psu_cap_warning(&self) -> bool {
        matches!(self.max_current_ma, Some(ma) if ma > 0 && ma < 5000)
    }
}

pub trait TelemetryBackend: Send {
    fn capabilities(&self) -> Capabilities;

    fn read(&mut self) -> Result<Snapshot, BackendError>;

    fn set_fan(&mut self, _mode: FanMode, _pwm_pct: u8) -> Result<(), BackendError> {
        Err(BackendError::Unsupported(
            "PWM fan control is unavailable on this system".to_string(),
        ))
    }

    fn fan_state(&self) -> (FanMode, u8) {
        (FanMode::Unavailable, 0)
    }

    fn fan_touched(&self) -> bool {
        false
    }

    fn available_governors(&self) -> Vec<String> {
        Vec::new()
    }

    fn default_governor(&self) -> Option<String> {
        None
    }

    fn initial_governor(&self) -> Option<String> {
        None
    }

    fn current_governor(&self) -> Option<String> {
        None
    }

    fn has_governor(&self, name: &str) -> bool {
        self.available_governors().iter().any(|g| g == name)
    }

    fn cycle_governor(&mut self) -> Result<String, BackendError> {
        Err(BackendError::Unsupported(
            "CPU governor control is unavailable on this system".to_string(),
        ))
    }

    fn set_governor(&mut self, _name: &str) -> Result<(), BackendError> {
        Err(BackendError::Unsupported(
            "CPU governor control is unavailable on this system".to_string(),
        ))
    }

    fn restore_governor(&mut self) -> Result<(), BackendError> {
        if let Some(init) = self.initial_governor() {
            self.set_governor(&init)?;
        }
        Ok(())
    }

    /// Returns `(should_prompt_or_restore, initial_gov, current_gov)`.
    fn governor_modified(&self) -> (bool, Option<String>, Option<String>) {
        (false, self.initial_governor(), self.current_governor())
    }

    fn curve_steps(&self) -> &[CurveStep] {
        &[]
    }

    /// Notify backend whether built-in CPU stress test is active (used by demo backend).
    fn set_stress_active(&mut self, _active: bool) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_status_decoding() {
        let h0 = HealthStatus::from_pi_flags(0);
        assert_eq!(h0.severity, HealthSeverity::Healthy);
        assert!(h0.summary.contains("HEALTHY"));

        let h9 = HealthStatus::from_pi_flags(0x1 | 0x8);
        assert_eq!(h9.severity, HealthSeverity::Critical);
        assert!(h9.summary.contains("UNDERVOLT"));
        assert!(h9.summary.contains("SOFT TEMP"));

        let h_active_and_same_past = HealthStatus::from_pi_flags(0x4 | 0x40000);
        assert_eq!(h_active_and_same_past.severity, HealthSeverity::Critical);
        assert!(h_active_and_same_past.summary.contains("THROTTLED"));
        assert!(!h_active_and_same_past.summary.contains("PAST THROTTLED"));

        let h_mixed = HealthStatus::from_pi_flags(0x4 | 0x10000);
        assert_eq!(h_mixed.severity, HealthSeverity::Critical);
        assert!(h_mixed.summary.contains("THROTTLED"));
        assert!(h_mixed.summary.contains("PAST UNDERVOLT"));

        let h_past = HealthStatus::from_pi_flags(0x50000);
        assert_eq!(h_past.severity, HealthSeverity::Warning);
        assert!(h_past.summary.contains("PAST UNDERVOLT"));
        assert!(h_past.summary.contains("PAST THROTTLED"));

        let h_unknown = HealthStatus::from_pi_flags(0x100000);
        assert_eq!(h_unknown.severity, HealthSeverity::Warning);
        assert_eq!(h_unknown.summary, "PAST EVENT");
    }

    #[test]
    fn app_version_matches_cargo_pkg() {
        assert_eq!(APP_VERSION, "v0.7.0");
    }
}
